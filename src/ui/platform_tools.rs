//! Optional services you host yourself: a team server, drafting with a local model,
//! outside secret managers, and the workspace's own limits.
use super::kit::*;
use crate::{
    app::RustApiApp,
    models::{ApiRequest, Collection},
    storage,
};
use gpui_kit::{
    component::{button::ButtonVariants, label::Label, spinner::Spinner, Selectable, Sizable},
    prelude::*,
    px, AnyElement, ClipboardItem,
};
use rustapi::{
    http::{Cancellation, HttpService},
    platform::{
        ai,
        collaboration::{self, CatalogEntry, Config, Role, TeamServer, User},
        external_secrets,
    },
    policy::Policy,
};
use std::{
    collections::BTreeMap,
    sync::{
        mpsc::{self, Receiver},
        Arc,
    },
};
#[cfg(test)]
#[path = "../../tests/unit/platform_ui.rs"]
mod tests;

pub enum PlatformAction {
    Import(Box<Collection>),
    Draft(Box<ApiRequest>),
    ExternalSecrets(BTreeMap<String, String>),
    Linked {
        local_id: String,
        remote_id: String,
        revision: String,
    },
}
impl PlatformAction {
    fn import(collection: Collection) -> Self {
        Self::Import(Box::new(collection))
    }
    fn draft(request: ApiRequest) -> Self {
        Self::Draft(Box::new(request))
    }
}

enum Item {
    Catalog(Vec<CatalogEntry>),
    Action(PlatformAction),
    Models(Vec<String>),
}
pub struct PlatformTools {
    endpoint: String,
    token_key: String,
    catalog: Vec<CatalogEntry>,
    selected_remote: String,
    selected_local: String,
    result: String,
    receiver: Option<Receiver<Result<Item, String>>>,
    cancel: Option<Cancellation>,
    server: Option<TeamServer>,
    config: Config,
    config_path: Option<std::path::PathBuf>,
    new_token: zeroize::Zeroizing<String>,
    user_name: String,
    user_role: Role,
    policy: Policy,
    /// Whether `policy` is what the workspace has, so saving cannot undo unseen limits.
    policy_loaded: bool,
    hosts: String,
    ai_endpoint: String,
    model: String,
    models: Vec<String>,
    prompt: String,
    context: bool,
}
impl Default for PlatformTools {
    fn default() -> Self {
        Self {
            endpoint: "http://127.0.0.1:9090".into(),
            token_key: "team_token".into(),
            catalog: vec![],
            selected_remote: String::new(),
            selected_local: String::new(),
            result: String::new(),
            receiver: None,
            cancel: None,
            server: None,
            config: Config::default(),
            config_path: None,
            new_token: zeroize::Zeroizing::new(String::new()),
            user_name: "administrator".into(),
            user_role: Role::Admin,
            policy: Policy::default(),
            policy_loaded: false,
            hosts: String::new(),
            ai_endpoint: "http://127.0.0.1:11434".into(),
            model: String::new(),
            models: vec![],
            prompt: String::new(),
            context: false,
        }
    }
}
impl Drop for PlatformTools {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl PlatformTools {
    pub fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
        self.receiver = None;
    }
    fn start(&mut self, work: impl FnOnce(Cancellation) -> anyhow::Result<Item> + Send + 'static) {
        if self.cancel.is_some() {
            return;
        }
        let cancel = Cancellation::default();
        self.cancel = Some(cancel.clone());
        self.result.clear();
        let (sender, receiver) = mpsc::sync_channel(1);
        self.receiver = Some(receiver);
        std::thread::spawn(move || {
            let result = work(cancel).map_err(|error| error.to_string());
            let _ = sender.send(result);
        });
    }
    /// Takes in a finished operation, and hands over what the app itself has to do with it.
    pub fn poll(&mut self) -> (bool, Option<PlatformAction>) {
        let Some(receiver) = &self.receiver else {
            return (false, None);
        };
        let mut action = None;
        if let Ok(result) = receiver.try_recv() {
            self.cancel = None;
            self.receiver = None;
            match result {
                Ok(Item::Catalog(catalog)) => {
                    self.catalog = catalog;
                    self.result = "Catalog refreshed.".into();
                }
                Ok(Item::Models(models)) => {
                    if self.model.is_empty() {
                        self.model = models.first().cloned().unwrap_or_default();
                    }
                    self.models = models;
                }
                Ok(Item::Action(value)) => {
                    action = Some(value);
                    self.result = "Done.".into();
                }
                Err(error) => self.result = error,
            }
        }
        (true, action)
    }
    /// Runs `work` with a client for the team server, signed in with `token`.
    fn with_team(
        &mut self,
        token: Option<String>,
        work: impl FnOnce(collaboration::Client) -> anyhow::Result<Item> + Send + 'static,
    ) {
        let (endpoint, root) = (self.endpoint.clone(), storage::get_app_data_dir());
        self.start(move |_| {
            let token = token.ok_or_else(|| {
                anyhow::anyhow!(
                    "The team token is missing. Unlock the vault under Variables, Secrets."
                )
            })?;
            work(collaboration::Client::for_workspace(
                &root, &endpoint, &token,
            )?)
        });
    }
    fn report(&mut self, result: anyhow::Result<String>) {
        self.result = result.unwrap_or_else(|error| error.to_string());
    }
    fn load_policy(&mut self) {
        self.policy_loaded = true;
        match Policy::load(&storage::get_app_data_dir()) {
            Ok(policy) => {
                self.hosts = policy.allowed_hosts.join("\n");
                self.policy = policy;
            }
            Err(error) => self.report(Err(error)),
        }
    }
    fn save_policy(&mut self, service: &HttpService) {
        self.policy.allowed_hosts = self
            .hosts
            .lines()
            .map(str::trim)
            .filter(|host| !host.is_empty())
            .map(String::from)
            .collect();
        let root = storage::get_app_data_dir();
        let saved = self.policy.validate().and_then(|()| {
            let path = storage::owned_path(&root, &["workspace-policy.json"])?;
            rustapi::workspace::atomic_write(&path, &serde_json::to_vec_pretty(&self.policy)?)?;
            service.reload_policy(&root)
        });
        self.report(saved.map(|_| "Limits saved. They apply from the next request.".into()));
    }
}
impl RustApiApp {
    fn team_token(&self) -> Option<String> {
        self.execution_secrets()
            .get(&self.platform_tools.token_key)
            .cloned()
    }
    fn team_collection(&self) -> Option<Collection> {
        self.collections
            .iter()
            .find(|c| c.id == self.platform_tools.selected_local)
            .cloned()
    }
    /// Applies what a finished team, model or secret operation brought back.
    pub(crate) fn apply_platform(&mut self, action: PlatformAction) {
        match action {
            PlatformAction::Import(collection) => {
                self.import(Ok(rustapi::import::ImportResult {
                    collection: Some(*collection),
                    environment: None,
                    warnings: vec![],
                    diagnostics: vec![],
                }));
            }
            PlatformAction::Draft(request) => {
                self.tab_manager.open_tab(*request, None);
                self.page = super::Page::Requests;
            }
            PlatformAction::ExternalSecrets(values) => {
                self.session_secrets
                    .retain(|key, _| !key.starts_with("ext/"));
                self.session_secrets.extend(values);
            }
            PlatformAction::Linked {
                local_id,
                remote_id,
                revision,
            } => {
                if let Some(mut collection) =
                    self.collections.iter().find(|c| c.id == local_id).cloned()
                {
                    let settings = &mut collection.imported_settings;
                    settings.insert("team.remote_id".into(), remote_id.into());
                    settings.insert("team.revision".into(), revision.into());
                    self.commit_collection(collection);
                }
            }
        }
    }
    fn push_to_team(&mut self) {
        let Some(mut collection) = self.team_collection() else {
            return;
        };
        let setting = |collection: &Collection, key: &str| {
            collection
                .imported_settings
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(String::from)
        };
        let local_id = collection.id.clone();
        let remote_id =
            setting(&collection, "team.remote_id").unwrap_or_else(|| collection.id.clone());
        let revision = setting(&collection, "team.revision").unwrap_or_else(|| "new".into());
        collection.id.clone_from(&remote_id);
        let token = self.team_token();
        self.platform_tools.with_team(token, move |client| {
            let revision = client.push(&collection, &revision)?;
            Ok(Item::Action(PlatformAction::Linked {
                local_id,
                remote_id,
                revision,
            }))
        });
    }
    fn pull_from_team(&mut self) {
        let id = self.platform_tools.selected_remote.clone();
        let token = self.team_token();
        self.platform_tools.with_team(token, move |client| {
            let revision = client.pull(&id)?;
            let mut collection = revision.collection;
            collection.id = uuid::Uuid::new_v4().to_string();
            collection.file_path = None;
            let settings = &mut collection.imported_settings;
            settings.insert("team.remote_id".into(), id.into());
            settings.insert("team.revision".into(), revision.revision.into());
            Ok(Item::Action(PlatformAction::import(collection)))
        });
    }
}

pub fn page(ui: &mut Ui) -> AnyElement {
    if ui.app.team_collection().is_none() {
        ui.app.platform_tools.selected_local = ui
            .app
            .collections
            .first()
            .map(|c| c.id.clone())
            .unwrap_or_default();
    }
    let cancel = ui.app.platform_tools.cancel.is_some();
    let result = ui.app.platform_tools.result.clone();
    let status = (cancel || !result.is_empty()).then(|| {
        ui.card().child(
            row()
                .gap_2()
                .children(cancel.then(|| Spinner::new().small()))
                .child(Label::new(if cancel { "Working".to_owned() } else { result }).flex_1())
                .children(cancel.then(|| {
                    ui.button("Cancel operation", |app, _, _| app.platform_tools.cancel())
                })),
        )
    });
    let sections = [
        ui.section("team", "Share with a team", true, team),
        ui.section("host", "Host a team server", false, host),
        ui.section("ai", "Draft a request with a local model", false, draft),
        ui.section("secrets", "Outside secret managers and MCP", false, outside),
        ui.section("policy", "Limits for this workspace", false, policy),
    ];
    let content = col()
        .max_w(px(820.))
        .child(ui.heading("Team and self-hosted tools"))
        .child(ui.hint(
            "Everything here is optional and needs no account. Nothing connects until you ask it to.",
        ))
        .children(status)
        .children(sections);
    ui.page("page", content)
}

fn team(ui: &mut Ui) -> AnyElement {
    let endpoint = ui.text_field(
        "Team server URL",
        "http://127.0.0.1:9090",
        lens!(platform_tools.endpoint),
    );
    let token = ui.text_field(
        "Name of the secret that holds your team token",
        "team_token",
        lens!(platform_tools.token_key),
    );
    let choices = ui
        .app
        .collections
        .iter()
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect::<Vec<_>>();
    let has_collection = !choices.is_empty();
    let collection = ui.select(
        "Your collection",
        choices,
        lens!(platform_tools.selected_local),
    );
    let tools = &ui.app.platform_tools;
    let idle = tools.cancel.is_none();
    let selected = tools.selected_remote.clone();
    let docs = format!(
        "{}/v1/docs/{selected}",
        tools.endpoint.trim_end_matches('/')
    );
    let entries = tools.catalog.clone();
    let mut catalog = col().gap_1();
    for entry in entries {
        let id = entry.id.clone();
        let line = ui.scoped(format!("remote/{id}"), |ui| {
            let on = selected == id;
            row()
                .gap_3()
                .child(
                    ui.button(&entry.name, move |app, _, _| {
                        app.platform_tools.selected_remote = id.clone();
                    })
                    .ghost()
                    .selected(on),
                )
                .child(ui.hint(format!(
                    "Version {}, {} requests, updated {}",
                    entry.version, entry.requests, entry.updated_at
                )))
        });
        catalog = catalog.child(line);
    }
    let chosen = !selected.is_empty();
    col()
        .gap_3()
        .child(endpoint)
        .child(token)
        .child(
            row()
                .items_end()
                .gap_2()
                .child(ui.labelled("Your collection", row().child(collection)))
                .child(enabled(
                    ui.button("Send to the team", |app, _, _| app.push_to_team()),
                    idle && has_collection,
                )),
        )
        .child(ui.hint(
            "Credentials are redacted and vault references kept. If someone else changed it first, import their copy and compare before sending again.",
        ))
        .child(row().child(enabled(
            ui.button("Refresh catalog", |app, _, _| {
                let token = app.team_token();
                app.platform_tools
                    .with_team(token, |client| Ok(Item::Catalog(client.catalog()?)));
            }),
            idle,
        )))
        .child(catalog)
        .child(
            row()
                .gap_2()
                .child(enabled(
                    ui.button("Import as a local copy", |app, _, _| app.pull_from_team()),
                    idle && chosen,
                ))
                .child(enabled(
                    ui.button("Copy documentation link", move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(docs.clone()));
                    }),
                    chosen,
                )),
        )
        .into_any_element()
}

fn host(ui: &mut Ui) -> AnyElement {
    let tools = &ui.app.platform_tools;
    let path = tools
        .config_path
        .as_ref()
        .map(|path| path.display().to_string());
    let address = tools
        .server
        .as_ref()
        .map(|server| format!("http://{}", server.server.address));
    if let Some(address) = address {
        let url = address.clone();
        return col()
            .gap_2()
            .child(Label::new(format!("Listening on {address}")))
            .child(
                row()
                    .gap_2()
                    .child(ui.button("Use this server above", move |app, _, _| {
                        app.platform_tools.endpoint.clone_from(&url);
                    }))
                    .child(ui.button("Stop team server", |app, _, _| {
                        app.platform_tools.server = None;
                    })),
            )
            .child(ui.hint("Stop it to change people or settings."))
            .into_any_element();
    }
    let users = tools.config.users.clone();
    let token = !tools.new_token.is_empty();
    let port = ui.number("Port", 0..=u16::MAX, lens!(platform_tools.config.port));
    let public = ui.check(
        "Let anyone read the documentation",
        lens!(platform_tools.config.public_documentation),
    );
    let name = ui.input("Person", "Name", lens!(platform_tools.user_name));
    let role = ui.select(
        "Role",
        options(&[Role::Admin, Role::Editor, Role::Viewer], |role| {
            format!("{role:?}")
        }),
        lens!(platform_tools.user_role),
    );
    let mut people = col().gap_1();
    for (index, user) in users.iter().enumerate() {
        let line = ui.scoped(format!("user/{index}"), |ui| {
            row()
                .gap_3()
                .child(Label::new(user.name.clone()).w(px(180.)))
                .child(ui.hint(format!("{:?}", user.role)).w(px(70.)))
                .child(ui.hint(format!("Until {}", describe_expiry(user))).flex_1())
                .child(ui.button("Revoke", move |app, _, _| {
                    app.platform_tools.config.users.remove(index);
                }))
        });
        people = people.child(line);
    }
    let new_token = token.then(|| {
        ui.card()
            .child(Label::new(
                "New token created. Copy it now: only a hash is saved, so it cannot be shown again.",
            ))
            .child(
                row()
                    .gap_2()
                    .child(ui.primary("Copy token", |app, _, cx| {
                        let token = app.platform_tools.new_token.to_string();
                        cx.write_to_clipboard(ClipboardItem::new_string(token));
                    }))
                    .child(ui.button("Use it myself until I quit", |app, _, _| {
                        let tools = &app.platform_tools;
                        let (key, token) = (tools.token_key.clone(), tools.new_token.to_string());
                        app.session_secrets.insert(key, token);
                    })),
            )
    });
    col()
        .gap_3()
        .children(path.map(|path| ui.hint(path)))
        .child(ui.hint(
            "Listens on this computer only. Put a proxy with TLS in front of it for others to reach it.",
        ))
        .child(
            row()
                .gap_4()
                .items_end()
                .child(ui.labelled("Port (0 picks a free one)", port))
                .child(public),
        )
        .child(ui.heading("People"))
        .child(people)
        .child(
            row()
                .gap_2()
                .child(name.w(px(200.)))
                .child(role)
                .child(ui.button("Add with a 30-day token", |app, _, _| {
                    let tools = &mut app.platform_tools;
                    match User::issue(tools.user_name.clone(), tools.user_role, 30) {
                        Ok((user, token)) => {
                            tools.config.users.push(user);
                            tools.new_token = zeroize::Zeroizing::new(token);
                        }
                        Err(error) => tools.report(Err(error)),
                    }
                })),
        )
        .children(new_token)
        .child(
            row()
                .gap_2()
                .child(ui.primary("Start team server", |app, _, _| {
                    let tools = &mut app.platform_tools;
                    let root = storage::get_app_data_dir();
                    let started = storage::owned_path(&root, &[".local", "team-data"])
                        .and_then(|path| TeamServer::start(&path, tools.config.clone()));
                    match started {
                        Ok(server) => tools.server = Some(server),
                        Err(error) => tools.report(Err(error)),
                    }
                }))
                .child(ui.button("Load settings", |app, window, cx| {
                    super::files::open("Load team server settings").then(
                        app,
                        window,
                        cx,
                        |app, path, _, _| {
                            let tools = &mut app.platform_tools;
                            let loaded = rustapi::tools_cli::read(&path, 1024 * 1024)
                                .and_then(|text| Ok(serde_json::from_str::<Config>(&text)?))
                                .and_then(|config| {
                                    config.validate()?;
                                    Ok(config)
                                });
                            match loaded {
                                Ok(config) => {
                                    tools.config = config;
                                    tools.config_path = Some(path);
                                }
                                Err(error) => tools.report(Err(error)),
                            }
                        },
                    );
                }))
                .child(ui.button("Save settings", |app, window, cx| {
                    super::files::save("Save team server settings")
                        .json("team-server")
                        .then(app, window, cx, |app, path, _, _| {
                            let tools = &mut app.platform_tools;
                            let saved = tools.config.validate().and_then(|()| {
                                let bytes = serde_json::to_vec_pretty(&tools.config)?;
                                rustapi::workspace::atomic_write(&path, &bytes)
                            });
                            if saved.is_ok() {
                                tools.config_path = Some(path);
                            }
                            tools.report(saved.map(|()| "Settings saved.".into()));
                        });
                })),
        )
        .into_any_element()
}
fn describe_expiry(user: &User) -> String {
    serde_json::to_value(user.expires_at)
        .ok()
        .and_then(|value| value.as_str().map(|text| text.chars().take(10).collect()))
        .unwrap_or_else(|| "revoked".into())
}

fn draft(ui: &mut Ui) -> AnyElement {
    let endpoint = ui.text_field(
        "Ollama URL",
        "http://127.0.0.1:11434",
        lens!(platform_tools.ai_endpoint),
    );
    let model = ui.input("Model", "Model name", lens!(platform_tools.model));
    let tools = &ui.app.platform_tools;
    let (idle, models, current) = (
        tools.cancel.is_none(),
        tools.models.clone(),
        tools.model.clone(),
    );
    let ready = idle && !tools.model.trim().is_empty() && !tools.prompt.trim().is_empty();
    let known = (!models.is_empty()).then(|| {
        ui.choose(
            "Installed models",
            &current,
            options(&models, Clone::clone),
            |app, model| {
                app.platform_tools.model = model;
            },
        )
    });
    let prompt = ui.area(
        "What should the request do?",
        "Create a customer with a name and an email",
        3,
        lens!(platform_tools.prompt),
    );
    let context = ui.check(
        "Show it the collection chosen above, redacted",
        lens!(platform_tools.context),
    );
    col()
        .gap_3()
        .child(endpoint)
        .child(ui.labelled(
            "Model",
            row()
                .gap_2()
                .child(model.w(px(240.)))
                .children(known)
                .child(enabled(
                    ui.button("List installed models", |app, _, _| {
                        let service = app.service.clone();
                        let endpoint = app.platform_tools.ai_endpoint.clone();
                        app.platform_tools.start(move |cancel| {
                            Ok(Item::Models(ai::models(&service, &endpoint, &cancel)?))
                        });
                    }),
                    idle,
                )),
        ))
        .child(ui.labelled("What should the request do?", prompt))
        .child(context)
        .child(row().child(enabled(
            ui.primary("Draft request", |app, _, _| {
                let service = app.service.clone();
                let collection = app
                    .platform_tools
                    .context
                    .then(|| app.team_collection())
                    .flatten();
                let tools = &mut app.platform_tools;
                let (endpoint, model, prompt) = (
                    tools.ai_endpoint.clone(),
                    tools.model.clone(),
                    tools.prompt.clone(),
                );
                tools.start(move |cancel| {
                    let request = ai::draft(
                        &service,
                        &endpoint,
                        &model,
                        &prompt,
                        collection.as_ref(),
                        &cancel,
                    )?;
                    Ok(Item::Action(PlatformAction::draft(request)))
                });
            }),
            ready,
        )))
        .child(ui.hint(
            "Your description goes to that address. The draft opens unsent, without scripts or connection settings.",
        ))
        .into_any_element()
}

fn outside(ui: &mut Ui) -> AnyElement {
    let idle = ui.app.platform_tools.cancel.is_none();
    col()
        .gap_3()
        .child(Label::new(
            "List Vault KV v2 or AWS Secrets Manager entries in secret-providers.json. Use them as {{vault:ext/alias}}; the values stay in memory.",
        ))
        .child(row().child(enabled(
            ui.button("Fetch outside secrets", |app, _, _| {
                let (root, service) = (storage::get_app_data_dir(), app.service.clone());
                app.platform_tools.start(move |cancel| {
                    let values = external_secrets::load(&root, &service, &cancel)?;
                    Ok(Item::Action(PlatformAction::ExternalSecrets(values)))
                });
            }),
            idle,
        )))
        .child(Label::new("Give an MCP client access to this workspace with:"))
        .child(ui.mono("rustapi mcp serve --workspace <directory>"))
        .child(ui.hint("Add --allow-execution only if that client may run saved profiles."))
        .into_any_element()
}

fn policy(ui: &mut Ui) -> AnyElement {
    if !ui.app.platform_tools.policy_loaded {
        ui.app.platform_tools.load_policy();
    }
    let checks = [
        ui.check(
            "Require encrypted connections",
            lens!(platform_tools.policy.require_encryption),
        ),
        ui.check(
            "Allow requests to skip certificate checks",
            lens!(platform_tools.policy.allow_insecure_tls),
        ),
        ui.check("Allow scripts", lens!(platform_tools.policy.allow_scripts)),
        ui.check(
            "Allow outside secret managers",
            lens!(platform_tools.policy.allow_external_secrets),
        ),
        ui.check("Allow model servers", lens!(platform_tools.policy.allow_ai)),
        ui.check(
            "Allow MCP clients to run profiles",
            lens!(platform_tools.policy.allow_mcp_execution),
        ),
    ];
    let hosts = ui.area(
        "Allowed hosts",
        "api.example.com\n*.example.test",
        3,
        lens!(platform_tools.hosts),
    );
    col()
        .gap_3()
        .child(col().gap_2().children(checks))
        .child(ui.labelled("Allowed hosts, one per line. Empty allows all.", hosts))
        .child(
            row()
                .gap_2()
                .child(ui.primary("Save limits", |app, _, _| {
                    let service: Arc<HttpService> = app.service.clone();
                    app.platform_tools.save_policy(&service);
                }))
                .child(ui.button("Undo changes", |app, _, _| app.platform_tools.load_policy())),
        )
        .into_any_element()
}
