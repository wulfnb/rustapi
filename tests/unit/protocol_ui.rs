use super::*;
use crate::{
    models::ApiRequest,
    test_support::{Harness, Profile},
    ui::{
        files::{Kind, Selections},
        Page,
    },
};
use gpui_kit::TestAppContext;

fn open(cx: &TestAppContext) -> Harness {
    let app = RustApiApp {
        page: Page::Protocols,
        ..Default::default()
    };
    Harness::new(cx, app)
}

#[gpui_kit::test]
fn a_profile_is_loaded_connected_and_its_events_shown(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let server = rustapi::local_http::Server::start(0, |_| rustapi::local_http::Response {
        status: 200,
        headers: vec![("Content-Type".into(), "text/event-stream".into())],
        body: b"event: ready\ndata: live\n\n".to_vec(),
    })
    .unwrap();
    let file = profile.path().join("session.json");
    let session = Session {
        protocol: Protocol::Sse,
        request: ApiRequest {
            url: format!("http://{}", server.address),
            ..Default::default()
        },
        max_events: 1,
        ..Default::default()
    };
    std::fs::write(&file, serde_json::to_vec(&session).unwrap()).unwrap();
    let _files = Selections::new(vec![
        (Kind::Open, vec![file.clone()]),
        (Kind::Save, vec![file.clone()]),
    ]);
    let mut h = open(cx);
    assert!(h.sees("No events yet"));
    h.click("Load profile");
    assert_eq!(h.find("Event limit").value(), Some("1"));
    h.fill("Session seconds", "20");
    h.click("Save profile");
    let saved: Session = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(saved.duration_seconds, 20);
    h.click("Connect");
    h.wait(|app| app.protocol_console.cancel.is_none());
    assert!(h.sees("live"), "{:?}", h.text());
    h.click("Copy event");
    assert!(h.copied().contains("live"));
    assert!(h.has("Connect"));
}

#[gpui_kit::test]
fn each_protocol_has_its_own_settings(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx);
    for (tab, field) in [
        ("WebSocket", "First message"),
        ("MQTT", "Topic"),
        ("Socket.IO", "Namespace"),
        ("gRPC", "Service, method or symbol"),
        ("SSE", "HTTP method"),
    ] {
        h.click(tab);
        assert!(h.has(field), "{tab} has no {field}");
    }
    h.fill("HTTP method", "POST");
    h.click("Authentication and headers");
    h.click("Add row");
    h.fill("Key", "X-Trace");
    h.pick("Auth type: No Auth", "Bearer Token");
    h.fill("Token", "{{vault:stream}}");
    h.read(|app| {
        let request = &app.protocol_console.profile.request;
        assert_eq!(request.method.as_str(), "POST");
        assert_eq!(request.headers[0].key, "X-Trace");
        assert_eq!(request.auth.bearer_token, "{{vault:stream}}");
    });
}

#[gpui_kit::test]
fn messages_are_sent_while_connected(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx);
    h.click("WebSocket");
    assert!(!h.has("Send message"));
    let (sender, receiver) = mpsc::sync_channel(1);
    h.update(|app| app.protocol_console.commands = Some(sender));
    h.fill("Message", "hello");
    h.key("enter");
    assert_eq!(receiver.try_recv().unwrap(), "hello");
    assert_eq!(h.find("Message").value().unwrap_or_default(), "");
    drop(receiver);
    h.fill("Message", "too late");
    h.click("Send message");
    assert!(h.sees("The message was not sent"));
    assert_eq!(h.find("Message").value(), Some("too late"));
}

#[gpui_kit::test]
fn a_failed_connection_says_why(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx);
    h.fill("Endpoint", "not a url");
    h.click("Connect");
    h.wait(|app| app.protocol_console.cancel.is_none());
    assert!(h.read(|app| !app.protocol_console.result.is_empty()));
    assert!(h.has("Connect"));
}
