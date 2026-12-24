use super::*;
use crate::test_support::{Harness, Profile};

struct ChosenFile(Option<std::path::PathBuf>);
impl CollectionDialogs for ChosenFile {
    fn import(&self) -> Option<std::path::PathBuf> {
        self.0.clone()
    }
    fn export(&self, _: &str) -> Option<std::path::PathBuf> {
        self.0.clone()
    }
}
fn app_with_collection() -> RustApiApp {
    let mut app = RustApiApp::default();
    assert!(app.commit_collection(Collection::new("Managed")));
    app
}

#[test]
fn saving_local_vault_never_persists_external_or_session_secrets() {
    let profile = Profile::new();
    let app = RustApiApp {
        show_vault: true,
        vault_unlocked: true,
        vault_password: "isolated-test-vault-password".into(),
        secret_name: "saved".into(),
        secret_value: "local-value".into(),
        session_secrets: BTreeMap::from([
            ("ext/provider".into(), "external-value".into()),
            ("team_token".into(), "session-value".into()),
        ]),
        ..Default::default()
    };
    let mut h = Harness::new(app, |ui, app| app.vault_window(ui.ctx()));
    h.click("Save secret");
    let saved = rustapi::secrets::load(
        &profile.directory.path().join(".local/vault.json"),
        "isolated-test-vault-password",
    )
    .unwrap();
    assert_eq!(
        saved,
        BTreeMap::from([("saved".into(), "local-value".into())])
    );
    assert_eq!(h.state.execution_secrets().len(), 3);
    h.click("Lock vault");
    assert!(h.state.execution_secrets().is_empty());
    assert!(!h.state.vault_unlocked);
}

#[test]
fn lossy_import_review_cancel_and_accept_control_persistence() {
    let profile = Profile::new();
    let source = profile.directory.path().join("source.json");
    let bytes = include_bytes!("../fixtures/import/metadata-gaps.json");
    std::fs::write(&source, bytes).unwrap();
    let app = RustApiApp {
        dialogs: Box::new(ChosenFile(Some(source.clone()))),
        ..Default::default()
    };
    let mut harness = Harness::new(app, |ui: &mut egui::Ui, app: &mut RustApiApp| {
        app.render(ui)
    });
    harness.state.choose_import();
    harness.refresh();
    assert!(harness.state.pending_import.is_some());
    assert!(harness.state.collections.is_empty());
    assert_eq!(
        std::fs::read_dir(storage::get_collections_dir())
            .unwrap()
            .count(),
        0
    );
    harness.click("Cancel import");
    assert!(harness.state.pending_import.is_none());
    assert!(harness.state.collections.is_empty());
    assert_eq!(
        std::fs::read_dir(storage::get_collections_dir())
            .unwrap()
            .count(),
        0
    );
    harness.state.choose_import();
    harness.refresh();
    harness.click("Import with omissions");
    assert!(harness.state.pending_import.is_none());
    assert_eq!(harness.state.collections.len(), 1);
    assert_eq!(
        std::fs::read_dir(storage::get_collections_dir())
            .unwrap()
            .count(),
        1
    );
    harness.refresh();
    assert_eq!(harness.state.collections.len(), 1);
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
    assert_eq!(
        std::fs::read_dir(other.path().join("collections"))
            .unwrap()
            .count(),
        0
    );
}
#[test]
fn file_dialog_commands_handle_chosen_files_and_cancellation() {
    let profile = Profile::new();
    let source = profile.directory.path().join("input.json");
    let original = serde_json::to_vec(&Collection::new("Imported")).unwrap();
    std::fs::write(&source, &original).unwrap();
    let app = RustApiApp {
        dialogs: Box::new(ChosenFile(Some(source.clone()))),
        ..Default::default()
    };
    let mut h = Harness::new(app, |ui: &mut egui::Ui, app: &mut RustApiApp| {
        app.render(ui)
    });
    h.click("Import");
    h.click("Choose collection or environment JSON");
    assert_eq!(h.state.collections[0].name, "Imported");
    assert_eq!(std::fs::read(&source).unwrap(), original);
    let id = h.state.collections[0].id.clone();
    h.state.dialogs = Box::new(ChosenFile(None));
    h.click("Choose collection or environment JSON");
    assert_eq!(h.state.collections.len(), 1);
    h.state.action(Action::Export(id.clone()));
    let exported = profile.directory.path().join("export.json");
    h.state.dialogs = Box::new(ChosenFile(Some(exported.clone())));
    h.state.action(Action::Export(id));
    assert_eq!(
        storage::load_collection(&exported).unwrap().name,
        "Imported"
    );
}
#[test]
fn application_manages_collections_requests_tabs_and_persistent_state() {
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
    assert!(app
        .tab_manager
        .active_tab()
        .unwrap()
        .collection_id
        .is_none());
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
fn application_renders_welcome_toolbar_editor_modals_and_history_actions() {
    let _profile = Profile::new();
    let mut h = Harness::new(
        app_with_collection(),
        |ui: &mut egui::Ui, app: &mut RustApiApp| app.render(ui),
    );
    h.right_click("Managed");
    h.click("Add request");
    assert_eq!(h.state.collections[0].requests.len(), 1);
    h.click("+ New Request");
    assert!(h.state.tab_manager.has_tabs());
    for (label, kind) in [
        ("Tests", RequestTab::Tests),
        ("Scripts", RequestTab::Scripts),
        ("Settings", RequestTab::Settings),
    ] {
        h.click(label);
        assert_eq!(h.state.request_tab, kind);
    }
    h.click("Environments");
    assert!(h.state.show_environments);
    h.click("Save all and close");
    h.click("View ⏷");
    h.click("History");
    h.click("Close");
    assert!(!h.state.show_history);
    h.click("< >");
    assert!(h.state.show_code);
    h.click("Python");
    h.click("Copy");
    assert!(!h.copied_text().is_empty());
    h.click("Close");
    h.click("+");
    h.state.new_name = "Created".into();
    h.refresh();
    h.click("Create");
    assert!(h.state.collections.iter().any(|c| c.name == "Created"));
    h.state.tab_manager.active_tab_mut().unwrap().is_modified = true;
    h.click_n("×", 1);
    assert!(h.state.close_pending.is_some());
    h.click("Cancel");
    assert!(h.state.close_pending.is_none());
    let mut history = RequestHistory::new(10);
    history.add(
        ApiRequest {
            url: "http://test/history".into(),
            ..Default::default()
        },
        None,
    );
    storage::save_history(&history).unwrap();
    h.click("View ⏷");
    h.click("History");
    h.click("http://test/history");
    assert_eq!(
        h.state.tab_manager.active_tab().unwrap().request.url,
        "http://test/history"
    );
    h.click("🗑 Clear All");
    assert!(storage::load_history().entries.is_empty());
}
#[test]
fn application_receives_network_results_and_saves_history() {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    app.tab_manager.open_tab(
        ApiRequest {
            url: "://invalid".into(),
            ..Default::default()
        },
        None,
    );
    app.send_request();
    assert!(app.tab_manager.active_tab().unwrap().pending.is_some());
    let message = app.receiver.recv_timeout(Duration::from_secs(10)).unwrap();
    app.sender.send(message).unwrap();
    let h = Harness::new(app, |ui: &mut egui::Ui, app: &mut RustApiApp| {
        app.render(ui)
    });
    assert!(h.state.tab_manager.active_tab().unwrap().pending.is_none());
    assert!(h
        .state
        .tab_manager
        .active_tab()
        .unwrap()
        .response
        .as_ref()
        .unwrap()
        .error
        .is_some());
    assert_eq!(storage::load_history().entries.len(), 1);
}
#[test]
fn imported_collections_survive_restart_without_modifying_the_source_file() {
    let profile = Profile::new();
    let source = profile.directory.path().join("external.json");
    let original = serde_json::to_vec(&Collection::new("Imported API")).unwrap();
    std::fs::write(&source, &original).unwrap();
    let mut app = RustApiApp {
        dialogs: Box::new(ChosenFile(Some(source.clone()))),
        ..Default::default()
    };
    app.choose_import();
    assert_eq!(std::fs::read(&source).unwrap(), original);
    assert!(app.collections[0]
        .file_path
        .as_ref()
        .unwrap()
        .contains("collections"));
    assert_eq!(RustApiApp::default().collections[0].name, "Imported API");
    std::fs::write(&source, "corrupt").unwrap();
    app.choose_import();
    assert!(app.error.is_some());
    assert_eq!(app.collections.len(), 1);
    std::fs::write(&source, &original).unwrap();
    std::fs::remove_dir_all(storage::get_collections_dir()).unwrap();
    std::fs::write(storage::get_collections_dir(), "blocked storage").unwrap();
    app.choose_import();
    assert_eq!(app.collections.len(), 1);
}
#[test]
fn sidebar_commands_reject_stale_ids_and_keep_background_rename_target() {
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
#[test]
fn desktop_windows_persist_environment_and_collection_edits() {
    let _profile = Profile::new();
    let mut h = Harness::new(
        app_with_collection(),
        |ui: &mut egui::Ui, app: &mut RustApiApp| app.render(ui),
    );
    let cid = h.state.collections[0].id.clone();
    h.state.action(Action::Edit(cid.clone(), None));
    h.refresh();
    h.state.edit_draft.as_mut().unwrap().name = "Renamed".into();
    h.refresh();
    h.click("Save");
    assert_eq!(storage::load_all_collections()[0].name, "Renamed");
    h.click("Environments");
    h.click("New environment");
    let id = h.state.environments[0].id.clone();
    h.state.environments[0].name = "Development".into();
    h.click("Save all and close");
    assert_eq!(storage::load_all_environments()[0].id, id);
    h.click("Runner");
    assert!(h.state.show_runner);
    h.click("Close");
    h.click("Tools ⏷");
    h.click("Vault");
    assert!(h.state.show_vault);
    h.click("Close");
    h.click("Tools ⏷");
    h.click("Cookies");
    h.click("Clear all cookies");
    h.click("Close");
}

#[test]
fn saved_example_ui_capture_try_and_restart() {
    let _profile = Profile::new();
    let mut app = app_with_collection();
    let cid = app.collections[0].id.clone();
    app.action(Action::Add(cid.clone(), None));
    let rid = app.tab_manager.active_tab().unwrap().request.id.clone();
    app.tab_manager.active_tab_mut().unwrap().response = Some(ApiResponse {
        status: 201,
        body: "{\"id\":9}".into(),
        ..Default::default()
    });
    let mut h = Harness::new(app, |ui: &mut egui::Ui, app: &mut RustApiApp| {
        app.render(ui)
    });
    h.click("Saved examples (0)");
    h.click("Save response as example");
    assert_eq!(
        h.state
            .tab_manager
            .active_tab()
            .unwrap()
            .request
            .examples
            .len(),
        1
    );
    let tab = h.state.tab_manager.active_tab().unwrap().id.clone();
    assert!(h.state.save_tab(&tab, None));
    let saved = storage::load_all_collections();
    let example = saved[0].request(&rid).unwrap().examples[0].clone();
    h.state.action(Action::TryExample(
        Box::new(example),
        Some((cid, rid.clone())),
    ));
    let tried = h.state.tab_manager.active_tab().unwrap();
    assert_ne!(tried.request.id, rid);
    assert_eq!(tried.response.as_ref().unwrap().status, 201);
    assert!(tried.collection_id.is_none());
    assert_eq!(saved[0].request(&rid).unwrap().examples.len(), 1);
}

#[test]
fn workspace_document_ui_saves_and_reopens_offline() {
    let profile = Profile::new();
    let mut app = RustApiApp::default();
    app.documents.open = true;
    app.documents.name = "WORKSPACE-README.md".into();
    app.documents.text = "# API guide\nLocal text".into();
    let mut h = Harness::new(app, |ui: &mut egui::Ui, app: &mut RustApiApp| {
        app.render(ui)
    });
    h.click("Save document");
    assert!(h.state.documents.error.is_empty());
    assert_eq!(
        storage::read_document(profile.directory.path(), "WORKSPACE-README.md").unwrap(),
        "# API guide\nLocal text"
    );
    h.click("Close documents");
    h.click("Tools ⏷");
    h.click("Documents");
    h.click("WORKSPACE-README.md");
    assert_eq!(h.state.documents.text, "# API guide\nLocal text");
}

#[test]
fn unsaved_document_draft_recovers_in_its_workspace() {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    app.documents.open = true;
    app.documents.name = "Draft.md".into();
    app.documents.text = "Unsaved local text".into();
    let _h = Harness::new(app, |ui: &mut egui::Ui, app: &mut RustApiApp| {
        app.render(ui)
    });
    let recovered = DocumentEditor::recover();
    assert_eq!(recovered.name, "Draft.md");
    assert_eq!(recovered.text, "Unsaved local text");
}

#[test]
fn desktop_portable_export_uses_shared_adapter_and_redacts() {
    let profile = Profile::new();
    let output = profile.directory.path().join("portable.json");
    let mut app = app_with_collection();
    app.dialogs = Box::new(ChosenFile(Some(output.clone())));
    let mut request = ApiRequest {
        url: "https://example.test".into(),
        ..Default::default()
    };
    request
        .headers
        .push(KeyValue::new("Authorization", "private-token"));
    app.collections[0].requests.push(request);
    let id = app.collections[0].id.clone();
    app.action(Action::ExportPortable(id));
    assert!(app.error.is_none());
    let bytes = std::fs::read(output).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("private-token"));
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["info"]["schema"], "urn:collection:v2.1.0");
    assert!(document["item"].is_array());
}

#[test]
fn desktop_v3_import_uses_directory_adapter_and_preserves_source() {
    let profile = Profile::new();
    let source = profile.directory.path().join("source-v3");
    std::fs::create_dir_all(&source).unwrap();
    let yaml = "$kind: http-request\nname: Local\nurl: https://example.test\nmethod: GET\n";
    std::fs::write(source.join("Local.request.yaml"), yaml).unwrap();
    let mut app = RustApiApp {
        dialogs: Box::new(ChosenFile(Some(source.clone()))),
        ..Default::default()
    };
    app.choose_import();
    assert!(app.error.is_none());
    assert!(app.pending_import.is_none());
    assert_eq!(app.collections.len(), 1);
    assert_eq!(app.collections[0].requests[0].name, "Local");
    assert_eq!(
        std::fs::read_to_string(source.join("Local.request.yaml")).unwrap(),
        yaml
    );
}

#[test]
fn desktop_debug_console_copies_redacted_events_and_clears_session() {
    let _profile = Profile::new();
    let app = RustApiApp::default();
    app.service
        .debug
        .push("network", "info", serde_json::json!({"status":200}));
    let mut h = Harness::new(app, |ui: &mut egui::Ui, app: &mut RustApiApp| {
        app.render(ui)
    });
    h.click("View ⏷");
    h.click("Debug console");
    h.click("Copy redacted events");
    assert!(h.copied_text().contains("200"));
    h.click("Clear console");
    assert!(h.state.service.debug.snapshot().is_empty());
    h.click("Close console");
    assert!(!h.state.show_debug);
}

#[test]
fn stale_oauth_authorization_result_does_not_apply_to_changed_configuration() {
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
    let binding = rustapi::http::oauth::authorization_binding(&request.auth.oauth).unwrap();
    app.tab_manager.open_tab(request, None);
    let id = app.tab_manager.active_tab().unwrap().id.clone();
    app.tab_manager
        .active_tab_mut()
        .unwrap()
        .request
        .auth
        .oauth
        .client_id = "changed".into();
    app.sender
        .send(AsyncMessage::Authorized {
            epoch: app.epoch,
            tab_id: id,
            binding,
            result: Ok("private-code".into()),
        })
        .unwrap();
    app.process_messages();
    assert!(app
        .tab_manager
        .active_tab()
        .unwrap()
        .request
        .auth
        .oauth
        .code
        .is_empty());
    assert!(app.error.unwrap().contains("changed"));
}

#[test]
fn curl_import_into_open_collection_opens_first_request() {
    let _profile = Profile::new();
    let mut app = app_with_collection();
    let cid = app.collections[0].id.clone();
    let mut req = ApiRequest::new("Existing Request");
    req.url = "https://existing.test".into();
    app.tab_manager.open_tab(req, Some(cid.clone()));

    let mut h = Harness::new(app, |ui, app| app.render(ui));
    h.click("Import");
    assert!(h.state.show_import);
    assert_eq!(h.state.import_collection.as_deref(), Some(cid.as_str()));

    h.state.import_text = "curl -X POST https://httpbin.test/post -d hello".into();
    h.refresh();
    h.click("Import cURL");

    assert!(!h.state.show_import);
    assert!(h.state.import_text.is_empty());
    assert_eq!(h.state.collections[0].requests.len(), 1);
    assert_eq!(
        h.state.collections[0].requests[0].url,
        "https://httpbin.test/post"
    );
    assert_eq!(h.state.tab_manager.tabs.len(), 2);
    assert_eq!(
        h.state.tab_manager.active_tab().unwrap().request.url,
        "https://httpbin.test/post"
    );
    assert_eq!(
        h.state
            .tab_manager
            .active_tab()
            .unwrap()
            .collection_id
            .as_deref(),
        Some(cid.as_str())
    );
}

#[test]
fn curl_import_targeting_new_collection_creates_and_opens_request() {
    let _profile = Profile::new();
    let app = RustApiApp {
        show_import: true,
        import_text: "curl https://httpbin.test/get".into(),
        ..Default::default()
    };

    let mut h = Harness::new(app, |ui, app| app.render(ui));
    h.click("Import cURL");

    assert!(!h.state.show_import);
    assert_eq!(h.state.collections.len(), 1);
    assert_eq!(h.state.collections[0].name, "cURL import");
    assert_eq!(
        h.state.tab_manager.active_tab().unwrap().request.url,
        "https://httpbin.test/get"
    );
    assert_eq!(
        h.state
            .tab_manager
            .active_tab()
            .unwrap()
            .collection_id
            .as_deref(),
        Some(h.state.collections[0].id.as_str())
    );
}

#[test]
fn curl_import_targeting_folder_places_and_opens_request() {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    let mut col = Collection::new("Target Collection");
    let folder = rustapi::models::Folder::new("Subfolder");
    let fid = folder.id.clone();
    col.folders.push(folder);
    assert!(app.commit_collection(col));
    let cid = app.collections[0].id.clone();

    app.show_import = true;
    app.import_collection = Some(cid.clone());
    app.import_folder = Some(fid.clone());
    app.import_text = "curl https://httpbin.test/folder-target".into();

    let mut h = Harness::new(app, |ui, app| app.render(ui));
    h.click("Import cURL");

    assert!(!h.state.show_import);
    let col = &h.state.collections[0];
    assert!(col.requests.is_empty());
    assert_eq!(col.folders[0].requests.len(), 1);
    assert_eq!(
        col.folders[0].requests[0].url,
        "https://httpbin.test/folder-target"
    );
    assert_eq!(
        h.state.tab_manager.active_tab().unwrap().request.url,
        "https://httpbin.test/folder-target"
    );
}

#[test]
fn drag_and_drop_move_request_between_collections() {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    let mut col1 = Collection::new("Source Collection");
    let mut req = ApiRequest::new("Move Me");
    req.url = "https://example.com/test".into();
    let rid = req.id.clone();
    col1.requests.push(req);
    assert!(app.commit_collection(col1));
    let cid1 = app.collections[0].id.clone();

    let col2 = Collection::new("Target Collection");
    assert!(app.commit_collection(col2));
    let cid2 = app.collections[1].id.clone();

    let tab_req = app.collections[0].requests[0].clone();
    app.tab_manager.open_tab(tab_req, Some(cid1.clone()));
    assert_eq!(
        app.tab_manager.tabs[0].collection_id.as_deref(),
        Some(cid1.as_str())
    );

    app.action(Action::MoveTo(
        cid1.clone(),
        rid.clone(),
        cid2.clone(),
        None,
        None,
    ));

    assert_eq!(app.collections[0].requests.len(), 0);
    assert_eq!(app.collections[1].requests.len(), 1);
    assert_eq!(app.collections[1].requests[0].id, rid);
    assert_eq!(app.collections[1].requests[0].name, "Move Me");
    assert_eq!(
        app.tab_manager.tabs[0].collection_id.as_deref(),
        Some(cid2.as_str())
    );
}

#[test]
fn drag_and_drop_move_request_into_target_collection_folder() {
    let _profile = Profile::new();
    let mut app = RustApiApp::default();
    let mut col1 = Collection::new("Col A");
    let req = ApiRequest::new("Item");
    let rid = req.id.clone();
    col1.requests.push(req);
    assert!(app.commit_collection(col1));
    let cid1 = app.collections[0].id.clone();

    let mut col2 = Collection::new("Col B");
    let folder = rustapi::models::Folder::new("Subfolder");
    let fid = folder.id.clone();
    col2.folders.push(folder);
    assert!(app.commit_collection(col2));
    let cid2 = app.collections[1].id.clone();

    app.action(Action::MoveTo(
        cid1.clone(),
        rid.clone(),
        cid2.clone(),
        Some(fid.clone()),
        None,
    ));

    assert_eq!(app.collections[0].requests.len(), 0);
    assert_eq!(app.collections[1].requests.len(), 0);
    assert_eq!(app.collections[1].folders[0].requests.len(), 1);
    assert_eq!(app.collections[1].folders[0].requests[0].id, rid);
}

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

fn above(rect: egui::Rect) -> egui::Pos2 {
    egui::pos2(rect.center().x, rect.top() + 3.0)
}

fn below(rect: egui::Rect) -> egui::Pos2 {
    egui::pos2(rect.center().x, rect.bottom() - 3.0)
}

#[test]
fn mouse_drag_reorders_requests_above_and_below_a_row() {
    let _profile = Profile::new();
    let mut h = Harness::new(app_for_dragging(), |ui, app| app.render(ui));
    h.drag(
        h.rect_n("GET  Charlie", 0),
        above(h.rect_n("GET  Alpha", 0)),
    );
    assert_eq!(
        names(&h.state.collections[0]),
        ["Charlie", "Alpha", "Bravo"]
    );
    h.drag(
        h.rect_n("GET  Charlie", 0),
        below(h.rect_n("GET  Bravo", 0)),
    );
    assert_eq!(
        names(&h.state.collections[0]),
        ["Alpha", "Bravo", "Charlie"]
    );
    // Onto the lower half of the row just above: it is already there.
    h.drag(h.rect_n("GET  Bravo", 0), below(h.rect_n("GET  Alpha", 0)));
    assert_eq!(
        names(&h.state.collections[0]),
        ["Alpha", "Bravo", "Charlie"]
    );
    assert!(h.state.error.is_none());
    // The order is saved, not only shown.
    let saved = storage::load_all_collections();
    let source = saved.iter().find(|c| c.name == "Source").unwrap();
    assert_eq!(names(source), ["Alpha", "Bravo", "Charlie"]);
}

#[test]
fn mouse_drag_moves_requests_to_the_shown_place_in_another_collection() {
    let _profile = Profile::new();
    let mut app = app_for_dragging();
    let alpha = app.collections[0].requests[0].clone();
    let source = app.collections[0].id.clone();
    let target = app.collections[1].id.clone();
    app.tab_manager.open_tab(alpha, Some(source));
    let mut h = Harness::new(app, |ui, app| app.render(ui));

    h.drag(h.rect_n("GET  Alpha", 0), above(h.rect_n("GET  Xray", 0)));
    assert_eq!(names(&h.state.collections[0]), ["Bravo", "Charlie"]);
    assert_eq!(
        names(&h.state.collections[1]),
        ["Alpha", "Xray", "[folder]"]
    );
    assert_eq!(
        h.state.tab_manager.tabs[0].collection_id.as_deref(),
        Some(target.as_str())
    );

    // Last request row before a folder: below it means before the folder.
    h.drag(h.rect_n("GET  Bravo", 0), below(h.rect_n("GET  Xray", 0)));
    assert_eq!(
        names(&h.state.collections[1]),
        ["Alpha", "Xray", "Bravo", "[folder]"]
    );
}

#[test]
fn mouse_drag_onto_folder_and_collection_headers_and_empty_areas() {
    let _profile = Profile::new();
    let mut h = Harness::new(app_for_dragging(), |ui, app| app.render(ui));
    h.drag(h.rect_n("GET  Alpha", 0), h.rect_n("Box", 0).center());
    assert_eq!(h.state.collections[1].folders[0].requests[0].name, "Alpha");
    h.drag(h.rect_n("GET  Alpha", 0), h.rect_n("Source", 0).center());
    assert!(h.state.collections[1].folders[0].requests.is_empty());
    assert_eq!(
        names(&h.state.collections[0]),
        ["Bravo", "Charlie", "Alpha"]
    );

    // The "Empty folder" area is the line under the folder's header.
    let header = h.rect_n("Box", 0);
    h.drag(
        h.rect_n("GET  Bravo", 0),
        egui::pos2(header.center().x, header.bottom() + 12.0),
    );
    assert_eq!(h.state.collections[1].folders[0].requests[0].name, "Bravo");

    let empty = Collection::new("Vacant");
    assert!(h.state.commit_collection(empty));
    h.refresh();
    let header = h.rect_n("Vacant", 0);
    h.drag(
        h.rect_n("GET  Charlie", 0),
        egui::pos2(header.center().x, header.bottom() + 14.0),
    );
    assert_eq!(names(&h.state.collections[2]), ["Charlie"]);
    assert!(h.state.error.is_none());
}

#[test]
fn drag_shows_the_request_at_the_pointer_and_escape_or_outside_drop_cancels() {
    let _profile = Profile::new();
    let mut h = Harness::new(app_for_dragging(), |ui, app| app.render(ui));
    let over = above(h.rect_n("GET  Xray", 0));
    assert!(!h.has("Alpha"));
    h.drag_hold(h.rect_n("GET  Alpha", 0), over);
    assert!(
        h.has("Alpha"),
        "The dragged request is named at the pointer"
    );
    h.key(egui::Key::Escape);
    h.drop_at(over);
    assert!(!h.has("Alpha"));
    h.drag(h.rect_n("GET  Alpha", 0), egui::pos2(1200.0, 1200.0));
    assert_eq!(
        names(&h.state.collections[0]),
        ["Alpha", "Bravo", "Charlie"]
    );
    assert_eq!(names(&h.state.collections[1]), ["Xray", "[folder]"]);
    // A plain click still opens the request.
    h.click("GET  Alpha");
    assert_eq!(
        h.state.tab_manager.active_tab().unwrap().request.name,
        "Alpha"
    );
}

#[test]
fn failed_moves_keep_the_request_and_drops_leave_an_open_move_dialog_alone() {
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

#[test]
fn invalid_curl_import_keeps_the_text_and_creates_nothing() {
    let _profile = Profile::new();
    let mut h = Harness::new(
        RustApiApp {
            show_import: true,
            ..Default::default()
        },
        |ui, app| app.render(ui),
    );
    for text in ["wget https://a.test", "curl --unknown https://a.test"] {
        h.state.error = None;
        h.state.import_text = text.into();
        h.state.import_curl_command();
        assert!(h.state.error.is_some());
        assert!(h.state.show_import);
        assert_eq!(h.state.import_text, text);
        assert!(h.state.collections.is_empty());
        assert!(h.state.tab_manager.tabs.is_empty());
    }
}

#[test]
fn every_tool_window_closes_from_its_title_bar() {
    let _profile = Profile::new();
    type Flag = fn(&mut RustApiApp) -> &mut bool;
    let windows: [(&str, Flag); 17] = [
        ("history", |a| &mut a.show_history),
        ("environments", |a| &mut a.show_environments),
        ("import", |a| &mut a.show_import),
        ("new collection", |a| &mut a.show_new_collection),
        ("runner", |a| &mut a.show_runner),
        ("vault", |a| &mut a.show_vault),
        ("debug", |a| &mut a.show_debug),
        ("inspector", |a| &mut a.show_inspector),
        ("cookies", |a| &mut a.show_cookies),
        ("code", |a| &mut a.show_code),
        ("globals", |a| &mut a.show_globals),
        ("overrides", |a| &mut a.show_overrides),
        ("documents", |a| &mut a.documents.open),
        ("api tools", |a| &mut a.api_tools.open),
        ("protocols", |a| &mut a.protocol_console.open),
        ("flows", |a| &mut a.flow_editor.open),
        ("platform", |a| &mut a.platform_tools.open),
    ];
    let mut app = app_with_collection();
    app.tab_manager.open_tab(ApiRequest::new("Open"), None);
    let mut h = Harness::new(app, |ui, app| app.render(ui));
    for (name, flag) in windows {
        *flag(&mut h.state) = true;
        h.refresh();
        assert!(h.has("Close window"), "{name} has no close button");
        h.click("Close window");
        h.refresh();
        assert!(!*flag(&mut h.state), "{name} stayed open");
        assert!(!h.has("Close window"), "{name} is still drawn");
    }
}
