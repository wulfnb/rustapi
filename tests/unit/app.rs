use super::*;
use crate::storage::ThemeChoice;
use crate::test_support::{above, below, Harness, Profile};
use crate::ui::{
    files::{Kind, Selections},
    Page,
};
use gpui_kit::{point, px, TestAppContext};
use rustapi::http::oauth::authorization_binding;

fn app_with_collection() -> RustApiApp {
    let mut app = RustApiApp::default();
    assert!(app.commit_collection(Collection::new("Managed")));
    app
}
fn saved_collections() -> usize {
    std::fs::read_dir(storage::get_collections_dir())
        .unwrap()
        .count()
}

// ---- Vault and secrets ------------------------------------------------------------------

#[gpui_kit::test]
fn saving_the_vault_never_persists_external_or_session_secrets(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let app = RustApiApp {
        session_secrets: BTreeMap::from([
            ("ext/provider".into(), "external-value".into()),
            ("team_token".into(), "session-value".into()),
        ]),
        ..Default::default()
    };
    let mut h = Harness::new(cx, app);
    h.click("Variables");
    h.click("Secrets");
    h.fill("Vault password", "isolated-test-vault-password");
    h.click("Create vault");
    h.fill("Secret name", "saved");
    h.fill("Secret value", "local-value");
    assert!(!h.text().iter().any(|text| text.contains("local-value")));
    h.click("Save secret");
    assert!(h.sees("{{vault:saved}}"));
    let saved = rustapi::secrets::load(
        &profile.path().join(".local/vault.json"),
        "isolated-test-vault-password",
    )
    .unwrap();
    assert_eq!(
        saved,
        BTreeMap::from([("saved".into(), "local-value".into())])
    );
    assert_eq!(h.read(|app| app.execution_secrets().len()), 3);
    h.click("Lock vault");
    assert!(h.read(|app| app.execution_secrets().is_empty() && !app.vault_unlocked));

    // It opens again with the password, and only with it.
    h.fill("Vault password", "a-wrong-but-long-password");
    h.click("Unlock vault");
    assert!(h.read(|app| app.error.is_some() && !app.vault_unlocked));
    h.click("Dismiss");
    h.fill("Vault password", "isolated-test-vault-password");
    h.key("enter");
    assert!(h.read(|app| app.vault_unlocked));
    h.click("Delete secret");
    assert!(!h.sees("{{vault:saved}}"));
}

// ---- Import and export ------------------------------------------------------------------

#[gpui_kit::test]
fn a_lossy_import_is_only_saved_once_accepted(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let source = profile.path().join("source.json");
    let bytes = include_bytes!("../fixtures/import/metadata-gaps.json");
    std::fs::write(&source, bytes).unwrap();
    let _files = Selections::new(vec![
        (Kind::Open, vec![source.clone()]),
        (Kind::Open, vec![source.clone()]),
        (Kind::Open, vec![source.clone()]),
    ]);
    let mut h = Harness::new(cx, RustApiApp::default());
    for close in ["Cancel", "escape"] {
        h.click("Import");
        h.click("Choose a file");
        assert!(h.sees("Review what cannot be imported"));
        assert_eq!(saved_collections(), 0);
        if close == "escape" {
            h.key("escape");
        } else {
            h.click(close);
        }
        assert!(h.read(|app| app.pending_import.is_none() && app.collections.is_empty()));
        assert_eq!(saved_collections(), 0);
        h.update(|app| app.show_import = false);
    }
    h.click("Import");
    h.click("Choose a file");
    h.click("Import without them");
    assert!(h.read(|app| app.pending_import.is_none()));
    assert_eq!(h.read(|app| app.collections.len()), 1);
    assert_eq!(saved_collections(), 1);
    assert_eq!(std::fs::read(source).unwrap(), bytes);
}

#[test]
fn switching_workspaces_discards_pending_import_review() {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    app.import(rustapi::import::json(include_bytes!(
        "../fixtures/import/metadata-gaps.json"
    )));
    assert!(app.pending_import.is_some());
    let other = tempfile::tempdir().unwrap();
    app.open_workspace(other.path());
    assert!(app.pending_import.is_none());
    assert!(app.collections.is_empty());
    assert_eq!(saved_collections(), 0);
}

#[gpui_kit::test]
fn file_commands_handle_chosen_files_and_cancellation(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let source = profile.path().join("input.json");
    let original = serde_json::to_vec(&Collection::new("Imported")).unwrap();
    std::fs::write(&source, &original).unwrap();
    let exported = profile.path().join("export.json");
    let _files = Selections::new(vec![
        (Kind::Open, vec![source.clone()]),
        (Kind::Open, vec![]),
        (Kind::Save, vec![]),
        (Kind::Save, vec![exported.clone()]),
    ]);
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Import");
    h.click("Choose a file");
    assert_eq!(h.read(|app| app.collections[0].name.clone()), "Imported");
    assert_eq!(std::fs::read(&source).unwrap(), original);
    // The dialog has done its work and is gone; the shortcut goes straight to the file.
    assert!(!h.read(|app| app.show_import));
    h.shortcut("o");
    assert_eq!(h.read(|app| app.collections.len()), 1);
    for _ in 0..2 {
        h.right_click("Imported");
        h.click("Export (redacted)");
    }
    assert_eq!(
        storage::load_collection(&exported).unwrap().name,
        "Imported"
    );
}

#[gpui_kit::test]
fn imports_survive_a_restart_and_leave_the_source_alone(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let source = profile.path().join("external.json");
    let original = serde_json::to_vec(&Collection::new("Imported API")).unwrap();
    std::fs::write(&source, &original).unwrap();
    let _files = Selections::new(vec![(Kind::Open, vec![source.clone()]); 3]);
    let mut h = Harness::new(cx, RustApiApp::default());
    let import = |h: &mut Harness| h.shortcut("o");
    import(&mut h);
    assert_eq!(std::fs::read(&source).unwrap(), original);
    assert!(h.read(|app| app.collections[0]
        .file_path
        .as_ref()
        .unwrap()
        .contains("collections")));
    assert_eq!(RustApiApp::default().collections[0].name, "Imported API");
    std::fs::write(&source, "corrupt").unwrap();
    import(&mut h);
    assert!(h.read(|app| app.error.is_some()));
    assert_eq!(h.read(|app| app.collections.len()), 1);
    std::fs::write(&source, &original).unwrap();
    std::fs::remove_dir_all(storage::get_collections_dir()).unwrap();
    std::fs::write(storage::get_collections_dir(), "blocked storage").unwrap();
    import(&mut h);
    assert_eq!(h.read(|app| app.collections.len()), 1);
}

#[gpui_kit::test]
fn a_portable_export_is_redacted_and_says_so(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let output = profile.path().join("portable.json");
    let mut app = app_with_collection();
    let mut request = ApiRequest {
        url: "https://example.test".into(),
        ..Default::default()
    };
    request
        .headers
        .push(KeyValue::new("Authorization", "private-token"));
    app.collections[0].requests.push(request);
    let _files = Selections::new(vec![(Kind::Save, vec![output.clone()])]);
    let mut h = Harness::new(cx, app);
    h.right_click("Managed");
    h.click("Export v2.1 (redacted)");
    assert!(h.read(|app| app.error.is_none()));
    let bytes = std::fs::read(output).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("private-token"));
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["info"]["schema"], "urn:collection:v2.1.0");
    assert!(document["item"].is_array());
}

#[gpui_kit::test]
fn a_v3_folder_imports_without_touching_it(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let source = profile.path().join("source-v3");
    std::fs::create_dir_all(&source).unwrap();
    let yaml = "$kind: http-request\nname: Local\nurl: https://example.test\nmethod: GET\n";
    std::fs::write(source.join("Local.request.yaml"), yaml).unwrap();
    let _files = Selections::new(vec![(Kind::Folder, vec![source.clone()])]);
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Import a collection");
    h.click("Choose a v3 collection folder");
    assert!(h.read(|app| app.error.is_none() && app.pending_import.is_none()));
    assert_eq!(
        h.read(|app| app.collections[0].requests[0].name.clone()),
        "Local"
    );
    assert_eq!(
        std::fs::read_to_string(source.join("Local.request.yaml")).unwrap(),
        yaml
    );
}

#[gpui_kit::test]
fn a_curl_command_lands_in_the_open_requests_collection(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut app = app_with_collection();
    let cid = app.collections[0].id.clone();
    let mut existing = ApiRequest::new("Existing Request");
    existing.url = "https://existing.test".into();
    app.tab_manager.open_tab(existing, Some(cid.clone()));
    let mut h = Harness::new(cx, app);
    h.click("Import");
    assert_eq!(
        h.read(|app| app.import_collection.clone()).as_deref(),
        Some(cid.as_str())
    );
    h.fill(
        "cURL command",
        "curl -X POST https://httpbin.test/post -d hello",
    );
    h.click("Import cURL");
    h.read(|app| {
        assert!(!app.show_import && app.import_text.is_empty());
        assert_eq!(app.collections[0].requests.len(), 1);
        assert_eq!(
            app.collections[0].requests[0].url,
            "https://httpbin.test/post"
        );
        assert_eq!(app.tab_manager.tabs.len(), 2);
        let tab = app.tab_manager.active_tab().unwrap();
        assert_eq!(tab.request.url, "https://httpbin.test/post");
        assert_eq!(tab.collection_id.as_deref(), Some(cid.as_str()));
    });
}

#[gpui_kit::test]
fn a_curl_command_can_start_a_collection_or_go_into_a_folder(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Import");
    h.fill("cURL command", "curl https://httpbin.test/get");
    h.click("Import cURL");
    let cid = h.read(|app| {
        assert_eq!(app.collections[0].name, "cURL import");
        let tab = app.tab_manager.active_tab().unwrap();
        assert_eq!(tab.request.url, "https://httpbin.test/get");
        assert_eq!(tab.collection_id.as_ref(), Some(&app.collections[0].id));
        app.collections[0].id.clone()
    });
    h.right_click("cURL import");
    h.click("Add folder");
    let folder = h.read(|app| app.collections[0].folders[0].name.clone());
    h.click("Import");
    assert_eq!(h.read(|app| app.import_collection.clone()), Some(cid));
    h.pick("Folder: Top of the collection", &folder);
    h.fill("cURL command", "curl https://httpbin.test/folder-target");
    h.click("Import cURL");
    h.read(|app| {
        let requests = &app.collections[0].folders[0].requests;
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, "https://httpbin.test/folder-target");
    });
}

#[gpui_kit::test]
fn an_invalid_curl_command_keeps_the_text_and_creates_nothing(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Import");
    for text in ["wget https://a.test", "curl --unknown https://a.test"] {
        h.update(|app| app.error = None);
        h.fill("cURL command", text);
        h.click("Import cURL");
        h.read(|app| {
            assert!(app.error.is_some() && app.show_import);
            assert_eq!(app.import_text, text);
            assert!(app.collections.is_empty() && app.tab_manager.tabs.is_empty());
        });
    }
}

// ---- Collections and tabs ---------------------------------------------------------------

#[test]
fn actions_manage_collections_requests_and_drafts() {
    let _profile = Profile::new();
    let mut app = app_with_collection();
    let cid = app.collections[0].id.clone();
    app.send_request();
    assert!(!app.save_tab("missing", None));
    app.action(Action::Add(cid.clone(), None));
    let tid = app.tab_manager.active_tab().unwrap().id.clone();
    let rid = app.tab_manager.active_tab().unwrap().request.id.clone();
    app.tab_manager.active_tab_mut().unwrap().request.name = "Saved".into();
    assert!(app.save_tab(&tid, None));
    app.action(Action::Duplicate(cid.clone(), rid.clone()));
    assert_eq!(app.collections[0].requests.len(), 2);
    app.action(Action::Delete(cid.clone(), rid));
    assert_eq!(app.collections[0].requests.len(), 1);
    let tab = app.tab_manager.active_tab().unwrap();
    assert!(tab.collection_id.is_none());
    app.action(Action::NewFolder(cid.clone(), None));
    let fid = app.collections[0].folders[0].id.clone();
    app.action(Action::Add(cid.clone(), Some(fid.clone())));
    assert_eq!(app.collections[0].folders[0].requests.len(), 1);
    app.action(Action::DeleteFolder(cid.clone(), fid));
    app.persist_drafts();
    assert!(!RustApiApp::default().tab_manager.tabs.is_empty());
    app.action(Action::DeleteCollection(cid));
    assert!(app.collections.is_empty());
}

#[test]
fn actions_reject_stale_ids_and_rename_what_was_clicked() {
    let _profile = Profile::new();
    let mut app = app_with_collection();
    let cid = app.collections[0].id.clone();
    for action in [
        Action::Add("missing".into(), None),
        Action::Delete(cid.clone(), "missing".into()),
        Action::Duplicate(cid.clone(), "missing".into()),
        Action::Rename(cid.clone(), "missing".into(), false),
        Action::Export("missing".into()),
        Action::DeleteCollection("missing".into()),
    ] {
        app.action(action);
    }
    assert!(!app.tab_manager.has_tabs());
    app.action(Action::Add(cid.clone(), None));
    let rid = app.tab_manager.active_tab().unwrap().request.id.clone();
    app.tab_manager.open_tab(ApiRequest::new("Different"), None);
    app.action(Action::Rename(cid, rid.clone(), false));
    assert_eq!(app.rename.as_ref().unwrap().1, rid);
    assert_eq!(
        app.tab_manager.active_tab().unwrap().request.name,
        "Different"
    );
}

#[gpui_kit::test]
fn the_sidebar_creates_renames_duplicates_and_deletes(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Create a collection");
    // The name is ready to be typed.
    h.type_text("Billing");
    h.key("enter");
    assert_eq!(h.read(|app| app.collections[0].name.clone()), "Billing");
    assert!(!h.has("New collection dialog"));

    h.right_click("Billing");
    h.click("Add request");
    assert_eq!(h.read(|app| app.collections[0].requests.len()), 1);
    let name = h.request().name;
    let row = format!("GET {name}");
    h.right_click(&row);
    h.click("Rename");
    h.fill("New name", "List invoices");
    h.click("Rename");
    assert!(h.has("GET List invoices"));
    assert_eq!(
        storage::load_all_collections()[0].requests[0].name,
        "List invoices"
    );
    assert_eq!(h.request().name, "List invoices");

    h.right_click("GET List invoices");
    h.click("Duplicate");
    assert_eq!(h.read(|app| app.collections[0].requests.len()), 2);

    // Deleting asks first.
    h.right_click("GET List invoices");
    h.click("Delete request");
    h.key("escape");
    assert_eq!(h.read(|app| app.collections[0].requests.len()), 2);
    h.right_click("GET List invoices");
    h.click("Delete request");
    h.click("Delete request");
    assert_eq!(h.read(|app| app.collections[0].requests.len()), 1);

    h.right_click("Billing");
    h.click("Delete collection");
    h.click("Delete collection");
    assert!(h.read(|app| app.collections.is_empty()));
    assert_eq!(saved_collections(), 0);
}

#[gpui_kit::test]
fn the_sidebar_searches_folds_and_opens_requests(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, app_for_dragging());
    h.fill("Search requests", "brav");
    assert!(h.has("GET Bravo") && !h.has("GET Alpha") && !h.has("Target"));
    h.fill("Search requests", "nothing like this");
    assert!(h.sees("No matching requests"));
    h.fill("Search requests", "");
    h.click("Source");
    assert!(!h.has("GET Alpha") && h.has("GET Xray"));
    h.click("Source");
    h.click("GET Alpha");
    assert_eq!(h.request().name, "Alpha");
    h.click("GET Alpha");
    assert_eq!(h.read(|app| app.tab_manager.tabs.len()), 1);
}

#[gpui_kit::test]
fn settings_and_moves_change_the_saved_collection(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, app_for_dragging());
    h.right_click("Source");
    h.click("Collection settings");
    h.fill("Name", "Renamed");
    h.fill("New variable name", "host");
    h.click("Add variable");
    h.fill("Variable value", "https://example.test");
    h.click("Save");
    let saved = storage::load_all_collections();
    let renamed = saved.iter().find(|c| c.name == "Renamed").unwrap();
    assert_eq!(renamed.variables["host"], "https://example.test");

    h.right_click("GET Alpha");
    h.click("Move to folder or collection");
    h.pick("Collection: Renamed", "Target");
    h.pick("Folder: Top of the collection", "Box");
    h.click("Move");
    h.read(|app| {
        let target = app.collections.iter().find(|c| c.name == "Target").unwrap();
        assert_eq!(target.folders[0].requests[0].name, "Alpha");
    });
    h.right_click("GET Charlie");
    h.click("Move up");
    assert!(h.find("GET Charlie").bounds().top() < h.find("GET Bravo").bounds().top());
}

#[gpui_kit::test]
fn saving_a_new_request_asks_where_it_belongs(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("New request");
    // A new request is ready for its URL.
    h.type_text("https://example.test/a");
    assert_eq!(h.request().url, "https://example.test/a");
    h.fill("Request name", "First");
    assert!(h.modified());
    h.shortcut("s");
    h.click("New collection");
    h.fill("Collection name", "Fresh");
    h.click("Create");
    h.click("Save");
    assert!(!h.modified());
    let saved = storage::load_all_collections();
    assert_eq!(saved[0].name, "Fresh");
    assert_eq!(saved[0].requests[0].url, "https://example.test/a");
    // From now on it saves in place.
    h.fill("Request URL", "https://example.test/b");
    h.shortcut("s");
    assert!(!h.modified());
    assert_eq!(
        storage::load_all_collections()[0].requests[0].url,
        "https://example.test/b"
    );
}

#[gpui_kit::test]
fn closing_a_changed_tab_offers_to_save_it(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, app_for_dragging());
    h.click("GET Alpha");
    h.fill("Request URL", "https://changed.test");
    h.click("Close Alpha");
    h.click("Cancel");
    assert_eq!(h.read(|app| app.tab_manager.tabs.len()), 1);
    h.shortcut("w");
    h.click("Save");
    assert!(h.read(|app| app.tab_manager.tabs.is_empty()));
    let saved = storage::load_all_collections();
    let source = saved.iter().find(|c| c.name == "Source").unwrap();
    assert_eq!(source.requests[0].url, "https://changed.test");

    h.click("GET Bravo");
    h.fill("Request URL", "https://unwanted.test");
    h.shortcut("w");
    h.click("Discard changes");
    assert!(h.read(|app| app.tab_manager.tabs.is_empty()));
    assert_eq!(h.read(|app| app.collections[0].requests[1].url.clone()), "");
    // Without changes there is nothing to ask.
    h.click("GET Charlie");
    h.shortcut("w");
    assert!(h.read(|app| app.tab_manager.tabs.is_empty()));
}

#[gpui_kit::test]
fn quitting_with_changes_asks_and_can_keep_drafts(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    app.tab_manager.open_tab(ApiRequest::new("Unsaved"), None);
    assert!(app.may_close());
    app.tab_manager.active_tab_mut().unwrap().is_modified = true;
    let mut h = Harness::new(cx, app);
    assert!(!h.update(|app| app.may_close()));
    assert!(h.sees("Quit with unsaved requests?"));
    h.click("Cancel");
    assert!(!h.read(|app| app.exit_pending));
    h.update(|app| app.may_close());
    h.click_and_leave("Keep drafts and quit");
    assert!(h.cx.windows().is_empty());
    drop(h);
    let next = RustApiApp::default();
    let draft = next.tab_manager.active_tab().unwrap();
    assert!(draft.is_modified && draft.request.name == "Unsaved");
}

#[gpui_kit::test]
fn state_is_saved_on_the_way_out_and_only_to_its_own_workspace(_cx: &mut TestAppContext) {
    let profile = Profile::new();
    let mut app = RustApiApp::default();
    app.persist_on_exit();
    for file in ["state.json", "history.json"] {
        assert!(profile.path().join(file).is_file(), "{file}");
    }
    let other = tempfile::tempdir().unwrap();
    std::env::set_var("RUSTAPI_DATA_DIR", other.path());
    app.persist_on_exit();
    assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
}

// ---- Sending ----------------------------------------------------------------------------

#[gpui_kit::test]
fn a_request_is_sent_shown_and_kept_in_the_history(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let server = rustapi::local_http::Server::start(0, |_| rustapi::local_http::Response {
        status: 200,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body: br#"{"greeting":"hello"}"#.to_vec(),
    })
    .unwrap();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.shortcut("t");
    h.fill("Request URL", &format!("http://{}/hi", server.address));
    h.key("enter");
    h.wait(|app| app.tab_manager.active_tab().unwrap().response.is_some());
    assert!(h.sees("200"));
    let body = h.find("Response body").value().map(String::from);
    assert!(body.unwrap().contains("\"greeting\": \"hello\""));
    h.click("History");
    let entry = format!("GET http://{}/hi", server.address);
    h.click(&entry);
    assert_eq!(h.read(|app| app.tab_manager.tabs.len()), 2);
    assert_eq!(h.read(|app| app.page), Page::Requests);
    h.click("History");
    h.click("Clear history");
    h.click("Clear history");
    assert!(storage::load_history().entries.is_empty());
    assert!(h.sees("Nothing sent yet"));
}

#[gpui_kit::test]
fn a_failed_request_says_why_and_a_pending_one_can_be_cancelled(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("New request");
    h.fill("Request URL", "://invalid");
    h.click("Send");
    h.wait(|app| app.tab_manager.active_tab().unwrap().pending.is_none());
    assert!(h.sees("Failed"));
    let error = h.read(|app| {
        let response = app.tab_manager.active_tab().unwrap().response.clone();
        response.unwrap().error.unwrap()
    });
    assert!(h.sees(&error));
    assert_eq!(storage::load_history().entries.len(), 1);
    // While it is on its way, the button that sends becomes the one that stops.
    let cancel = Cancellation::default();
    let kept = cancel.clone();
    h.update(|app| {
        app.tab_manager.active_tab_mut().unwrap().pending = Some(("run".into(), kept));
    });
    assert!(h.sees("Waiting for the response") && !h.has("Send"));
    h.click("Cancel request");
    assert!(cancel.is_cancelled());
}

#[gpui_kit::test]
fn a_stale_sign_in_does_not_apply_to_a_changed_configuration(_cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    let request = ApiRequest {
        auth: AuthConfig {
            auth_type: AuthType::OAuth2,
            oauth: OAuthConfig {
                client_id: "first".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let binding = authorization_binding(&request.auth.oauth).unwrap();
    app.tab_manager.open_tab(request, None);
    let id = app.tab_manager.active_tab().unwrap().id.clone();
    let tab = app.tab_manager.active_tab_mut().unwrap();
    tab.request.auth.oauth.client_id = "changed".into();
    app.sender
        .send(AsyncMessage::Authorized {
            epoch: app.epoch,
            tab_id: id,
            binding,
            result: Ok("private-code".into()),
        })
        .unwrap();
    app.process_messages();
    let tab = app.tab_manager.active_tab().unwrap();
    assert!(tab.request.auth.oauth.code.is_empty());
    assert!(app.error.unwrap().contains("changed"));
}

#[gpui_kit::test]
fn the_runner_reports_and_exports_a_run(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let server = rustapi::local_http::Server::start(0, |_| rustapi::local_http::Response {
        status: 200,
        headers: vec![],
        body: b"ok".to_vec(),
    })
    .unwrap();
    let mut collection = Collection::new("Checks");
    for (name, url) in [
        ("Works", format!("http://{}", server.address)),
        ("Breaks", "://invalid".into()),
    ] {
        let mut request = ApiRequest::new(name);
        request.url = url;
        collection.requests.push(request);
    }
    let mut app = RustApiApp::default();
    assert!(app.commit_collection(collection));
    let (json, junit) = (
        profile.path().join("report.json"),
        profile.path().join("report.xml"),
    );
    let data = profile.path().join("rows.csv");
    std::fs::write(&data, "id\n1\n2\n").unwrap();
    let _files = Selections::new(vec![
        (Kind::Open, vec![data]),
        (Kind::Save, vec![json.clone()]),
        (Kind::Save, vec![junit.clone()]),
    ]);
    let mut h = Harness::new(cx, app);
    h.click("Runner");
    h.click("Choose");
    h.click("Run");
    h.wait(|app| app.run_cancel.is_none() && app.report.is_some());
    assert!(h.sees("2 of 4 requests passed"));
    h.click("Export JSON");
    h.click("Export JUnit");
    assert!(std::fs::read_to_string(json).unwrap().contains("Works"));
    assert!(std::fs::read_to_string(junit)
        .unwrap()
        .contains("<testsuite"));
    // A failure is open already; a pass opens on demand.
    assert!(h.sees("Failed: Breaks"));
}

// ---- Pages, dialogs and the window ------------------------------------------------------

#[gpui_kit::test]
fn every_page_opens_from_the_rail_in_both_themes(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, app_for_dragging());
    for theme in ["Light", "Dark"] {
        h.pick("Theme", theme);
        for (page, name, _) in Page::ALL {
            h.click(name);
            assert_eq!(h.read(|app| app.page), page);
            assert_eq!(h.find(name).selected(), Some(true), "{name}");
        }
    }
    assert_eq!(RustApiApp::default().theme, ThemeChoice::Dark);
}

#[gpui_kit::test]
fn every_page_fits_the_smallest_window(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::sized(cx, app_for_dragging(), 800., 600.);
    h.click("GET Alpha");
    for (_, name, _) in Page::ALL {
        h.click(name);
        let status = h.find("Console").bounds();
        assert!(
            status.bottom() <= px(600.),
            "{name} pushes the status bar out"
        );
    }
    h.click("Requests");
    let send = h.find("Send").bounds();
    assert!(send.right() <= px(800.) && send.size.width > px(30.));
}

#[gpui_kit::test]
fn every_dialog_closes_with_escape_and_its_close_button(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    type Open = fn(&mut RustApiApp);
    let dialogs: [(&str, Open); 10] = [
        ("New collection", |a| a.show_new_collection = true),
        ("Import", |a| a.show_import = true),
        ("Generate code", |a| a.show_code = true),
        ("Quit with unsaved requests?", |a| a.exit_pending = true),
        ("Clear the history?", |a| {
            a.confirm = Some(Confirm {
                title: "Clear the history?".into(),
                message: "Sure?".into(),
                button: "Clear history",
                removal: Removal::History,
            });
        }),
        ("Save request", |a| {
            a.save_as = a.tab_manager.active_tab().map(|t| t.id.clone());
        }),
        ("Save this request?", |a| {
            a.close_pending = a.tab_manager.active_tab().map(|t| t.id.clone());
        }),
        ("Rename", |a| {
            let c = &a.collections[0];
            a.action(Action::Rename(
                c.id.clone(),
                c.requests[0].id.clone(),
                false,
            ));
        }),
        ("Collection settings", |a| {
            a.action(Action::Edit(a.collections[0].id.clone(), None));
        }),
        ("Move request", |a| {
            let c = &a.collections[0];
            a.action(Action::Move(c.id.clone(), c.requests[0].id.clone()));
        }),
    ];
    let mut app = app_for_dragging();
    app.tab_manager.open_tab(ApiRequest::new("Open"), None);
    let mut h = Harness::new(cx, app);
    for (name, open) in dialogs {
        for escape in [true, false] {
            h.update(open);
            assert!(h.read(|app| app.has_modal()), "{name} did not open");
            assert!(h.sees(name), "{name}: {:?}", h.text());
            if escape {
                h.key("escape");
            } else {
                h.click("Close dialog");
            }
            assert!(!h.read(|app| app.has_modal()), "{name} stayed open");
        }
    }
    // Nothing behind a dialog reacts to shortcuts.
    h.update(|app| app.show_import = true);
    h.shortcut("t");
    assert_eq!(h.read(|app| app.tab_manager.tabs.len()), 1);
}

#[gpui_kit::test]
fn generated_code_follows_the_language_and_hides_credentials(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    let mut request = ApiRequest::new("Secret");
    request.url = "https://example.test".into();
    request.auth = AuthConfig {
        auth_type: AuthType::BearerToken,
        bearer_token: "private-token".into(),
        ..Default::default()
    };
    app.tab_manager.open_tab(request, None);
    let mut h = Harness::new(cx, app);
    h.click("Generate code");
    h.click("Copy code");
    let curl = h.copied();
    assert!(curl.contains("curl") && !curl.contains("private-token"));
    h.pick("Language: cURL", "Python");
    h.click("Include credentials");
    h.click("Copy code");
    let python = h.copied();
    assert!(python.contains("requests") && python.contains("private-token"));
    h.click("Close");
    assert!(!h.read(|app| app.show_code));
}

#[gpui_kit::test]
fn environments_are_edited_saved_selected_and_deleted(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let exported = profile.path().join("exported.json");
    let _files = Selections::new(vec![(Kind::Save, vec![exported.clone()])]);
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Variables");
    h.click("New environment");
    h.fill("Environment name", "Staging");
    h.click("Add row");
    h.fill("Key", "host");
    h.fill("Value", "https://staging.test");
    h.click("Save environment");
    let saved = storage::load_all_environments();
    assert_eq!(saved[0].name, "Staging");
    assert_eq!(saved[0].variables[0].value, "https://staging.test");
    h.click("Dismiss notice");
    h.click("Export (redacted)");
    assert!(exported.exists());

    h.pick("Environment: No environment", "Staging");
    assert_eq!(
        h.read(|app| app.environment().unwrap().name.clone()),
        "Staging"
    );
    // A value of one's own wins, and never reaches the shared file.
    h.click("Local overrides");
    h.fill("New variable name", "host");
    h.fill("New variable value", "http://localhost");
    h.key("enter");
    let request = ApiRequest::default();
    assert_eq!(
        h.read(|app| app.variables_for_request(&request).merged()["host"].clone()),
        "http://localhost"
    );
    assert!(!std::fs::read_to_string(&exported)
        .unwrap()
        .contains("localhost"));
    h.click("Globals");
    h.fill("New variable name", "team");
    h.fill("New variable value", "core");
    h.click("Add global variable");
    assert_eq!(
        storage::GlobalVariables::load(profile.path())
            .unwrap()
            .variables["team"],
        "core"
    );
    h.click("Remove variable");
    h.click("Environments");
    h.click("Delete environment");
    h.click("Delete environment");
    assert!(storage::load_all_environments().is_empty());
    assert!(h.has("Environment: No environment"));
}

#[gpui_kit::test]
fn cookies_can_be_added_edited_and_cleared(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Cookies");
    h.fill("Site URL", "https://example.test/");
    h.fill("Set-Cookie value", "session=private; Path=/; Secure");
    h.click("Set cookie");
    assert!(h.sees("session") && h.sees("example.test"));
    assert!(!h.text().iter().any(|text| text.contains("private")));
    h.click("Edit");
    h.click("Clear all cookies");
    if h.read(|app| app.has_modal()) {
        h.click("Clear all cookies");
    }
    assert!(!h.has("Edit"));
}

#[gpui_kit::test]
fn the_browser_bridge_pairs_and_stops(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Cookies");
    h.click("Enable browser connection");
    assert!(h.read(|app| app.error.is_none()));
    h.click("Copy private pairing URL");
    assert!(h.copied().starts_with("http://127.0.0.1:"));
    h.click("Disable browser connection");
    assert!(h.has("Enable browser connection"));
    h.click("Setup guide");
    assert!(h.cx.opened_url().is_some());
}

#[gpui_kit::test]
fn documents_are_written_reopened_and_recovered(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    h.click("Documents");
    h.fill("File name", "WORKSPACE-README.md");
    h.fill("Document text", "# API guide\nLocal text");
    h.click("Save document");
    assert_eq!(
        storage::read_document(profile.path(), "WORKSPACE-README.md").unwrap(),
        "# API guide\nLocal text"
    );
    h.click("New document");
    h.fill("File name", "Draft.md");
    h.fill("Document text", "Unsaved local text");
    h.update(|app| app.persist_on_exit());
    let recovered = DocumentEditor::recover();
    assert_eq!(recovered.name, "Draft.md");
    assert_eq!(recovered.text, "Unsaved local text");
    h.click("Discard changes");
    h.click("WORKSPACE-README.md");
    assert_eq!(
        h.read(|app| app.documents.text.clone()),
        "# API guide\nLocal text"
    );
}

#[gpui_kit::test]
fn the_console_copies_redacted_events_filters_and_clears(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let app = RustApiApp::default();
    let log = &app.service.debug;
    log.push(
        "network",
        "info",
        serde_json::json!({"event":"request","method":"GET","url":"https://a.test"}),
    );
    for (error, cancelled) in [(false, false), (true, false), (true, true)] {
        log.push(
            "network",
            "info",
            serde_json::json!({"event":"response","status":200,"total_ms":7,"error":error,"cancelled":cancelled}),
        );
    }
    log.push(
        "script",
        "warn",
        serde_json::json!({"args":["hello",{"a":1}]}),
    );
    log.push("execution", "info", serde_json::json!({"event":"skipped"}));
    let mut h = Harness::new(cx, app);
    h.click("Console");
    h.click("Copy redacted events");
    assert!(h.copied().contains("200"));
    for line in [
        "Request GET https://a.test",
        "Response 200 in 7 ms",
        "Request failed after 7 ms",
        "Request cancelled after 7 ms",
        "Script warn: hello {\"a\":1}",
        "execution: skipped",
    ] {
        assert!(h.sees(line), "{line} is missing");
    }
    h.fill("Filter console", "hello");
    assert!(!h.sees("Response 200") && h.sees("Script warn"));
    h.click("Clear console");
    assert!(h.read(|app| app.service.debug.snapshot().is_empty()));
    h.click("Close panel");
    assert!(h.read(|app| app.dock.is_none()));
}

#[gpui_kit::test]
fn the_inspector_shows_what_would_be_sent(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    let mut request = ApiRequest::new("Inspected");
    request
        .headers
        .push(KeyValue::new("X-Trace", "trace-value"));
    app.tab_manager.open_tab(request, None);
    app.global_variables
        .variables
        .insert("host".into(), "example.test".into());
    let mut h = Harness::new(cx, app);
    h.click("Variables in use");
    assert!(h.sees("example.test") && h.sees("Global"));
    assert!(h.sees("[masked]") && !h.text().iter().any(|t| t == "trace-value"));
    h.click("Reveal values, including credentials");
    assert!(h.text().iter().any(|t| t == "trace-value"));
    // Reopening starts masked again.
    h.click("Close panel");
    h.click("Variables in use");
    assert!(!h.text().iter().any(|t| t == "trace-value"));
}

#[gpui_kit::test]
fn a_workspace_opens_with_its_own_content(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let other = tempfile::tempdir().unwrap();
    let _files = Selections::new(vec![(Kind::Folder, vec![other.path().to_owned()])]);
    let mut h = Harness::new(cx, app_with_collection());
    let name = h.read(|_| storage::get_app_data_dir());
    let menu = format!("Workspace: {}", name.file_name().unwrap().to_string_lossy());
    h.pick("Theme", "Light");
    h.pick(&menu, "Open or create workspace");
    // The new workspace has a theme of its own.
    let canvas = h.on_window(|_, cx| crate::ui::theme::palette(cx).canvas);
    assert_eq!(canvas, crate::ui::theme::DARK.canvas);
    assert!(h.read(|app| app.collections.is_empty()));
    assert!(other.path().join("collections").is_dir());
}

#[gpui_kit::test]
fn an_example_is_captured_saved_and_tried_again(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut app = app_with_collection();
    let cid = app.collections[0].id.clone();
    app.action(Action::Add(cid, None));
    let rid = app.tab_manager.active_tab().unwrap().request.id.clone();
    app.tab_manager.active_tab_mut().unwrap().response = Some(ApiResponse {
        status: 201,
        body: "{\"id\":9}".into(),
        ..Default::default()
    });
    let mut h = Harness::new(cx, app);
    h.click("Saved examples (0)");
    h.click("Save response as example");
    h.shortcut("s");
    let saved = storage::load_all_collections();
    let example = saved[0].request(&rid).unwrap().examples[0].clone();
    // It is listed below its request; picking it opens a copy with the kept answer.
    h.click(&format!("Example: {}", example.name));
    h.read(|app| {
        let tried = app.tab_manager.active_tab().unwrap();
        assert_ne!(tried.request.id, rid);
        assert_eq!(tried.response.as_ref().unwrap().status, 201);
        assert!(tried.collection_id.is_none());
    });
    assert_eq!(saved[0].request(&rid).unwrap().examples.len(), 1);
}

// ---- Drag and drop ----------------------------------------------------------------------

/// Two saved collections: "Source" with requests A, B, C and "Target" with X and folder "Box".
fn app_for_dragging() -> RustApiApp {
    let mut app = RustApiApp::default();
    let mut source = Collection::new("Source");
    source.requests = ["Alpha", "Bravo", "Charlie"].map(ApiRequest::new).into();
    let mut target = Collection::new("Target");
    target.requests.push(ApiRequest::new("Xray"));
    target.folders.push(rustapi::models::Folder::new("Box"));
    assert!(app.commit_collection(source));
    assert!(app.commit_collection(target));
    app
}
fn names(c: &Collection) -> Vec<String> {
    child_order(&c.requests, &c.folders, &c.order)
        .iter()
        .map(|id| {
            c.requests
                .iter()
                .find(|r| &r.id == id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "[folder]".into())
        })
        .collect()
}
fn names_in(h: &Harness, index: usize) -> Vec<String> {
    h.read(|app| names(&app.collections[index]))
}

#[test]
fn moving_a_request_takes_its_open_tab_along() {
    let _profile = Profile::new();
    let mut app = app_for_dragging();
    let (source, target) = (app.collections[0].id.clone(), app.collections[1].id.clone());
    let folder = app.collections[1].folders[0].id.clone();
    let request = app.collections[0].requests[0].clone();
    app.tab_manager
        .open_tab(request.clone(), Some(source.clone()));
    app.action(Action::MoveTo(
        source,
        request.id.clone(),
        target.clone(),
        Some(folder),
        None,
    ));
    assert_eq!(names(&app.collections[0]), ["Bravo", "Charlie"]);
    assert_eq!(app.collections[1].folders[0].requests[0].id, request.id);
    assert_eq!(app.tab_manager.tabs[0].collection_id, Some(target));
}

#[gpui_kit::test]
fn dragging_reorders_requests_above_and_below_a_row(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, app_for_dragging());
    let to = above(h.find("GET Alpha").bounds());
    h.drag("GET Charlie", to);
    assert_eq!(names_in(&h, 0), ["Charlie", "Alpha", "Bravo"]);
    let to = below(h.find("GET Bravo").bounds());
    h.drag("GET Charlie", to);
    assert_eq!(names_in(&h, 0), ["Alpha", "Bravo", "Charlie"]);
    // Onto the lower half of the row just above: it is already there.
    let to = below(h.find("GET Alpha").bounds());
    h.drag("GET Bravo", to);
    assert_eq!(names_in(&h, 0), ["Alpha", "Bravo", "Charlie"]);
    assert!(h.read(|app| app.error.is_none()));
    // The order is saved, not only shown.
    let saved = storage::load_all_collections();
    let source = saved.iter().find(|c| c.name == "Source").unwrap();
    assert_eq!(names(source), ["Alpha", "Bravo", "Charlie"]);
}

#[gpui_kit::test]
fn dragging_moves_requests_to_the_shown_place_in_another_collection(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut app = app_for_dragging();
    let alpha = app.collections[0].requests[0].clone();
    let source = app.collections[0].id.clone();
    let target = app.collections[1].id.clone();
    app.tab_manager.open_tab(alpha, Some(source));
    let mut h = Harness::new(cx, app);
    let to = above(h.find("GET Xray").bounds());
    h.drag("GET Alpha", to);
    assert_eq!(names_in(&h, 0), ["Bravo", "Charlie"]);
    assert_eq!(names_in(&h, 1), ["Alpha", "Xray", "[folder]"]);
    assert_eq!(
        h.read(|app| app.tab_manager.tabs[0].collection_id.clone()),
        Some(target)
    );
    // Last request row before a folder: below it means before the folder.
    let to = below(h.find("GET Xray").bounds());
    h.drag("GET Bravo", to);
    assert_eq!(names_in(&h, 1), ["Alpha", "Xray", "Bravo", "[folder]"]);
}

#[gpui_kit::test]
fn dragging_onto_folders_collections_and_empty_areas(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, app_for_dragging());
    let to = h.find("Box").bounds().center();
    h.drag("GET Alpha", to);
    assert_eq!(
        h.read(|app| app.collections[1].folders[0].requests[0].name.clone()),
        "Alpha"
    );
    let to = h.find("Source").bounds().center();
    h.drag("GET Alpha", to);
    assert!(h.read(|app| app.collections[1].folders[0].requests.is_empty()));
    assert_eq!(names_in(&h, 0), ["Bravo", "Charlie", "Alpha"]);
    // The "Empty folder" area is the line under the folder's header.
    let header = h.find("Box").bounds();
    h.drag(
        "GET Bravo",
        point(header.center().x, header.bottom() + px(12.)),
    );
    assert_eq!(
        h.read(|app| app.collections[1].folders[0].requests[0].name.clone()),
        "Bravo"
    );
    assert!(h.update(|app| app.commit_collection(Collection::new("Vacant"))));
    let header = h.find("Vacant").bounds();
    h.drag(
        "GET Charlie",
        point(header.center().x, header.bottom() + px(14.)),
    );
    assert_eq!(names_in(&h, 2), ["Charlie"]);
    assert!(h.read(|app| app.error.is_none()));
}

#[gpui_kit::test]
fn escape_or_a_drop_elsewhere_cancels_a_drag(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, app_for_dragging());
    let over = above(h.find("GET Xray").bounds());
    let shown = |h: &mut Harness| h.text().iter().filter(|t| *t == "Alpha").count();
    assert_eq!(shown(&mut h), 1);
    h.drag_hold("GET Alpha", over);
    assert_eq!(shown(&mut h), 2, "The dragged request follows the pointer");
    h.key("escape");
    h.drop_at(over);
    assert_eq!(shown(&mut h), 1);
    h.drag("GET Alpha", point(px(1200.), px(1200.)));
    assert_eq!(names_in(&h, 0), ["Alpha", "Bravo", "Charlie"]);
    assert_eq!(names_in(&h, 1), ["Xray", "[folder]"]);
    // A plain click still opens the request.
    h.click("GET Alpha");
    assert_eq!(h.request().name, "Alpha");
}

#[test]
fn failed_moves_keep_the_request_and_leave_an_open_move_dialog_alone() {
    let _profile = Profile::new();
    let mut app = app_for_dragging();
    let source = app.collections[0].id.clone();
    let target = app.collections[1].id.clone();
    let rid = app.collections[0].requests[0].id.clone();
    for destination in [&source, &target] {
        app.error = None;
        app.action(Action::MoveTo(
            source.clone(),
            rid.clone(),
            destination.clone(),
            Some("deleted-folder".into()),
            None,
        ));
        assert!(app.error.as_ref().unwrap().contains("no longer exists"));
        assert!(app.collections[0].request(&rid).is_some());
        assert_eq!(app.collections[1].requests.len(), 1);
    }
    // The same request ID already in the target is refused.
    let twin = app.collections[0].requests[0].clone();
    let mut copy = app.collections[1].clone();
    copy.requests.push(twin);
    assert!(app.commit_collection(copy));
    app.action(Action::MoveTo(
        source.clone(),
        rid.clone(),
        target.clone(),
        None,
        None,
    ));
    assert!(app.error.as_ref().unwrap().contains("this request ID"));
    assert!(app.collections[0].request(&rid).is_some());

    let folder = app.collections[1].folders[0].id.clone();
    app.action(Action::MoveFolder(target.clone(), folder.clone()));
    let other = app.collections[0].requests[1].id.clone();
    app.action(Action::MoveTo(source, other, target.clone(), None, None));
    assert_eq!(app.move_request, Some((target, folder)));
    assert!(app.moving_folder);
}

#[test]
fn a_request_that_returns_to_a_collection_goes_last_not_to_its_old_place() {
    let _profile = Profile::new();
    let mut app = app_for_dragging();
    let source = app.collections[0].id.clone();
    let target = app.collections[1].id.clone();
    let mut c = app.collections[0].clone();
    c.order = c.requests.iter().map(|r| r.id.clone()).collect();
    let rid = c.requests[0].id.clone();
    assert!(app.commit_collection(c));
    for (from, to) in [(&source, &target), (&target, &source)] {
        app.action(Action::MoveTo(
            from.clone(),
            rid.clone(),
            to.clone(),
            None,
            None,
        ));
    }
    assert_eq!(names(&app.collections[0]), ["Bravo", "Charlie", "Alpha"]);
}
