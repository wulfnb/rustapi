use crate::{
    app::RustApiApp,
    models::*,
    test_support::{Harness, Profile},
    ui::{
        files::{Kind, Selections},
        Page,
    },
};
use gpui_kit::TestAppContext;

const SPEC: &str = r#"{"openapi":"3.0.3","info":{"title":"GUI API","version":"1"},"paths":{"/ping":{"get":{"operationId":"ping","responses":{"200":{"description":"OK"}}}}}}"#;

fn open(cx: &TestAppContext, collections: Vec<Collection>) -> Harness {
    let app = RustApiApp {
        page: Page::ApiTools,
        collections,
        ..Default::default()
    };
    Harness::new(cx, app)
}
fn result(h: &Harness) -> String {
    h.read(|app| app.api_tools.result.clone())
}

#[gpui_kit::test]
fn a_specification_is_edited_checked_saved_and_imported(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let (source, other) = (
        profile.path().join("api.json"),
        profile.path().join("b.json"),
    );
    std::fs::write(&source, SPEC).unwrap();
    std::fs::write(&other, SPEC.replace("/ping", "/pong")).unwrap();
    let _files = Selections::new(vec![
        (Kind::Open, vec![source.clone()]),
        (Kind::Open, vec![other]),
        (Kind::Save, vec![source.clone()]),
        (Kind::Save, vec![source.clone()]),
    ]);
    let mut h = open(cx, vec![]);
    assert_eq!(h.find("Lint").disabled(), Some(true), "Nothing to lint yet");
    h.click("Open");
    assert_eq!(h.read(|app| app.api_tools.spec.clone()), SPEC);
    h.click("Lint");
    assert_eq!(result(&h), "[]");
    h.click("Compare with a file");
    assert!(result(&h).contains("/pong"), "{}", result(&h));

    let edited = SPEC.replace("GUI API", "Edited API");
    h.fill("Specification", &edited);
    assert_eq!(h.find("Open").disabled(), Some(true), "Edits are kept");
    h.update(|app| app.api_tools.checkpoint());
    assert_eq!(super::ApiTools::recover().spec, edited);
    // Someone else changed the file meanwhile.
    std::fs::write(&source, "external edit").unwrap();
    h.click("Save as");
    assert!(result(&h).contains("changed on disk"));
    std::fs::write(&source, SPEC).unwrap();
    h.click("Save as");
    assert_eq!(std::fs::read_to_string(&source).unwrap(), edited);
    h.fill("Specification", "openapi: [");
    h.click("Lint");
    assert!(!result(&h).is_empty() && result(&h) != "[]");
    h.click("Discard edits");
    h.click("Import as a collection");
    h.read(|app| {
        assert_eq!(app.collections.len(), 1);
        assert_eq!(app.collections[0].ordered_requests(None).len(), 1);
    });
}

#[gpui_kit::test]
fn examples_become_documentation_and_a_mock_server(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let mut request = ApiRequest::new("Ping");
    request.url = "https://example.test/ping".into();
    let response = ApiResponse {
        status: 200,
        body: "mocked".into(),
        ..Default::default()
    };
    let example = RequestExample::capture("Success".into(), &request, &response).unwrap();
    request.examples.push(example);
    let mut collection = Collection::new("GUI examples");
    collection.requests.push(request);
    let mock = profile.path().join("mock.json");
    let _files = Selections::new(vec![
        (Kind::Folder, vec![profile.path().to_owned()]),
        (Kind::Save, vec![mock.clone()]),
        (Kind::Open, vec![mock]),
    ]);
    let mut h = open(cx, vec![collection]);
    h.click("Write documentation");
    assert!(result(&h).starts_with("Documentation written to"));
    h.click("Create mock rules from examples");
    h.click("Save mock profile");
    assert_eq!(result(&h), "Mock profile saved.");
    h.fill("Mock rules", "{");
    h.click("Start mock server");
    assert!(h.read(|app| app.api_tools.mock.is_none()));
    h.click("Load mock profile");
    h.click("Start mock server");
    let address = h.read(|app| app.api_tools.mock.as_ref().unwrap().server.address);
    assert!(h.sees("0 requests"));
    let service = rustapi::http::HttpService::for_workspace(profile.path());
    let answer = service.execute(
        &ApiRequest {
            url: format!("http://{address}/ping"),
            ..Default::default()
        },
        &Default::default(),
    );
    assert_eq!(answer.body, "mocked", "{:?}", answer.error);
    h.refresh();
    assert!(h.sees("1 requests"));
    h.click("Stop mock server");
    assert!(h.read(|app| app.api_tools.mock.is_none()));
}
