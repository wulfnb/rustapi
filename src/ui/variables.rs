//! Every place a `{{variable}}` can come from: environments, globals, local overrides and
//! the encrypted vault.
use super::{
    kit::*,
    rows::{key_values, RowKind},
};
use crate::{
    app::{Confirm, Removal, RustApiApp},
    models::Environment,
    storage,
};
use gpui_kit::{assets::IconName, component::label::Label, div, prelude::*, px, AnyElement};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VariablesTab {
    #[default]
    Environments,
    Globals,
    Overrides,
    Secrets,
}

pub fn page(ui: &mut Ui) -> AnyElement {
    let current = ui.app.variables_tab;
    let tabs = ui.tabs(
        "variables",
        &[
            (
                VariablesTab::Environments,
                "Environments",
                ui.app.environments.len(),
            ),
            (
                VariablesTab::Globals,
                "Globals",
                ui.app.global_variables.variables.len(),
            ),
            (VariablesTab::Overrides, "Local overrides", 0),
            (VariablesTab::Secrets, "Secrets", 0),
        ],
        current,
        |app, tab| app.variables_tab = tab,
    );
    let content = match current {
        VariablesTab::Environments => environments(ui),
        VariablesTab::Globals => globals(ui),
        VariablesTab::Overrides => overrides(ui),
        VariablesTab::Secrets => secrets(ui),
    };
    let line = super::theme::colour(ui.palette().line);
    col()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .flex_none()
                .px_2()
                .pt_1()
                .border_b_1()
                .border_color(line)
                .child(tabs),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(ui.page(&format!("variables/{current:?}"), content)),
        )
        .into_any_element()
}

fn environments(ui: &mut Ui) -> gpui_kit::Div {
    let mut list = col().child(
        row()
            .gap_3()
            .child(
                ui.button("New environment", |app, _, _| {
                    let environment = Environment::new("New environment");
                    app.view.toggled.insert(environment.id.clone(), true);
                    app.environments.push(environment);
                })
                .icon(IconName::Plus),
            )
            .child(ui.hint("Pick the one to use at the top of the window.")),
    );
    if ui.app.environments.is_empty() {
        return list.child(ui.empty(
            "No environments yet",
            "Keep values that differ between, say, staging and production in one each, and switch between them.",
            None,
        ));
    }
    for (index, environment) in ui.app.environments.clone().into_iter().enumerate() {
        let id = environment.id.clone();
        let section = ui.section(&id, environment.name.clone(), false, |ui| {
            let of = environment.id.clone();
            let this = Lens::new(move |app| app.environments.iter_mut().find(|e| e.id == of));
            let name = ui.text_field("Environment name", "", lens!(this, name));
            let table = key_values(ui, "variables", RowKind::Plain, lens!(this, variables));
            let (export, remove) = (environment.clone(), environment.clone());
            col()
                .gap_3()
                .child(name)
                .child(ui.hint("Write {{vault:name}} for anything sensitive."))
                .child(table)
                .child(
                    row()
                        .gap_2()
                        .child(ui.primary("Save environment", move |app, _, _| {
                            if let Some(environment) = app.environments.get_mut(index) {
                                environment.updated_at = chrono::Utc::now();
                                let saved = storage::save_environment(environment);
                                if app.result(saved).is_some() {
                                    app.notice = "Environment saved.".into();
                                }
                            }
                        }))
                        .child(ui.button("Export (redacted)", move |app, window, cx| {
                            let environment = export.clone();
                            super::files::save("Export environment")
                                .json(&environment.name)
                                .then(app, window, cx, move |app, path, _, _| {
                                    let written = rustapi::export::environment(&environment, false)
                                        .and_then(|exported| {
                                            rustapi::workspace::atomic_write(
                                                &path,
                                                &serde_json::to_vec_pretty(&exported.document)?,
                                            )
                                        });
                                    app.result(written);
                                });
                        }))
                        .child(ui.button("Delete environment", move |app, _, _| {
                            app.confirm = Some(Confirm {
                                title: format!("Delete \u{201c}{}\u{201d}?", remove.name),
                                message:
                                    "This removes the environment and its file in this workspace."
                                        .into(),
                                button: "Delete environment",
                                removal: Removal::Environment(remove.id.clone()),
                            });
                        })),
                )
                .into_any_element()
        });
        list = list.child(section);
    }
    list
}

/// Name and value lines for a map. `save` runs after every change.
fn map_editor(
    ui: &mut Ui,
    names: Vec<String>,
    values: Lens<BTreeMap<String, String>>,
    new_key: Lens<String>,
    new_value: Lens<String>,
    add_label: &str,
    save: fn(&mut RustApiApp),
) -> AnyElement {
    let mut table = col().gap_1();
    for name in names {
        let line = ui.scoped(format!("value/{name}"), |ui| {
            let (read, write, remove) = (values.clone(), values.clone(), values.clone());
            let (of, to, gone) = (name.clone(), name.clone(), name.clone());
            let value = ui.input(
                "Value",
                "Value",
                Bind::new(
                    move |app| read.get(app).and_then(|values| values.get(&of).cloned()),
                    move |app, text| {
                        if let Some(value) = write.get(app).and_then(|v| v.get_mut(&to)) {
                            *value = text.into();
                            save(app);
                        }
                    },
                ),
            );
            row()
                .gap_2()
                .child(ui.mono(name.clone()).w(px(220.)).truncate())
                .child(div().flex_1().child(value))
                .child(
                    ui.icon_button(IconName::Close, "Remove variable", move |app, _, _| {
                        if let Some(values) = remove.get(app) {
                            values.remove(&gone);
                            save(app);
                        }
                    }),
                )
        });
        table = table.child(line);
    }
    let (key, value) = (new_key.clone(), new_value.clone());
    let add = std::rc::Rc::new(move |app: &mut RustApiApp| {
        let name = key
            .get(app)
            .map(|key| key.trim().to_owned())
            .unwrap_or_default();
        if name.is_empty() {
            return;
        }
        let text = value.get(app).map(std::mem::take).unwrap_or_default();
        if let Some(key) = key.get(app) {
            key.clear();
        }
        if let Some(values) = values.get(app) {
            values.insert(name, text);
        }
        save(app);
    });
    let enter = add.clone();
    let name = ui.input("New variable name", "Name", new_key);
    let value = ui.input_then(
        "New variable value",
        "Value",
        new_value,
        move |app, _, _| {
            enter(app);
        },
    );
    table
        .child(
            row()
                .pt_2()
                .gap_2()
                .child(div().w(px(220.)).child(name))
                .child(div().flex_1().child(value))
                .child(
                    ui.button(add_label, move |app, _, _| add(app))
                        .icon(IconName::Plus),
                ),
        )
        .into_any_element()
}

fn globals(ui: &mut Ui) -> gpui_kit::Div {
    let names = ui.app.global_variables.variables.keys().cloned().collect();
    let table = map_editor(
        ui,
        names,
        lens!(global_variables.variables),
        lens!(global_key),
        lens!(global_value),
        "Add global variable",
        |app| {
            let saved = app.global_variables.save(&storage::get_app_data_dir());
            app.result(saved);
        },
    );
    col()
        .child(ui.hint(
            "Available to every request, unless a collection, environment or script sets the same name. Kept on this computer in .local/globals.json.",
        ))
        .child(table)
}

fn overrides(ui: &mut Ui) -> gpui_kit::Div {
    let Some((id, name)) = ui.app.environment().map(|e| (e.id.clone(), e.name.clone())) else {
        return col().child(ui.empty(
            "No environment selected",
            "Choose an environment at the top of the window to replace some of its values just for you.",
            None,
        ));
    };
    // Older files key overrides by name; editing moves them to the identifier.
    let current = ui.app.environment_overrides.get_overrides(&id, &name);
    let names = current.keys().cloned().collect();
    let table = map_editor(
        ui,
        names,
        Lens::new(move |app| {
            let current = current.clone();
            Some(
                app.environment_overrides
                    .overrides
                    .entry(id.clone())
                    .or_insert(current),
            )
        }),
        lens!(override_key),
        lens!(override_value),
        "Add override",
        |app| {
            let saved = app.environment_overrides.save(&storage::get_app_data_dir());
            app.result(saved);
        },
    );
    col()
        .child(ui.heading(format!("Your values for {name}")))
        .child(ui.hint(
            "These win over the shared environment file. They stay in .local/ and are never exported or committed.",
        ))
        .child(table)
}

fn secrets(ui: &mut Ui) -> gpui_kit::Div {
    if !ui.app.vault_unlocked {
        let password = ui.secret_then(
            "Vault password",
            "At least 12 characters",
            lens!(vault_password),
            |app, _, _| app.unlock_vault(),
        );
        let exists = storage::get_app_data_dir()
            .join(".local/vault.json")
            .exists();
        return col()
            .max_w(px(460.))
            .child(ui.heading("The vault is locked"))
            .child(ui.hint(
                "Keep credentials here and write {{vault:name}} where you need them. The password is never stored, so it cannot be recovered.",
            ))
            .child(ui.labelled("Vault password", password))
            .child(row().child(ui.primary(
                if exists { "Unlock vault" } else { "Create vault" },
                |app, _, _| app.unlock_vault(),
            )));
    }
    let mut stored = col().gap_1();
    for key in ui.app.secrets.keys().cloned().collect::<Vec<_>>() {
        let line = ui.scoped(format!("secret/{key}"), |ui| {
            let gone = key.clone();
            row()
                .gap_2()
                .child(ui.mono(format!("{{{{vault:{key}}}}}")).flex_1())
                .child(ui.button("Delete secret", move |app, _, _| {
                    let mut next = app.secrets.clone();
                    next.remove(&gone);
                    app.save_secrets(next);
                }))
        });
        stored = stored.child(line);
    }
    let name = ui.text_field("Secret name", "api_token", lens!(secret_name));
    let value = ui.secret_field("Secret value", "", lens!(secret_value));
    let mut tokens = col().gap_1();
    let list = ui.app.service.token_summaries();
    if list.is_empty() {
        tokens = tokens.child(ui.hint("None kept."));
    }
    for token in list {
        let line = ui.scoped(format!("token/{}", token.id), |ui| {
            let id = token.id.clone();
            row()
                .gap_3()
                .child(Label::new(token.label).flex_1())
                .child(ui.hint(format!("Valid for {} s", token.valid_for_seconds)))
                .child(ui.hint(if token.refreshable {
                    "Can be refreshed"
                } else {
                    "Cannot be refreshed"
                }))
                .child(ui.button("Forget token", move |app, _, _| {
                    let forgotten = app.service.forget_token(&id);
                    app.result(forgotten);
                }))
        });
        tokens = tokens.child(line);
    }
    col()
        .max_w(px(640.))
        .child(
            row()
                .justify_between()
                .child(ui.heading("Secrets"))
                .child(ui.button("Lock vault", |app, _, _| app.lock_vault())),
        )
        .child(stored)
        .child(name)
        .child(value)
        .child(row().child(ui.primary("Save secret", |app, _, _| {
            let name = app.secret_name.trim().to_owned();
            if name.is_empty() {
                return;
            }
            let mut next = app.secrets.clone();
            next.insert(name, app.secret_value.clone());
            if app.save_secrets(next) {
                app.secret_name.clear();
                app.secret_value.clear();
            }
        })))
        .child(div().pt_3().child(ui.heading("Sign-in tokens")))
        .child(tokens)
}
impl RustApiApp {
    fn unlock_vault(&mut self) {
        let local = storage::get_app_data_dir().join(".local");
        let password = self.vault_password.clone();
        let opened = rustapi::secrets::load(&local.join("vault.json"), &password);
        let Some(secrets) = self.result(opened) else {
            return;
        };
        self.secrets = secrets;
        let tokens = self
            .service
            .unlock_tokens(&local.join("oauth-tokens.json"), &password);
        self.vault_unlocked = self.result(tokens).is_some();
        let cookies = local.join("cookies.json");
        if self.vault_unlocked && cookies.exists() {
            let unlocked = self.service.cookies.unlock(&cookies, &password);
            self.result(unlocked);
        }
    }
    fn save_secrets(&mut self, next: BTreeMap<String, String>) -> bool {
        let path = storage::get_app_data_dir().join(".local/vault.json");
        let saved = rustapi::secrets::save(&path, &self.vault_password, &next);
        let saved = self.result(saved).is_some();
        if saved {
            self.secrets = next;
        }
        saved
    }
    fn lock_vault(&mut self) {
        self.platform_tools.cancel();
        self.service.lock_tokens();
        self.cookie_bridge = None;
        self.service.cookies.lock();
        self.secrets.clear();
        self.session_secrets.clear();
        self.secret_value.clear();
        self.vault_password.clear();
        self.vault_unlocked = false;
    }
}
