//! The companion command-line tools, run the way a person or a CI job runs them.
mod support;
use rustapi::{automation::RunProfile, flows, models::*, performance::LoadProfile};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::{Command, Output},
};

struct Workspace(tempfile::TempDir);

impl Workspace {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        rustapi::workspace::open_workspace(dir.path()).unwrap();
        Self(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
    fn write(&self, name: &str, value: &impl serde::Serialize) {
        std::fs::write(self.path(name), serde_json::to_vec(value).unwrap()).unwrap();
    }
    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.path(name)).unwrap()).unwrap()
    }
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rustapi"));
        command
            .current_dir(self.0.path())
            .args(args)
            .args(["--workspace", "."])
            .env_remove("RUSTAPI_VAULT_PASSWORD")
            .env_remove("RUSTAPI_TEAM_TOKEN");
        command
    }
    /// Runs a command that must end with `code`, and returns what it printed.
    fn run(&self, code: i32, args: &[&str]) -> String {
        finished(self.command(args).output().unwrap(), code, args)
    }
    fn run_json(&self, code: i32, args: &[&str]) -> Value {
        serde_json::from_str(&self.run(code, args)).unwrap()
    }
    /// Runs a command that must be refused, and checks the reason given.
    fn refused(&self, args: &[&str], reason: &str) {
        let output = self.command(args).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {errors}");
        assert!(errors.contains(reason), "{args:?}: {errors}");
    }
    fn collection(&self, name: &str, url: &str) -> Collection {
        let mut collection = Collection::new("Pets");
        let mut request = ApiRequest::new("Get pet");
        request.url = url.into();
        request.checks.push(Assertion::default());
        collection.requests.push(request);
        self.write(name, &collection);
        collection
    }
}

fn finished(output: Output, code: i32, args: &[&str]) -> String {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn specification(id_type: &str) -> Value {
    json!({
        "openapi": "3.0.3",
        "info": {"title": "Pets", "version": "1"},
        "paths": {"/pets": {"get": {"operationId": "list", "responses": {"200": {
            "description": "ok",
            "content": {"application/json": {"schema": {"type": id_type}}}
        }}}}}
    })
}

#[test]
fn specifications_are_linted_formatted_and_compared() {
    let w = Workspace::new();
    w.write("old.json", &specification("integer"));
    w.write("new.json", &specification("string"));
    let mut broken = specification("integer");
    broken["info"]["title"] = "".into();
    w.write("broken.json", &broken);

    assert_eq!(w.run_json(0, &["spec", "lint", "old.json"]), json!([]));
    let issues = w.run_json(1, &["spec", "lint", "broken.json"]);
    assert_eq!(issues[0]["path"], "/info/title");
    assert_eq!(
        w.run_json(0, &["spec", "drift", "old.json", "old.json"]),
        json!([])
    );
    let drift = w.run_json(1, &["spec", "drift", "old.json", "new.json"]);
    assert_eq!(drift[0]["operation"], "GET /pets");

    w.run(0, &["spec", "format", "old.json", "pretty.json"]);
    assert_eq!(w.json("pretty.json"), specification("integer"));
    w.refused(
        &["spec", "format", "old.json", "old.json"],
        "Output must differ",
    );
    assert_eq!(w.json("old.json"), specification("integer"));
}

#[test]
fn unclear_command_lines_are_refused() {
    let w = Workspace::new();
    w.refused(&["spec", "lint"], "Additional tools");
    w.refused(&["spec", "lint", "missing.json"], "");
    w.refused(&["spec", "--surprise"], "Unknown option --surprise");
    w.refused(
        &["docs", "--allow-lossy-import", "--allow-lossy-import"],
        "Duplicate option",
    );
    w.refused(
        &["mock", "create", "--workspace", "."],
        "Duplicate workspace",
    );
    for tool in ["docs", "mock", "automation", "load"] {
        w.refused(&[tool], "Additional tools");
    }
    for (args, usage) in [
        (["protocol", "start"], "rustapi protocol run"),
        (["team", "leave"], "rustapi team init"),
        (["flow", "run"], "rustapi flow save|run"),
        (["ai", "chat"], "rustapi ai models"),
        (["mcp", "stop"], "rustapi mcp serve"),
        (["secrets", "print"], "rustapi secrets check"),
        (["policy", "remove"], "rustapi policy template"),
    ] {
        w.refused(&args, usage);
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rustapi"))
        .args(["spec", "lint", "a.json", "--workspace"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Missing workspace"));
}

#[test]
fn docs_and_mock_files_are_created_once_and_never_replaced() {
    let w = Workspace::new();
    let mut collection = w.collection("pets.json", "https://example.test/pets");
    let request = &mut collection.requests[0];
    request
        .headers
        .push(KeyValue::new("Authorization", "private-token"));
    let example = RequestExample::capture(
        "Found".into(),
        request,
        &ApiResponse {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: r#"{"id":1}"#.into(),
            ..Default::default()
        },
    )
    .unwrap();
    request.examples.push(example);
    w.write("pets.json", &collection);

    w.run(0, &["docs", "pets.json", "site"]);
    let html = std::fs::read_to_string(w.path("site/index.html")).unwrap();
    assert!(html.contains("Get pet") && !html.contains("private-token"));
    w.refused(&["docs", "pets.json", "site"], "");
    w.run(
        0,
        &["docs", "pets.json", "private-site", "--include-credentials"],
    );
    assert!(std::fs::read_to_string(w.path("private-site/index.html"))
        .unwrap()
        .contains("private-token"));

    w.run(0, &["mock", "create", "pets.json", "mock.json"]);
    let created = w.json("mock.json");
    assert!(created.to_string().contains("/pets"));
    w.refused(
        &["mock", "create", "pets.json", "mock.json"],
        "Mock config already exists",
    );
    assert_eq!(w.json("mock.json"), created);
}

#[test]
fn saved_runs_record_history_and_can_be_compared() {
    let server = support::Server::new(2, |index, _| support::Reply {
        status: if index == 0 { 200 } else { 500 },
        ..support::Reply::json("{}")
    });
    let w = Workspace::new();
    w.collection("collections/pets.json", &server.url);
    let profile = RunProfile {
        name: "Nightly".into(),
        collection: "collections/pets.json".into(),
        ..Default::default()
    };
    w.write("profile.json", &profile);
    assert_eq!(w.run_json(0, &["automation", "list"]), json!([]));
    w.run(0, &["automation", "save", "profile.json"]);
    let list = w.run_json(0, &["automation", "list"]);
    assert_eq!(list[0]["name"], "Nightly");
    assert_eq!(list[0]["id"], profile.id.as_str());

    let first = w.run_json(0, &["automation", "run", &profile.id]);
    let second = w.run_json(1, &["automation", "run", &profile.id]);
    server.finish();
    let history = w.run_json(0, &["automation", "history"]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    let (before, after) = (
        first["id"].as_str().unwrap(),
        second["id"].as_str().unwrap(),
    );
    let comparison = w.run_json(0, &["automation", "compare", before, after]);
    assert_eq!(comparison["before_passed"], true);
    assert_eq!(comparison["after_passed"], false);
    assert_eq!(comparison["changed"].as_array().unwrap().len(), 1);
    w.refused(
        &["automation", "compare", before, "none"],
        "After run missing",
    );
    w.refused(&["automation", "run", "none"], "Run profile missing");
}

#[test]
fn datasets_are_checked_and_kept_inside_the_workspace() {
    let w = Workspace::new();
    std::fs::write(w.path("users.csv"), "id,name\n1,Ada\n").unwrap();
    std::fs::write(w.path("empty.csv"), "id,name\n").unwrap();
    w.run(0, &["automation", "dataset", "users.csv", "people.csv"]);
    assert_eq!(
        std::fs::read(w.path("datasets/people.csv")).unwrap(),
        std::fs::read(w.path("users.csv")).unwrap()
    );
    for (source, name, reason) in [
        ("users.csv", "people.csv", "already exists"),
        ("users.csv", "people.txt", "must end in .csv or .json"),
        ("users.csv", "people.json", "must match its format"),
        ("empty.csv", "none.csv", "1–10000 rows"),
        ("users.csv", "../outside.csv", ""),
    ] {
        w.refused(&["automation", "dataset", source, name], reason);
    }
    assert!(!w.path("outside.csv").exists());
}

#[test]
fn load_runs_report_metrics_and_compare_with_an_earlier_report() {
    let server = support::Server::new(3, |_, _| support::Reply::json("{}"));
    let w = Workspace::new();
    w.collection("collections/pets.json", &server.url);
    w.write(
        "load.json",
        &LoadProfile {
            run: RunProfile {
                collection: "collections/pets.json".into(),
                ..Default::default()
            },
            users: 1,
            max_requests: 3,
            ..Default::default()
        },
    );
    let report = w.run_json(0, &["load", "run", "load.json"]);
    server.finish();
    assert_eq!(report["metrics"]["requests"], 3);
    assert_eq!(report["metrics"]["errors"], 0);
    w.write("before.json", &report);
    let comparison = w.run_json(0, &["load", "compare", "before.json", "before.json"]);
    assert!(comparison.is_object());
    w.refused(&["load", "compare", "before.json"], "Additional tools");
}

#[test]
fn flows_are_saved_and_run_with_a_failing_exit_code() {
    let server = support::Server::new(2, |index, _| support::Reply {
        status: if index == 0 { 200 } else { 500 },
        ..support::Reply::json("{}")
    });
    let w = Workspace::new();
    let collection = w.collection("collections/pets.json", &server.url);
    let flow = flows::Flow {
        profile: RunProfile {
            collection: "collections/pets.json".into(),
            ..Default::default()
        },
        start: "only".into(),
        nodes: vec![flows::Node {
            id: "only".into(),
            request_id: collection.requests[0].id.clone(),
            success: None,
            failure: None,
            position: [0., 0.],
        }],
        ..Default::default()
    };
    w.write("flow.json", &flow);
    w.run(0, &["flow", "save", "flow.json"]);
    assert_eq!(w.json(&format!("flows/{}.json", flow.id))["start"], "only");
    assert_eq!(w.run_json(0, &["flow", "run", "flow.json"])["passed"], true);
    assert_eq!(
        w.run_json(1, &["flow", "run", "flow.json"])["passed"],
        false
    );
    server.finish();
    w.refused(&["flow", "erase", "flow.json"], "Unknown flow command");
}

#[test]
fn team_server_setup_and_client_commands_share_a_collection() {
    use rustapi::platform::collaboration::TeamServer;
    let w = Workspace::new();
    let init = w.run_json(0, &["team", "init", "team.json"]);
    let admin = init["token"].as_str().unwrap().to_owned();
    assert!(!w.json("team.json").to_string().contains(&admin));
    w.refused(&["team", "init", "team.json"], "already exists");
    let viewer = w.run_json(0, &["team", "token", "team.json", "ada", "Viewer", "7"]);
    let viewer = viewer["token"].as_str().unwrap().to_owned();
    w.refused(
        &["team", "token", "team.json", "bob", "Owner", "7"],
        "Role must be Viewer, Editor or Admin",
    );
    assert_eq!(w.json("team.json")["users"].as_array().unwrap().len(), 2);

    let mut config = w.json("team.json");
    config["port"] = 0.into();
    let data = tempfile::tempdir().unwrap();
    let server = TeamServer::start(data.path(), serde_json::from_value(config).unwrap()).unwrap();
    let endpoint = format!("http://{}", server.server.address);
    let collection = w.collection("pets.json", "https://example.test/pets");
    let team = |token: &str, code: i32, args: &[&str]| {
        let output = w
            .command(args)
            .env("RUSTAPI_TEAM_TOKEN", token)
            .output()
            .unwrap();
        finished(output, code, args)
    };
    w.refused(&["team", "catalog", &endpoint], "Set RUSTAPI_TEAM_TOKEN");
    let pushed = team(&admin, 0, &["team", "push", &endpoint, "pets.json", "new"]);
    let pushed: Value = serde_json::from_str(&pushed).unwrap();
    // A later push with the revision updates the same shared collection instead of adding another.
    let revision = pushed["revision"].as_str().unwrap();
    team(
        &admin,
        0,
        &["team", "push", &endpoint, "pets.json", revision],
    );
    team(&admin, 2, &["team", "push", &endpoint, "pets.json", "new"]);
    team(&viewer, 2, &["team", "push", &endpoint, "pets.json", "new"]);
    let catalog: Value =
        serde_json::from_str(&team(&viewer, 0, &["team", "catalog", &endpoint])).unwrap();
    assert_eq!(catalog.as_array().unwrap().len(), 1);
    let pull = ["team", "pull", &endpoint, &collection.id, "pulled.json"];
    team(&viewer, 0, &pull);
    assert_eq!(w.json("pulled.json")["requests"][0]["name"], "Get pet");
    team(&viewer, 2, &pull);
    team(&viewer, 2, &["team", "pull", &endpoint]);
}

#[test]
fn ai_drafts_are_written_for_review_and_not_over_existing_files() {
    let server = support::Server::new(2, |index, _| {
        support::Reply::json(&if index == 0 {
            json!({"models": [{"name": "fixture-model"}]}).to_string()
        } else {
            json!({"response": json!({"name": "Draft", "url": "https://example.test"}).to_string()})
                .to_string()
        })
    });
    let w = Workspace::new();
    std::fs::write(w.path("prompt.txt"), "Make a GET request").unwrap();
    assert_eq!(
        w.run_json(0, &["ai", "models", &server.url]),
        json!(["fixture-model"])
    );
    let url = server.url.clone();
    let draft = [
        "ai",
        "draft",
        &url,
        "fixture-model",
        "prompt.txt",
        "draft.json",
    ];
    w.run(0, &draft);
    server.finish();
    assert_eq!(w.json("draft.json")["requests"][0]["name"], "Draft");
    w.refused(&draft, "already exists");
}

#[test]
fn policies_and_secret_checks_report_problems() {
    let w = Workspace::new();
    w.run(0, &["policy", "template", "policy.json"]);
    w.refused(&["policy", "template", "policy.json"], "already exists");
    assert!(w.run(0, &["policy", "validate"]).contains("valid"));
    let mut policy = w.json("policy.json");
    policy["allowed_hosts"] = json!(["https://example.test/path"]);
    w.write("workspace-policy.json", &policy);
    w.refused(&["policy", "validate"], "Policy hosts must be exact names");
    std::fs::remove_file(w.path("workspace-policy.json")).unwrap();

    assert_eq!(
        w.run_json(0, &["secrets", "check"]),
        json!({"resolved": []})
    );
    let binding = json!({"alias": "db", "provider": "none", "secret_id": "db", "pointer": "/x"});
    w.write(
        "secret-providers.json",
        &json!({"providers": [], "bindings": [binding]}),
    );
    w.refused(&["secrets", "check"], "provider binding is missing");
}
