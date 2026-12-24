use super::*;
use crate::{
    test_support::{Harness, Profile},
    ui::{
        files::{Kind, Selections},
        Page,
    },
};
use gpui_kit::TestAppContext;

fn open(cx: &TestAppContext) -> Harness {
    let mut app = RustApiApp {
        page: Page::Team,
        collections: vec![Collection::new("Shared API")],
        ..Default::default()
    };
    app.platform_tools.config.port = 0;
    Harness::new(cx, app)
}
fn tools<R>(h: &Harness, read: impl FnOnce(&PlatformTools) -> R) -> R {
    h.read(|app| read(&app.platform_tools))
}
fn finish(h: &mut Harness) {
    h.wait(|app| app.platform_tools.cancel.is_none());
}

#[gpui_kit::test]
fn a_collection_travels_through_a_team_server(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let config = profile.path().join("team.json");
    let _files = Selections::new(vec![
        (Kind::Save, vec![config.clone()]),
        (Kind::Open, vec![config.clone()]),
    ]);
    let mut h = open(cx);
    // Without a token nothing is sent, and the message says what to do.
    h.click("Refresh catalog");
    finish(&mut h);
    assert!(h.sees("The team token is missing"));

    h.click("Host a team server");
    h.fill("Person", "ada");
    h.pick("Role: Admin", "Editor");
    h.pick("Role: Editor", "Admin");
    h.click("Add with a 30-day token");
    assert_eq!(tools(&h, |t| t.config.users[0].name.clone()), "ada");
    let token = tools(&h, |t| t.new_token.to_string());
    h.click("Copy token");
    assert_eq!(h.copied(), token);
    h.click("Save settings");
    let saved = std::fs::read_to_string(&config).unwrap();
    assert!(saved.contains("ada") && !saved.contains(&token));
    h.click("Load settings");
    h.click("Use it myself until I quit");
    h.click("Start team server");
    assert!(h.sees("Listening on http://"));
    h.click("Use this server above");

    h.click("Send to the team");
    finish(&mut h);
    assert!(h.sees("Done."), "{}", tools(&h, |t| t.result.clone()));
    h.click("Refresh catalog");
    finish(&mut h);
    assert!(h.sees("Catalog refreshed."));
    // The sidebar is not shown here, so the name is the catalogue's.
    let id = tools(&h, |t| t.catalog[0].id.clone());
    assert_eq!(h.find("Import as a local copy").disabled(), Some(true));
    h.click("Shared API");
    h.click("Copy documentation link");
    assert!(h.copied().ends_with(&format!("/v1/docs/{id}")));
    h.click("Import as a local copy");
    finish(&mut h);
    h.read(|app| {
        assert_eq!(app.collections.len(), 2);
        for collection in &app.collections {
            assert_eq!(collection.imported_settings["team.remote_id"], id);
        }
    });
    h.click("Stop team server");
    h.click("Revoke");
    assert!(tools(&h, |t| t.server.is_none() && t.config.users.is_empty()));
}

#[gpui_kit::test]
fn limits_show_what_is_in_force_and_apply_at_once(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let strict = Policy {
        allow_scripts: false,
        allowed_hosts: vec!["api.test".into()],
        ..Default::default()
    };
    let file = profile.path().join("workspace-policy.json");
    std::fs::write(&file, serde_json::to_vec(&strict).unwrap()).unwrap();
    let mut h = open(cx);
    h.click("Limits for this workspace");
    assert_eq!(h.find("Allowed hosts").value(), Some("api.test"));
    h.click("Allow model servers");
    h.click("Undo changes");
    assert!(tools(&h, |t| t.policy.allow_ai));
    h.click("Allow model servers");
    h.fill("Allowed hosts", "api.test\n*.example.test");
    h.click("Save limits");
    assert!(h.sees("Limits saved"));
    let policy = h.read(|app| app.service.policy().unwrap());
    assert!(!policy.allow_ai && !policy.allow_scripts);
    assert_eq!(policy.allowed_hosts, ["api.test", "*.example.test"]);
}

#[gpui_kit::test]
fn a_local_model_drafts_an_unsent_request(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx);
    h.click("Draft a request with a local model");
    assert_eq!(h.find("Draft request").disabled(), Some(true));
    let server = rustapi::local_http::Server::start(0, |_| rustapi::local_http::Response {
        status: 200,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body: br#"{"models":[{"name":"small"},{"name":"large"}]}"#.to_vec(),
    })
    .unwrap();
    h.fill("Ollama URL", &format!("http://{}", server.address));
    h.click("List installed models");
    finish(&mut h);
    assert_eq!(
        tools(&h, |t| t.models.len()),
        2,
        "{}",
        tools(&h, |t| t.result.clone())
    );
    h.pick("Installed models: small", "large");
    assert_eq!(h.find("Model").value(), Some("large"));
    h.fill("What should the request do?", "List customers");
    // That server cannot draft, which is reported rather than opening anything.
    h.click("Draft request");
    finish(&mut h);
    assert!(tools(&h, |t| !t.result.is_empty()));
    let tabs = h.read(|app| app.tab_manager.tabs.len());
    h.update(|app| app.apply_platform(PlatformAction::draft(ApiRequest::new("Drafted"))));
    h.read(|app| {
        assert_eq!(app.tab_manager.tabs.len(), tabs + 1);
        assert_eq!(app.page, Page::Requests);
    });
}

#[gpui_kit::test]
fn outside_secrets_replace_only_their_own_kind(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx);
    h.click("Outside secret managers and MCP");
    h.click("Fetch outside secrets");
    finish(&mut h);
    assert!(tools(&h, |t| !t.result.is_empty()));
    h.update(|app| {
        for (key, value) in [("ext/old", "1"), ("team_token", "2")] {
            app.session_secrets.insert(key.into(), value.into());
        }
        let new = BTreeMap::from([("ext/new".to_owned(), "3".to_owned())]);
        app.apply_platform(PlatformAction::ExternalSecrets(new));
        let keys: Vec<_> = app.session_secrets.keys().cloned().collect();
        assert_eq!(keys, ["ext/new", "team_token"]);
    });
}
