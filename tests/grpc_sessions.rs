//! gRPC sessions through the helper program. A small script stands in for grpcurl, so these run offline.
use rustapi::{
    http::{Cancellation, HttpService},
    models::*,
    protocols::{self, Protocol, Session},
    variables::Variables,
};

fn session(url: &str) -> Session {
    Session {
        protocol: Protocol::Grpc,
        request: ApiRequest {
            url: url.into(),
            ..Default::default()
        },
        grpc_method: "pets.Pets/Get".into(),
        duration_seconds: 10,
        ..Default::default()
    }
}

#[test]
fn unsupported_settings_are_refused_before_any_program_starts() {
    let refused = |change: fn(&mut Session), message: &str| {
        let mut profile = session("grpc://127.0.0.1:50051");
        change(&mut profile);
        let error = protocols::run(
            &HttpService::default(),
            &profile,
            &Variables::default(),
            &Cancellation::default(),
            None,
            |_| {},
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    };
    refused(
        |p| p.request.auth.auth_type = AuthType::Digest,
        "explicit token/header authentication",
    );
    refused(
        |p| p.request.settings.proxy = "http://127.0.0.1:1".into(),
        "proxy overrides are unsupported",
    );
    refused(
        |p| p.request.url = "ftp://127.0.0.1".into(),
        "must use grpc(s)://",
    );
    refused(|p| p.grpc_method.clear(), "Choose a gRPC service/method");
    refused(
        |p| p.grpc_action = "delete".into(),
        "list, describe or invoke",
    );
    refused(
        |p| p.request.body = "x".repeat(1024 * 1024 + 1),
        "payload exceeds 1 MiB",
    );
    refused(
        |p| p.grpc_descriptor = "missing/file.proto".into(),
        "Read local protobuf definition",
    );
    refused(|p| p.max_events = 0, "1–10000 events");
}

#[cfg(unix)]
mod helper {
    use super::*;
    use serde_json::Value;
    use std::{os::unix::fs::PermissionsExt, process::Command};

    struct Run {
        code: Option<i32>,
        events: Vec<Value>,
        errors: String,
        arguments: Vec<String>,
        input: String,
    }

    /// Runs one session with `script` as the helper; its arguments and input are recorded.
    fn run(profile: &Session, script: &str) -> Run {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        std::fs::write(
            path("helper"),
            format!(
                "#!/bin/sh\nhere=$(dirname \"$0\")\nprintf '%s\\n' \"$@\" > \"$here/args\"\ncat > \"$here/input\"\n{script}\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(path("helper"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(path("session.json"), serde_json::to_vec(profile).unwrap()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rustapi"))
            .args(["protocol", "run"])
            .arg(path("session.json"))
            .arg("--workspace")
            .arg(path("workspace"))
            .env("RUSTAPI_GRPCURL", path("helper"))
            .env_remove("RUSTAPI_VAULT_PASSWORD")
            .output()
            .unwrap();
        Run {
            code: output.status.code(),
            events: String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect(),
            errors: String::from_utf8(output.stderr).unwrap(),
            arguments: std::fs::read_to_string(path("args"))
                .unwrap_or_default()
                .lines()
                .map(String::from)
                .collect(),
            input: std::fs::read_to_string(path("input")).unwrap_or_default(),
        }
    }

    #[test]
    fn invoke_sends_the_body_and_reports_each_streamed_message() {
        let mut profile = session("grpc://localhost:50051");
        profile.request.body = r#"{"id":7}"#.into();
        let run = run(
            &profile,
            r#"printf '{"n":1}\n{"n"'; sleep 0.1; printf ':2}\n'"#,
        );
        assert_eq!(run.code, Some(0), "{}", run.errors);
        assert_eq!(run.input, r#"{"id":7}"#);
        assert_eq!(run.arguments[0], "-plaintext");
        assert!(run
            .arguments
            .ends_with(&["--", "localhost:50051", "pets.Pets/Get"].map(String::from)));
        assert_eq!(run.events[0]["kind"], "connected");
        let messages: Vec<_> = run.events[1..].iter().map(|e| &e["data"]["n"]).collect();
        assert_eq!(messages, [1, 2]);
        assert!(run.errors.contains("completed"));
    }

    #[test]
    fn credentials_reach_the_helper_by_environment_and_never_by_argument() {
        let mut profile = session("grpcs://[::1]");
        profile.request.auth.auth_type = AuthType::BearerToken;
        profile.request.auth.bearer_token = "private-token".into();
        profile.request.settings.verify_tls = false;
        let run = run(
            &profile,
            r#"env | grep '^RUSTAPI_GRPC_HEADER_' | sort > "$here/headers"
case "$(cat "$here/headers")" in *"Bearer private-token"*) echo '{"seen":true}';; *) echo '{"seen":false}';; esac"#,
        );
        assert_eq!(run.code, Some(0), "{}", run.errors);
        assert_eq!(run.events[1]["data"]["seen"], true);
        let arguments = run.arguments.join(" ");
        assert!(!arguments.contains("private-token"));
        assert!(arguments.contains("${RUSTAPI_GRPC_HEADER_"));
        assert!(arguments.contains("-insecure") && !arguments.contains("-plaintext"));
        assert!(arguments.contains("-- [::1]:443 "));
    }

    #[test]
    fn list_and_describe_return_text_and_descriptors_become_options() {
        let mut profile = session("http://localhost");
        profile.grpc_action = "list".into();
        profile.grpc_method.clear();
        profile.grpc_descriptor = "pets.protoset".into();
        profile.request.settings.ca_file = "ca.pem".into();
        let listed = run(&profile, "echo pets.Pets");
        assert_eq!(listed.code, Some(0), "{}", listed.errors);
        assert_eq!(listed.events[1]["kind"], "result");
        assert_eq!(listed.events[1]["data"]["text"], "pets.Pets\n");
        let arguments = listed.arguments.join(" ");
        assert!(arguments.contains("-protoset pets.protoset"));
        assert!(arguments.contains("-cacert ca.pem"));
        assert!(arguments.ends_with("-- localhost:80 list"));

        let dir = tempfile::tempdir().unwrap();
        let proto = dir.path().join("pets.proto");
        std::fs::write(&proto, "syntax = \"proto3\";").unwrap();
        profile.grpc_action = "describe".into();
        profile.grpc_method = "pets.Pets".into();
        profile.grpc_descriptor = proto.to_string_lossy().into();
        let described = run(&profile, "echo 'service Pets {}'");
        assert_eq!(described.code, Some(0), "{}", described.errors);
        let arguments = described.arguments.join(" ");
        assert!(arguments.contains("-import-path ") && arguments.contains("-proto pets.proto"));
        assert!(arguments.ends_with("describe pets.Pets"));
    }

    #[test]
    fn the_event_limit_stops_an_endless_stream() {
        let mut profile = session("grpc://localhost:50051");
        profile.max_events = 3;
        let run = run(&profile, "while :; do echo '{}'; sleep 0.01; done");
        assert_eq!(run.code, Some(0), "{}", run.errors);
        assert_eq!(run.events.len(), 4);
    }

    #[test]
    fn helper_failures_and_bad_output_are_errors_without_leaking_its_messages() {
        let profile = session("grpc://localhost:50051");
        for (script, message) in [
            ("echo private-detail >&2; exit 3", "gRPC helper failed"),
            ("echo 'not json'", "Invalid JSON from gRPC helper"),
            ("printf '{\"half\":'", "Incomplete gRPC JSON response"),
            (
                "head -c 20000 /dev/zero | tr '\\0' x >&2",
                "error output exceeds limit",
            ),
        ] {
            let run = run(&profile, script);
            assert_eq!(run.code, Some(2), "{script}");
            assert!(run.errors.contains(message), "{}", run.errors);
            assert!(!run.errors.contains("private-detail"));
        }
    }
}
