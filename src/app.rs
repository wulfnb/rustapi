//! Desktop state over the shared workspace and execution services.
//!
//! `RustApiApp` is the one GPUI entity behind the window. This file holds its state and
//! the commands that change it; the views in `ui` only read it and call those commands.
use crate::{
    http::CodeGenLanguage,
    models::*,
    storage::{self, AppState},
    ui::*,
};
use gpui_kit::{Context, Window};
use rustapi::{
    http::{Cancellation, HttpService},
    runner::{RunOptions, RunReport},
    variables::Variables,
};
use std::{
    collections::BTreeMap,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

pub enum AsyncMessage {
    Response {
        epoch: u64,
        tab_id: String,
        execution: String,
        request: Box<ApiRequest>,
        response: Box<ApiResponse>,
        variables: Variables,
        before: Box<Variables>,
        environment_id: Option<String>,
        collection_id: Option<String>,
    },
    RunProgress {
        epoch: u64,
        entry: rustapi::runner::RunEntry,
    },
    Run {
        epoch: u64,
        result: Result<RunReport, String>,
    },
    Authorized {
        epoch: u64,
        tab_id: String,
        binding: String,
        result: Result<String, String>,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct DragRequestPayload {
    pub source_collection_id: String,
    pub request_id: String,
    pub request_name: String,
    pub method: HttpMethod,
}

#[derive(Clone, Debug)]
pub enum Action {
    Open(String, Box<ApiRequest>),
    TryExample(Box<RequestExample>, Option<(String, String)>),
    Add(String, Option<String>),
    Delete(String, String),
    Duplicate(String, String),
    NewFolder(String, Option<String>),
    Edit(String, Option<String>),
    Rename(String, String, bool),
    DeleteFolder(String, String),
    DeleteCollection(String),
    Export(String),
    ExportCredentials(String),
    ExportPortable(String),
    ExportV3(String),
    Move(String, String),
    MoveFolder(String, String),
    Reorder(String, Option<String>, String, bool),
    /// Source collection, request, target collection, target folder, and the sibling to insert before.
    MoveTo(String, String, String, Option<String>, Option<String>),
}
/// A step that removes something for good, held back until the person agrees.
#[derive(Clone, Debug)]
pub enum Removal {
    Action(Action),
    Environment(String),
    History,
    Cookies,
}
/// The question shown for a [`Removal`].
#[derive(Clone, Debug)]
pub struct Confirm {
    pub title: String,
    pub message: String,
    pub button: &'static str,
    pub removal: Removal,
}
pub struct RustApiApp {
    pub collections: Vec<Collection>,
    pub environments: Vec<Environment>,
    pub active_environment_id: Option<String>,
    pub tab_manager: TabManager,
    pub(crate) service: Arc<HttpService>,
    pub(crate) sender: Sender<AsyncMessage>,
    pub(crate) receiver: Receiver<AsyncMessage>,
    pub(crate) epoch: u64,
    pub(crate) variables: BTreeMap<String, String>,
    pub(crate) error: Option<String>,
    pub(crate) notice: String,
    pub(crate) request_tab: RequestTab,
    pub(crate) response_tab: ResponseTab,
    pub(crate) format_json: bool,
    pub(crate) search: String,
    pub(crate) response_search: String,
    pub(crate) documents: DocumentEditor,
    /// The workspace this was loaded from.
    pub(crate) root: std::path::PathBuf,
    pub(crate) api_tools: ApiTools,
    pub(crate) protocol_console: ProtocolConsole,
    pub(crate) flow_editor: FlowEditor,
    pub(crate) platform_tools: PlatformTools,
    pub(crate) show_import: bool,
    pub(crate) import_text: String,
    pub(crate) import_collection: Option<String>,
    pub(crate) import_folder: Option<String>,
    pub(crate) pending_import: Option<rustapi::import::ImportResult>,
    pub(crate) show_new_collection: bool,
    pub(crate) new_name: String,
    pub(crate) save_as: Option<String>,
    pub(crate) save_collection: Option<String>,
    pub(crate) save_folder: Option<String>,
    pub(crate) close_pending: Option<String>,
    pub(crate) exit_pending: bool,
    pub(crate) allow_exit: bool,
    pub(crate) edit: Option<(String, Option<String>)>,
    pub(crate) edit_draft: Option<Collection>,
    pub(crate) rename: Option<(String, String, bool, String)>,
    pub(crate) move_request: Option<(String, String)>,
    pub(crate) moving_folder: bool,
    pub(crate) move_collection: Option<String>,
    pub(crate) move_folder: Option<String>,
    pub(crate) run_collection: Option<String>,
    pub(crate) run_folder: Option<String>,
    pub(crate) run_options: RunOptions,
    pub(crate) data_path: String,
    pub(crate) run_cancel: Option<Cancellation>,
    pub(crate) report: Option<RunReport>,
    pub(crate) vault_password: String,
    pub(crate) secrets: BTreeMap<String, String>,
    pub(crate) session_secrets: BTreeMap<String, String>,
    pub(crate) vault_unlocked: bool,
    pub(crate) secret_name: String,
    pub(crate) secret_value: String,
    pub(crate) debug_filter: String,
    pub(crate) reveal_inspector: bool,
    pub(crate) cookie_bridge: Option<rustapi::http::CookieBridge>,
    pub(crate) cookie_url: String,
    pub(crate) cookie_value: String,
    pub(crate) show_code: bool,
    pub(crate) code_language: CodeGenLanguage,
    pub(crate) include_secrets: bool,
    pub(crate) last_draft: Instant,
    pub global_variables: storage::GlobalVariables,
    pub environment_overrides: storage::LocalEnvironmentOverrides,
    pub(crate) global_key: String,
    pub(crate) global_value: String,
    pub(crate) override_key: String,
    pub(crate) override_value: String,
    pub theme: storage::ThemeChoice,
    pub(crate) page: Page,
    pub(crate) dock: Option<Dock>,
    pub(crate) variables_tab: VariablesTab,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) view: ViewState,
}
impl Default for RustApiApp {
    fn default() -> Self {
        let (sender, receiver) = channel();
        let mut errors = vec![];
        if let Err(e) = storage::init_storage() {
            errors.push(e.to_string());
        }
        let collections = storage::load_all_collections();
        let environments = storage::load_all_environments();
        for directory in [
            storage::get_collections_dir(),
            storage::get_environments_dir(),
        ] {
            if let Ok(entries) = std::fs::read_dir(&directory) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().is_some_and(|e| e == "json") {
                        let result = if directory == storage::get_collections_dir() {
                            storage::load_collection(&p).map(|_| ())
                        } else {
                            storage::load_environment(&p).map(|_| ())
                        };
                        if let Err(e) = result {
                            errors.push(format!("{e:#}"));
                        }
                    }
                }
            }
        }
        let state = storage::load_app_state().unwrap_or_else(|e| {
            errors.push(e.to_string());
            AppState::default()
        });
        let tab_manager = storage::load_drafts::<TabManager>().unwrap_or_else(|e| {
            errors.push(format!("Draft recovery failed: {e}"));
            TabManager::new()
        });
        Self {
            collections,
            environments,
            active_environment_id: state.active_environment_id,
            theme: state.theme,
            tab_manager,
            service: Arc::new(HttpService::default()),
            sender,
            receiver,
            epoch: 0,
            variables: BTreeMap::new(),
            error: (!errors.is_empty()).then(|| errors.join("\n")),
            notice: String::new(),
            request_tab: Default::default(),
            response_tab: Default::default(),
            format_json: true,
            search: String::new(),
            response_search: String::new(),
            documents: DocumentEditor::recover(),
            root: storage::get_app_data_dir(),
            api_tools: ApiTools::recover(),
            protocol_console: ProtocolConsole::default(),
            flow_editor: FlowEditor::default(),
            platform_tools: PlatformTools::default(),
            show_import: false,
            import_text: String::new(),
            import_collection: None,
            import_folder: None,
            pending_import: None,
            show_new_collection: false,
            new_name: String::new(),
            save_as: None,
            save_collection: None,
            save_folder: None,
            close_pending: None,
            exit_pending: false,
            allow_exit: false,
            edit: None,
            edit_draft: None,
            rename: None,
            move_request: None,
            moving_folder: false,
            move_collection: None,
            move_folder: None,
            run_collection: None,
            run_folder: None,
            run_options: Default::default(),
            data_path: String::new(),
            run_cancel: None,
            report: None,
            vault_password: String::new(),
            secrets: BTreeMap::new(),
            session_secrets: BTreeMap::new(),
            vault_unlocked: false,
            secret_name: String::new(),
            secret_value: String::new(),
            debug_filter: String::new(),
            reveal_inspector: false,
            cookie_bridge: None,
            cookie_url: String::new(),
            cookie_value: String::new(),
            show_code: false,
            code_language: Default::default(),
            include_secrets: false,
            last_draft: Instant::now(),
            global_variables: storage::GlobalVariables::load(&storage::get_app_data_dir())
                .unwrap_or_default(),
            environment_overrides: storage::LocalEnvironmentOverrides::load(
                &storage::get_app_data_dir(),
            )
            .unwrap_or_default(),
            global_key: String::new(),
            global_value: String::new(),
            override_key: String::new(),
            override_value: String::new(),
            page: Page::default(),
            dock: None,
            variables_tab: VariablesTab::default(),
            confirm: None,
            view: ViewState::default(),
        }
    }
}
impl RustApiApp {
    pub(crate) fn execution_secrets(&self) -> BTreeMap<String, String> {
        let mut values = self.secrets.clone();
        values.extend(self.session_secrets.clone());
        values
    }
    pub fn variables_for_request(&self, request: &ApiRequest) -> Variables {
        let mut vars = Variables::for_request(request, self.environment());
        vars.global = self.global_variables.variables.clone();
        if let Some(env) = self.environment() {
            vars.local_overrides = self.environment_overrides.get_overrides(&env.id, &env.name);
        }
        vars.local = self.variables.clone();
        vars.secrets = self.execution_secrets();
        vars
    }
    pub(crate) fn result<T>(&mut self, result: anyhow::Result<T>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                None
            }
        }
    }
    fn persist_collection(c: &mut Collection) -> anyhow::Result<()> {
        c.updated_at = chrono::Utc::now();
        let path = storage::save_collection(c, None)?;
        c.file_path = Some(path.to_string_lossy().into());
        Ok(())
    }
    pub(crate) fn commit_collection(&mut self, mut c: Collection) -> bool {
        if self.result(Self::persist_collection(&mut c)).is_some() {
            if let Some(current) = self.collections.iter_mut().find(|v| v.id == c.id) {
                *current = c;
            } else {
                self.collections.push(c);
            }
            true
        } else {
            false
        }
    }
    pub(crate) fn app_state(&self) -> AppState {
        AppState {
            active_environment_id: self.active_environment_id.clone(),
            recent_files: vec![],
            window_size: None,
            theme: self.theme,
        }
    }
    pub(crate) fn environment(&self) -> Option<&Environment> {
        self.active_environment_id
            .as_ref()
            .and_then(|id| self.environments.iter().find(|e| &e.id == id))
    }
    pub(crate) fn contextual_request(&self, tab: &OpenRequestTab) -> ApiRequest {
        if let Some(mut c) = tab
            .collection_id
            .as_ref()
            .and_then(|id| self.collections.iter().find(|c| &c.id == id))
            .cloned()
        {
            if let Some(r) = c.request_mut(&tab.request.id) {
                *r = tab.request.clone();
                if let Some(r) = c
                    .ordered_requests(None)
                    .into_iter()
                    .find(|r| r.id == tab.request.id)
                {
                    return r;
                }
            }
        }
        tab.request.clone()
    }
    pub(crate) fn send_request(&mut self) {
        let Some(tab) = self.tab_manager.active_tab() else {
            return;
        };
        if tab.pending.is_some() || tab.request.url.trim().is_empty() {
            return;
        }
        let tab_id = tab.id.clone();
        let collection_id = tab.collection_id.clone();
        let environment_id = self.active_environment_id.clone();
        let request = self.contextual_request(tab);
        let mut variables = self.variables_for_request(&request);
        let before = Box::new(Variables {
            global: variables.global.clone(),
            collection: variables.collection.clone(),
            environment: variables.environment.clone(),
            local_overrides: variables.local_overrides.clone(),
            local: variables.local.clone(),
            ..Default::default()
        });
        let execution = uuid::Uuid::new_v4().to_string();
        let cancel = Cancellation::default();
        self.tab_manager.active_tab_mut().unwrap().pending =
            Some((execution.clone(), cancel.clone()));
        let service = self.service.clone();
        let sender = self.sender.clone();
        let epoch = self.epoch;
        std::thread::spawn(move || {
            let response = rustapi::runner::execute(&service, &request, &mut variables, &cancel);
            let _ = sender.send(AsyncMessage::Response {
                epoch,
                tab_id,
                execution,
                request: Box::new(request),
                response: Box::new(response),
                variables,
                before,
                environment_id,
                collection_id,
            });
        });
    }
    pub(crate) fn process_messages(&mut self) -> bool {
        let mut changed = false;
        while let Ok(message) = self.receiver.try_recv() {
            changed = true;
            match message {
                AsyncMessage::Response {
                    epoch,
                    tab_id,
                    execution,
                    request,
                    response,
                    variables,
                    before,
                    environment_id,
                    collection_id,
                } if epoch == self.epoch => {
                    // The immutable sent snapshot is recorded even if its originating tab was closed.
                    let mut history = storage::load_history();
                    history.add(*request, Some((*response).clone()));
                    let result = storage::save_history(&history);
                    self.result(result);
                    if let Some(tab) = self.tab_manager.tabs.iter_mut().find(|t| {
                        t.id == tab_id && t.pending.as_ref().is_some_and(|(id, _)| id == &execution)
                    }) {
                        tab.response = Some(*response);
                        tab.pending = None;
                        merge_changes(&before.local, &variables.local, &mut self.variables);
                        if let Some(env) = environment_id
                            .as_ref()
                            .and_then(|id| self.environments.iter_mut().find(|e| &e.id == id))
                        {
                            env.variables.retain(|v| {
                                !before.environment.contains_key(&v.key)
                                    || variables.environment.contains_key(&v.key)
                            });
                            for (k, v) in &variables.environment {
                                if before.environment.get(k) != Some(v) {
                                    if let Some(field) =
                                        env.variables.iter_mut().find(|f| &f.key == k)
                                    {
                                        field.value = v.clone();
                                        field.enabled = true;
                                    } else {
                                        env.variables.push(KeyValue::new(k, v));
                                    }
                                }
                            }
                        }
                        if let Some(c) = collection_id
                            .as_ref()
                            .and_then(|id| self.collections.iter_mut().find(|c| &c.id == id))
                        {
                            let mut current = c.variables.clone().into_iter().collect();
                            merge_changes(&before.collection, &variables.collection, &mut current);
                            c.variables = current.into_iter().collect();
                        }
                        merge_changes(
                            &before.global,
                            &variables.global,
                            &mut self.global_variables.variables,
                        );
                        let _ = self.global_variables.save(&storage::get_app_data_dir());
                    }
                }
                AsyncMessage::RunProgress { epoch, entry } if epoch == self.epoch => {
                    self.report
                        .get_or_insert_with(Default::default)
                        .entries
                        .push(entry);
                }
                AsyncMessage::Run { epoch, result } if epoch == self.epoch => {
                    self.run_cancel = None;
                    match result {
                        Ok(report) => self.report = Some(report),
                        Err(e) => self.error = Some(e),
                    }
                }
                AsyncMessage::Authorized {
                    epoch,
                    tab_id,
                    binding,
                    result,
                } if epoch == self.epoch => match result {
                    Ok(code) => {
                        if let Some(index) = self
                            .tab_manager
                            .tabs
                            .iter()
                            .position(|tab| tab.id == tab_id)
                        {
                            let request = self.contextual_request(&self.tab_manager.tabs[index]);
                            let vars = self.variables_for_request(&request);
                            let current =
                                vars.resolve_oauth(&request.auth.oauth).and_then(|config| {
                                    rustapi::http::oauth::authorization_binding(&config)
                                });
                            if current.ok().as_deref() != Some(&binding) {
                                self.error =
                                    Some("OAuth configuration changed; authorize again".into());
                                continue;
                            }
                            let tab = &mut self.tab_manager.tabs[index];
                            tab.request.auth.oauth.code = code;
                            tab.is_modified = true;
                            self.notice =
                                "OAuth authorized. Send the request to exchange the code.".into();
                        }
                    }
                    Err(e) => self.error = Some(e),
                },
                _ => {}
            }
        }
        changed
    }
    pub(crate) fn save_tab(&mut self, id: &str, target: Option<(String, Option<String>)>) -> bool {
        let Some(tab) = self.tab_manager.tabs.iter().find(|t| t.id == id).cloned() else {
            return false;
        };
        let Some((collection_id, folder)) =
            target.or_else(|| tab.collection_id.clone().map(|c| (c, None)))
        else {
            self.save_as = Some(id.into());
            self.save_collection = self.collections.first().map(|c| c.id.clone());
            self.save_folder = None;
            return false;
        };
        let Some(mut c) = self
            .collections
            .iter()
            .find(|c| c.id == collection_id)
            .cloned()
        else {
            self.error = Some("Collection no longer exists; use Save As".into());
            return false;
        };
        let mut r = tab.request.clone();
        if tab.collection_id.as_ref() != Some(&collection_id) && c.request(&r.id).is_some() {
            r.id = uuid::Uuid::new_v4().to_string();
        }
        let saved_request_id = r.id.clone();
        r.updated_at = chrono::Utc::now();
        if let Some(existing) = c.request_mut(&r.id) {
            *existing = r;
        } else if let Some(folder) = folder {
            let Some(f) = c.folder_mut(&folder) else {
                self.error = Some("Folder no longer exists".into());
                return false;
            };
            f.requests.push(r);
        } else {
            c.requests.push(r);
        }
        if !self.commit_collection(c) {
            return false;
        }
        if let Some(t) = self.tab_manager.tabs.iter_mut().find(|t| t.id == id) {
            t.collection_id = Some(collection_id);
            t.request.id = saved_request_id;
            t.is_modified = false;
        }
        self.persist_drafts();
        true
    }
    pub(crate) fn export_collection(
        &mut self,
        id: &str,
        include_secrets: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.collections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        files::save("Export collection").json(&c.name).then(
            self,
            window,
            cx,
            move |app, path, _, _| {
                let c = if include_secrets {
                    c
                } else {
                    rustapi::secrets::redact_collection(&c)
                };
                app.result(storage::export_collection(&c, &path));
            },
        );
    }
    /// The collection the export shortcut means: the active tab's, or else the first.
    pub(crate) fn export_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self
            .tab_manager
            .active_tab()
            .and_then(|t| t.collection_id.clone())
            .or_else(|| self.collections.first().map(|c| c.id.clone()))
        {
            self.export_collection(&id, false, window, cx);
        }
    }
    /// Runs a command from the interface: asks for files and confirmation where needed.
    pub(crate) fn run(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let named = |id: &str| self.collections.iter().find(|c| c.id == id).cloned();
        match &action {
            Action::Export(id) => return self.export_collection(id, false, window, cx),
            Action::ExportCredentials(id) => return self.export_collection(id, true, window, cx),
            Action::ExportV3(id) => {
                let Some(c) = named(id) else { return };
                return files::folder("Choose parent folder for new v3 export").then(
                    self,
                    window,
                    cx,
                    move |app, parent, _, _| {
                        let target = parent.join(format!("collection-{}", uuid::Uuid::new_v4()));
                        let result =
                            rustapi::v3::export_directory(&c, &target, false).map(|notes| {
                                format!("Exported {}\n{}", target.display(), notes.join("\n"))
                            });
                        if let Some(notice) = app.result(result) {
                            app.notice = notice;
                        }
                    },
                );
            }
            Action::ExportPortable(id) => {
                let Some(c) = named(id) else { return };
                return files::save("Export collection").json(&c.name).then(
                    self,
                    window,
                    cx,
                    move |app, path, _, _| {
                        let result = rustapi::export::collection(&c, false).and_then(|exported| {
                            rustapi::workspace::atomic_write(
                                &path,
                                &serde_json::to_vec_pretty(&exported.document)?,
                            )?;
                            Ok(exported.warnings.join("\n"))
                        });
                        if let Some(note) = app.result(result) {
                            app.notice = note;
                        }
                    },
                );
            }
            Action::Delete(id, rid) => {
                let name = named(id).and_then(|c| c.request(rid).map(|r| r.name.clone()));
                return self.ask_removal(name, "request", "Delete request", action);
            }
            Action::DeleteFolder(id, fid) => {
                let name =
                    named(id).and_then(|c| find_folder_name(&c.folders, fid).map(Into::into));
                return self.ask_removal(name, "folder and its requests", "Delete folder", action);
            }
            Action::DeleteCollection(id) => {
                let name = named(id).map(|c| c.name);
                return self.ask_removal(
                    name,
                    "collection and its file in this workspace",
                    "Delete collection",
                    action,
                );
            }
            _ => {}
        }
        self.action(action);
    }
    fn ask_removal(
        &mut self,
        name: Option<String>,
        what: &str,
        button: &'static str,
        action: Action,
    ) {
        let Some(name) = name else { return };
        self.confirm = Some(Confirm {
            title: format!("Delete \u{201c}{name}\u{201d}?"),
            message: format!("This removes the {what}. Open tabs stay as unsaved drafts."),
            button,
            removal: Removal::Action(action),
        });
    }
    /// Carries out the confirmed [`Removal`].
    pub(crate) fn confirm_removal(&mut self) {
        match self.confirm.take().map(|c| c.removal) {
            Some(Removal::Action(action)) => self.action(action),
            Some(Removal::Environment(id)) => self.delete_environment(&id),
            Some(Removal::History) => {
                self.result(storage::save_history(&RequestHistory::new(100)));
            }
            Some(Removal::Cookies) => self.service.cookies.clear(),
            None => {}
        }
    }
    fn delete_environment(&mut self, id: &str) {
        if let Some(i) = self.environments.iter().position(|e| e.id == id) {
            let result = storage::delete_environment(&self.environments[i]);
            if self.result(result).is_some() {
                self.environments.remove(i);
                if self.active_environment_id.as_deref() == Some(id) {
                    self.active_environment_id = None;
                }
            }
        }
    }
    pub(crate) fn persist_drafts(&mut self) {
        let result = storage::save_drafts(&self.tab_manager);
        self.result(result);
        self.last_draft = Instant::now();
    }
    pub(crate) fn request_close(&mut self, id: String) {
        if self
            .tab_manager
            .tabs
            .iter()
            .any(|t| t.id == id && t.is_modified)
        {
            self.close_pending = Some(id);
        } else {
            self.close_tab(&id);
        }
    }
    pub(crate) fn close_tab(&mut self, id: &str) {
        if let Some(i) = self.tab_manager.tabs.iter().position(|t| t.id == id) {
            self.tab_manager.close_tab(i);
            self.persist_drafts();
        }
    }
    pub(crate) fn action(&mut self, action: Action) {
        match action {
            Action::Open(c, r) => self.tab_manager.open_tab(*r, Some(c)),
            Action::TryExample(example, source) => {
                let response = example.response();
                let mut request = *example.request;
                if let Some((cid, rid)) = source {
                    if let Some(mut collection) =
                        self.collections.iter().find(|c| c.id == cid).cloned()
                    {
                        request.id = rid.clone();
                        if let Some(parent) = collection.request_mut(&rid) {
                            *parent = request.clone();
                        }
                        if let Some(context) = collection
                            .ordered_requests(None)
                            .into_iter()
                            .find(|r| r.id == rid)
                        {
                            request = context;
                        }
                    }
                }
                request.id = uuid::Uuid::new_v4().to_string();
                request.name = example.name;
                self.tab_manager.open_tab(request, None);
                if let Some(tab) = self.tab_manager.active_tab_mut() {
                    tab.is_modified = true;
                    tab.response = response.ok();
                }
            }
            Action::Add(id, folder) => {
                if let Some(mut c) = self.collections.iter().find(|c| c.id == id).cloned() {
                    let mut r = ApiRequest::new("New Request");
                    r.auth.auth_type = AuthType::Inherit;
                    if let Some(f) = folder {
                        if let Some(f) = c.folder_mut(&f) {
                            f.requests.push(r.clone());
                        }
                    } else {
                        c.requests.push(r.clone());
                    }
                    if self.commit_collection(c) {
                        self.tab_manager.open_tab(r, Some(id));
                    }
                }
            }
            Action::Duplicate(id, rid) => {
                if let Some(mut c) = self.collections.iter().find(|c| c.id == id).cloned() {
                    if c.duplicate_request(&rid).is_some() {
                        self.commit_collection(c);
                    }
                }
            }
            Action::Delete(id, rid) => {
                if let Some(mut c) = self.collections.iter().find(|c| c.id == id).cloned() {
                    c.remove_request(&rid);
                    if self.commit_collection(c) {
                        for t in &mut self.tab_manager.tabs {
                            if t.collection_id.as_ref() == Some(&id) && t.request.id == rid {
                                t.collection_id = None;
                                t.is_modified = true;
                            }
                        }
                        self.persist_drafts();
                    }
                }
            }
            Action::NewFolder(id, parent) => {
                if let Some(mut c) = self.collections.iter().find(|c| c.id == id).cloned() {
                    let f = Folder::new("New Folder");
                    if let Some(parent) = parent {
                        if let Some(parent) = c.folder_mut(&parent) {
                            parent.folders.push(f);
                        }
                    } else {
                        c.folders.push(f);
                    }
                    self.commit_collection(c);
                }
            }
            Action::Edit(id, folder) => {
                self.edit_draft = self.collections.iter().find(|c| c.id == id).cloned();
                self.edit = Some((id, folder));
            }
            Action::Rename(id, target, folder) => {
                if let Some(c) = self.collections.iter().find(|c| c.id == id) {
                    let name = if folder {
                        let mut c = c.clone();
                        c.folder_mut(&target).map(|f| f.name.clone())
                    } else {
                        c.request(&target).map(|r| r.name.clone())
                    };
                    if let Some(name) = name {
                        self.rename = Some((id, target, folder, name));
                    }
                }
            }
            Action::DeleteFolder(id, fid) => {
                if let Some(mut c) = self.collections.iter().find(|c| c.id == id).cloned() {
                    c.remove_folder(&fid);
                    if self.commit_collection(c) {
                        self.detach_missing_tabs();
                    }
                }
            }
            Action::DeleteCollection(id) => {
                if let Some(i) = self.collections.iter().position(|c| c.id == id) {
                    let result = storage::delete_collection(&self.collections[i]);
                    if self.result(result).is_some() {
                        self.collections.remove(i);
                        self.detach_missing_tabs();
                    }
                }
            }
            // These ask for a file first; see `run`.
            Action::Export(_)
            | Action::ExportCredentials(_)
            | Action::ExportV3(_)
            | Action::ExportPortable(_) => {}
            Action::MoveFolder(c, r) => {
                self.moving_folder = true;
                self.move_request = Some((c, r));
                self.move_collection = self.collections.first().map(|c| c.id.clone());
                self.move_folder = None;
            }
            Action::Move(c, r) => {
                self.moving_folder = false;
                self.move_request = Some((c, r));
                self.move_collection = self.collections.first().map(|c| c.id.clone());
                self.move_folder = None;
            }
            Action::Reorder(id, parent, target, up) => {
                if let Some(mut c) = self.collections.iter().find(|c| c.id == id).cloned() {
                    let (requests, folders, order) = if let Some(parent) = parent {
                        let Some(f) = c.folder_mut(&parent) else {
                            return;
                        };
                        (&f.requests, &f.folders, &mut f.order)
                    } else {
                        (&c.requests, &c.folders, &mut c.order)
                    };
                    *order = child_order(requests, folders, order);
                    if let Some(i) = order.iter().position(|id| id == &target) {
                        let j = if up {
                            i.saturating_sub(1)
                        } else {
                            (i + 1).min(order.len() - 1)
                        };
                        order.swap(i, j);
                    }
                    self.commit_collection(c);
                }
            }
            Action::MoveTo(source, rid, target, folder, before) => {
                // A drop must not disturb a Move dialog that is open for something else.
                let dialog = self.move_request.take();
                let moving_folder = std::mem::replace(&mut self.moving_folder, false);
                self.move_to(&source, &rid, &target, folder, before);
                self.move_request = dialog;
                self.moving_folder = moving_folder;
            }
        }
    }
    fn detach_missing_tabs(&mut self) {
        for t in &mut self.tab_manager.tabs {
            if t.collection_id.as_ref().is_some_and(|id| {
                !self
                    .collections
                    .iter()
                    .any(|c| &c.id == id && c.request(&t.request.id).is_some())
            }) {
                t.collection_id = None;
                t.is_modified = true;
            }
        }
        self.persist_drafts();
    }
    pub(crate) fn import(&mut self, result: anyhow::Result<rustapi::import::ImportResult>) {
        self.pending_import = None;
        if let Some(import) = self.result(result) {
            if import.requires_confirmation() {
                self.pending_import = Some(import);
            } else {
                self.finish_import(import);
            }
        }
    }
    pub(crate) fn finish_import(&mut self, import: rustapi::import::ImportResult) {
        if let Some(c) = import.collection {
            let first_request = c.ordered_requests(None).into_iter().next();
            let cid = c.id.clone();
            if self.commit_collection(c) {
                self.show_import = false;
                if let Some(r) = first_request {
                    self.tab_manager.open_tab(r, Some(cid));
                }
            }
        }
        if let Some(e) = import.environment {
            if self.result(storage::save_environment(&e)).is_some() {
                self.environments.push(e);
                self.show_import = false;
            }
        }
        self.notice = import.warnings.join("\n");
    }
    pub(crate) fn import_curl_command(&mut self) {
        let request = match rustapi::import::curl_request(&self.import_text) {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };

        if let Some(target_cid) = self.import_collection.clone() {
            if let Some(mut c) = self
                .collections
                .iter()
                .find(|c| c.id == target_cid)
                .cloned()
            {
                let req_to_open = request.clone();
                if let Some(fid) = &self.import_folder {
                    if let Some(f) = c.folder_mut(fid) {
                        f.requests.push(request);
                    } else {
                        c.requests.push(request);
                    }
                } else {
                    c.requests.push(request);
                }
                if self.commit_collection(c) {
                    self.tab_manager.open_tab(req_to_open, Some(target_cid));
                    self.import_text.clear();
                    self.show_import = false;
                }
                return;
            }
        }

        let mut c = Collection::new("cURL import");
        let req_to_open = request.clone();
        let cid = c.id.clone();
        c.requests.push(request);
        if self.commit_collection(c) {
            self.tab_manager.open_tab(req_to_open, Some(cid));
            self.import_text.clear();
            self.show_import = false;
        }
    }
    pub(crate) fn open_workspace(&mut self, path: &std::path::Path) {
        if self.tab_manager.tabs.iter().any(|t| t.is_modified) {
            self.persist_drafts();
        }
        if let Some(path) = self.result(rustapi::workspace::open_workspace(path)) {
            for t in &self.tab_manager.tabs {
                if let Some((_, c)) = &t.pending {
                    c.cancel();
                }
            }
            if let Some(c) = &self.run_cancel {
                c.cancel();
            }
            let epoch = self.epoch + 1;
            std::env::set_var("RUSTAPI_DATA_DIR", path);
            let next = Self {
                epoch,
                ..Default::default()
            };
            *self = next;
        }
    }
    pub(crate) fn start_run(&mut self) {
        if self.run_cancel.is_some() {
            return;
        }
        let Some(c) = self
            .run_collection
            .as_ref()
            .and_then(|id| self.collections.iter().find(|c| &c.id == id))
            .cloned()
        else {
            self.error = Some("Select a collection".into());
            return;
        };
        let mut options = self.run_options.clone();
        options.folder = self.run_folder.clone();
        if !self.data_path.is_empty() {
            let result = rustapi::runner::load_data(std::path::Path::new(&self.data_path));
            let Some(data) = self.result(result) else {
                return;
            };
            options.data = data;
        }
        self.report = Some(RunReport::default());
        let env = self.environment().cloned();
        let service = self.service.clone();
        let secrets = self.execution_secrets();
        let cancel = Cancellation::default();
        self.run_cancel = Some(cancel.clone());
        let sender = self.sender.clone();
        let epoch = self.epoch;
        std::thread::spawn(move || {
            let result = rustapi::runner::run_with_progress(
                &service,
                &c,
                env.as_ref(),
                &options,
                secrets,
                &cancel,
                |entry| {
                    let _ = sender.send(AsyncMessage::RunProgress {
                        epoch,
                        entry: entry.clone(),
                    });
                },
            )
            .map_err(|e| e.to_string());
            let _ = sender.send(AsyncMessage::Run { epoch, result });
        });
    }
    /// Starts the browser sign-in for the active request and returns the page to open.
    pub(crate) fn authorize(&mut self) -> Option<String> {
        let tab = self.tab_manager.active_tab()?;
        let id = tab.id.clone();
        let request = self.contextual_request(tab);
        let mut vars = Variables::for_request(&request, self.environment());
        vars.local = self.variables.clone();
        vars.secrets = self.execution_secrets();
        let result = (|| -> anyhow::Result<_> {
            let mut config = vars.resolve_oauth(&request.auth.oauth)?;
            let had_redirect = !config.redirect_uri.is_empty();
            let authorization = rustapi::http::oauth::begin_authorization(&mut config)?;
            let binding = rustapi::http::oauth::authorization_binding(&config)?;
            let tab = self.tab_manager.active_tab_mut().unwrap();
            tab.request.auth.oauth.verifier = config.verifier;
            tab.request.auth.oauth.code.clear();
            if !had_redirect {
                tab.request.auth.oauth.redirect_uri = config.redirect_uri;
            }
            tab.is_modified = true;
            Ok((authorization, binding))
        })();
        match result {
            Ok((authorization, binding)) => {
                let url = authorization.url.clone();
                let sender = self.sender.clone();
                let epoch = self.epoch;
                std::thread::spawn(move || {
                    let result = authorization
                        .wait(&Cancellation::default())
                        .map_err(|error| error.to_string());
                    let _ = sender.send(AsyncMessage::Authorized {
                        epoch,
                        tab_id: id,
                        binding,
                        result,
                    });
                });
                Some(url)
            }
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }
    pub(crate) fn move_to(
        &mut self,
        cid: &str,
        rid: &str,
        target: &str,
        folder: Option<String>,
        before: Option<String>,
    ) {
        if before.as_deref() == Some(rid) {
            return;
        }
        let Some(mut source) = self.collections.iter().find(|c| c.id == cid).cloned() else {
            return;
        };
        if self.moving_folder {
            let Some(f) = source.remove_folder(rid) else {
                return;
            };
            fn contains(f: &Folder, id: &str) -> bool {
                f.id == id || f.folders.iter().any(|c| contains(c, id))
            }
            if folder.as_ref().is_some_and(|id| contains(&f, id)) {
                self.error = Some("A folder cannot be moved into itself or its descendants".into());
                return;
            }
            let mut dest = if cid == target {
                source.clone()
            } else {
                let Some(c) = self.collections.iter().find(|c| c.id == target).cloned() else {
                    return;
                };
                c
            };
            if let Some(fid) = folder {
                let Some(parent) = dest.folder_mut(&fid) else {
                    return;
                };
                parent.folders.push(f);
            } else {
                dest.folders.push(f);
            }
            if self.commit_collection(dest) && (cid == target || self.commit_collection(source)) {
                self.detach_missing_tabs();
                self.move_request = None;
            }
            return;
        }
        let Some(r) = source.remove_request(rid) else {
            return;
        };
        if cid == target {
            if !place_request(&mut source, folder.as_deref(), r, before.as_deref()) {
                self.error = Some("Target folder no longer exists".into());
                return;
            }
            if self.commit_collection(source) {
                self.move_request = None;
            }
        } else {
            let Some(mut dest) = self.collections.iter().find(|c| c.id == target).cloned() else {
                return;
            };
            if dest.request(rid).is_some() {
                self.error = Some("Target contains this request ID".into());
                return;
            }
            if !place_request(&mut dest, folder.as_deref(), r, before.as_deref()) {
                self.error = Some("Target folder no longer exists".into());
                return;
            }
            // Save destination first: a failed second write retains a recoverable source copy.
            if self.commit_collection(dest) && self.commit_collection(source) {
                for t in &mut self.tab_manager.tabs {
                    if t.collection_id.as_deref() == Some(cid) && t.request.id == rid {
                        t.collection_id = Some(target.into());
                    }
                }
                self.move_request = None;
            }
        }
        self.persist_drafts();
    }
    pub(crate) fn choose_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        files::open("Import collection")
            .filter("Collections", &["json", "yaml", "yml"])
            .then(self, window, cx, |app, path, _, _| {
                app.import(rustapi::import::path(&path));
            });
    }
    /// Saves everything that must survive the window closing.
    pub(crate) fn persist_on_exit(&mut self) {
        // Never write one workspace's state into another.
        if self.root != storage::get_app_data_dir() {
            return;
        }
        self.persist_drafts();
        self.documents.checkpoint();
        self.api_tools.checkpoint();
        if let Err(e) = storage::save_app_state(&self.app_state()) {
            eprintln!("Could not save app state: {e}");
        }
        if let Err(e) = storage::save_history(&storage::load_history()) {
            eprintln!("Could not save history: {e}");
        }
    }
    /// True when the window may close now; otherwise the unsaved-requests question opens.
    pub(crate) fn may_close(&mut self) -> bool {
        if self.allow_exit || !self.tab_manager.tabs.iter().any(|t| t.is_modified) {
            return true;
        }
        self.exit_pending = true;
        false
    }
    fn poll_tools(&mut self) -> bool {
        let (mut changed, action) = self.platform_tools.poll();
        if let Some(action) = action {
            self.apply_platform(action);
        }
        changed |= self.api_tools.poll();
        changed |= self.protocol_console.poll();
        changed | self.flow_editor.poll()
    }
    /// Takes in finished background work. True when the window has something new to show.
    pub(crate) fn poll(&mut self) -> bool {
        let busy =
            self.tab_manager.tabs.iter().any(|t| t.pending.is_some()) || self.run_cancel.is_some();
        let mut changed = self.process_messages() || busy;
        changed |= self.poll_tools();
        if self.last_draft.elapsed() > Duration::from_secs(2) {
            self.persist_drafts();
            self.documents.checkpoint();
            self.api_tools.checkpoint();
        }
        changed
    }
}
/// Adds a request before the given sibling, or last. False means the folder is missing.
fn place_request(
    collection: &mut Collection,
    folder: Option<&str>,
    request: ApiRequest,
    before: Option<&str>,
) -> bool {
    let (requests, folders, order) = if let Some(id) = folder {
        let Some(f) = collection.folder_mut(id) else {
            return false;
        };
        (&mut f.requests, &f.folders, &mut f.order)
    } else {
        (
            &mut collection.requests,
            &collection.folders,
            &mut collection.order,
        )
    };
    // Drop a position left over from an earlier stay in this parent.
    order.retain(|id| id != &request.id);
    if let Some(before) = before {
        let mut ids = child_order(requests, folders, order);
        if let Some(index) = ids.iter().position(|id| id == before) {
            ids.insert(index, request.id.clone());
            *order = ids;
        }
    }
    requests.push(request);
    true
}
/// Short, fixed-width tag for an HTTP method in lists and tabs.
pub(crate) fn method_tag(method: &rustapi::models::HttpMethod) -> String {
    use rustapi::models::HttpMethod;
    match method {
        HttpMethod::DELETE => "DEL".into(),
        HttpMethod::OPTIONS => "OPT".into(),
        HttpMethod::Custom(name) => name.chars().take(5).collect(),
        other => other.as_str().into(),
    }
}

/// The first existing file path quoted in an error such as
/// `Failed to parse collection file: "/path/Test.json": expected value`.
pub(crate) fn quoted_path(error: &str) -> Option<std::path::PathBuf> {
    error
        .split('"')
        .skip(1)
        .step_by(2)
        .map(std::path::PathBuf::from)
        .find(|p| p.is_absolute() && p.exists())
}

/// Reveal `path` in the platform file manager (selecting it where supported).
pub(crate) fn reveal_in_file_manager(path: &std::path::Path) {
    let mut command = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(path);
        c
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("explorer");
        c.arg(format!("/select,{}", path.display()));
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        });
        c
    };
    let _ = command.spawn();
}

fn merge_changes(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    target: &mut BTreeMap<String, String>,
) {
    for key in before.keys() {
        if !after.contains_key(key) {
            target.remove(key);
        }
    }
    for (k, v) in after {
        if before.get(k) != Some(v) {
            target.insert(k.clone(), v.clone());
        }
    }
}
pub(crate) fn find_folder_name<'a>(folders: &'a [Folder], id: &str) -> Option<&'a str> {
    for f in folders {
        if f.id == id {
            return Some(&f.name);
        }
        if let Some(name) = find_folder_name(&f.folders, id) {
            return Some(name);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_response_attribution_save_failure_and_draft_recovery() {
        let profile_guard = crate::test_support::Profile::new();
        let profile = &profile_guard.directory;
        let mut app = RustApiApp::default();
        let mut c = Collection::new("Collection");
        let a = ApiRequest::new("A");
        let b = ApiRequest::new("B");
        let z = ApiRequest::new("C");
        let cid = c.id.clone();
        let bid = b.id.clone();
        let zid = z.id.clone();
        c.requests = vec![a.clone(), b.clone(), z];
        assert!(app.commit_collection(c));
        app.tab_manager.open_tab(b.clone(), Some(cid.clone()));
        let tabid = app.tab_manager.active_tab().unwrap().id.clone();
        app.action(Action::Delete(cid.clone(), a.id));
        app.tab_manager.active_tab_mut().unwrap().request.url = "http://edited".into();
        app.tab_manager.active_tab_mut().unwrap().is_modified = true;
        assert!(app.save_tab(&tabid, None));
        assert_eq!(app.collections[0].request(&zid).unwrap().name, "C");
        assert_eq!(
            app.collections[0].request(&bid).unwrap().url,
            "http://edited"
        );
        app.tab_manager.active_tab_mut().unwrap().pending =
            Some(("execution".into(), Cancellation::default()));
        let sent = app.tab_manager.active_tab().unwrap().request.clone();
        app.tab_manager.open_tab(ApiRequest::new("different"), None);
        let mut sent_env = Environment::new("Sent environment");
        sent_env.variables.push(KeyValue::new("token", "old"));
        let sent_env_id = sent_env.id.clone();
        app.environments.push(sent_env);
        app.environments.push(Environment::new("Other environment"));
        app.active_environment_id = Some(app.environments[1].id.clone());
        app.variables.insert("concurrent".into(), "keep".into());
        app.sender
            .send(AsyncMessage::Response {
                epoch: app.epoch,
                tab_id: tabid.clone(),
                execution: "execution".into(),
                request: Box::new(sent),
                response: Box::new(ApiResponse {
                    status: 201,
                    ..Default::default()
                }),
                variables: Variables {
                    environment: BTreeMap::from([("token".into(), "new".into())]),
                    ..Default::default()
                },
                before: Box::new(Variables {
                    environment: BTreeMap::from([("token".into(), "old".into())]),
                    ..Default::default()
                }),
                environment_id: Some(sent_env_id),
                collection_id: Some(cid.clone()),
            })
            .unwrap();
        app.process_messages();
        assert_eq!(app.environments[0].variables[0].value, "new");
        assert!(app.environments[1].variables.is_empty());
        assert_eq!(app.variables["concurrent"], "keep");
        assert!(app.tab_manager.active_tab().unwrap().response.is_none());
        assert_eq!(
            app.tab_manager.tabs[0].response.as_ref().unwrap().status,
            201
        );
        assert_eq!(storage::load_history().entries[0].request.id, bid);
        app.tab_manager.active_tab_idx = Some(0);
        app.collections[0].file_path = Some(profile.path().to_string_lossy().into());
        app.tab_manager.active_tab_mut().unwrap().is_modified = true;
        assert!(!app.save_tab(&tabid, None));
        assert!(app.tab_manager.active_tab().unwrap().is_modified);
        assert!(app.error.is_some());
        app.persist_drafts();
        let recovered = storage::load_drafts::<TabManager>().unwrap();
        assert!(recovered.tabs[0].is_modified);
        assert!(recovered.tabs[0].response.is_none());
        assert!(recovered.tabs[0].pending.is_none());
        let second = Collection::new("Second");
        let second_id = second.id.clone();
        assert!(app.commit_collection(second));
        app.tab_manager.active_tab_mut().unwrap().collection_id = None;
        assert!(app.save_tab(&tabid, Some((second_id, None))));
        assert!(!app.tab_manager.active_tab().unwrap().is_modified);
    }
}

#[cfg(test)]
#[path = "../tests/unit/app.rs"]
mod interaction_tests;
