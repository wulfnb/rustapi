//! Questions and small forms that need an answer before work goes on. Only one shows at a
//! time; the order here is the order in which they sit on top of each other.
use super::{auth_editor, kit::*};
use crate::{
    app::{find_folder_name, RustApiApp},
    http::CodeGenLanguage,
    models::*,
    storage,
};
use gpui_kit::{
    assets::IconName,
    component::{button::ButtonVariants, label::Label, Disableable},
    div,
    prelude::*,
    px, AnyElement, ClipboardItem, Context, Window,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Open {
    Confirm,
    Exit,
    ImportReview,
    NewCollection,
    SaveAs,
    CloseTab,
    Rename,
    Settings,
    Move,
    Import,
    Code,
}
impl RustApiApp {
    fn open_dialog(&self) -> Option<Open> {
        [
            (self.confirm.is_some(), Open::Confirm),
            (self.pending_import.is_some(), Open::ImportReview),
            (self.show_new_collection, Open::NewCollection),
            (self.save_as.is_some(), Open::SaveAs),
            (self.exit_pending, Open::Exit),
            (self.close_pending.is_some(), Open::CloseTab),
            (self.rename.is_some(), Open::Rename),
            (
                self.edit.is_some() && self.edit_draft.is_some(),
                Open::Settings,
            ),
            (self.move_request.is_some(), Open::Move),
            (self.show_import, Open::Import),
            (self.show_code, Open::Code),
        ]
        .into_iter()
        .find_map(|(open, dialog)| open.then_some(dialog))
    }
    pub(crate) fn has_modal(&self) -> bool {
        self.open_dialog().is_some()
    }
    /// Closes the topmost dialog without doing what it offers.
    pub(crate) fn dismiss(&mut self, cx: &mut Context<Self>) {
        match self.open_dialog() {
            Some(Open::Confirm) => self.confirm = None,
            Some(Open::Exit) => self.exit_pending = false,
            Some(Open::ImportReview) => self.pending_import = None,
            Some(Open::NewCollection) => self.show_new_collection = false,
            Some(Open::SaveAs) => self.save_as = None,
            Some(Open::CloseTab) => self.close_pending = None,
            Some(Open::Rename) => self.rename = None,
            Some(Open::Settings) => self.edit = None,
            Some(Open::Move) => self.move_request = None,
            Some(Open::Import) => self.show_import = false,
            Some(Open::Code) => self.show_code = false,
            None => {}
        }
        cx.notify();
    }
    fn create_collection(&mut self) {
        let name = self.new_name.trim().to_owned();
        if !name.is_empty() && self.commit_collection(Collection::new(&name)) {
            self.new_name.clear();
            self.show_new_collection = false;
            let id = self.collections.last().map(|c| c.id.clone());
            if self.save_as.is_some() {
                self.save_collection = id;
                self.save_folder = None;
            }
        }
    }
    fn apply_rename(&mut self) {
        let Some((cid, target, folder, name)) = self.rename.clone() else {
            return;
        };
        let Some(mut c) = self.collections.iter().find(|c| c.id == cid).cloned() else {
            return;
        };
        if name.trim().is_empty() {
            return;
        }
        if folder {
            if let Some(f) = c.folder_mut(&target) {
                f.name = name;
            }
        } else if let Some(r) = c.request_mut(&target) {
            r.name = name.clone();
            if self.commit_collection(c) {
                for tab in &mut self.tab_manager.tabs {
                    if tab.collection_id.as_ref() == Some(&cid) && tab.request.id == target {
                        tab.request.name = name.clone();
                    }
                }
                self.rename = None;
            }
            return;
        }
        if self.commit_collection(c) {
            self.rename = None;
        }
    }
    fn save_into(&mut self) {
        let (Some(id), Some(collection)) = (self.save_as.clone(), self.save_collection.clone())
        else {
            return;
        };
        if self.save_tab(&id, Some((collection, self.save_folder.clone()))) {
            self.save_as = None;
            if self.close_pending.as_ref() == Some(&id) {
                self.close_tab(&id);
                self.close_pending = None;
            }
        }
    }
}
type Pressed = Box<dyn Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>)>;
fn cancel(ui: &Ui) -> AnyElement {
    ui.button("Cancel", |app, _, cx| app.dismiss(cx))
        .into_any_element()
}
/// Every folder of a collection, as `Parent / Child`, below a first entry for its root.
fn folder_options(folders: &[Folder], root: &str) -> Vec<(Option<String>, String)> {
    fn add(folders: &[Folder], prefix: &str, list: &mut Vec<(Option<String>, String)>) {
        for folder in folders {
            let name = format!("{prefix}{}", folder.name);
            list.push((Some(folder.id.clone()), name.clone()));
            add(&folder.folders, &format!("{name} / "), list);
        }
    }
    let mut list = vec![(None, root.to_owned())];
    add(folders, "", &mut list);
    list
}
/// Picks a collection and one of its folders. `none` is offered when no collection is needed.
pub(super) fn destination(
    ui: &mut Ui,
    none: Option<&str>,
    root: &str,
    collection: Lens<Option<String>>,
    folder: Lens<Option<String>>,
) -> AnyElement {
    let current = collection.get(ui.app).cloned().flatten();
    let mut choices: Vec<_> = none
        .map(|label| (None, label.to_owned()))
        .into_iter()
        .collect();
    choices.extend(
        ui.app
            .collections
            .iter()
            .map(|c| (Some(c.id.clone()), c.name.clone())),
    );
    let reset = folder.clone();
    let picker = ui.choose("Collection", &current, choices, move |app, value| {
        if let Some(target) = collection.get(app) {
            *target = value;
        }
        if let Some(folder) = reset.get(app) {
            *folder = None;
        }
    });
    let folders = current
        .and_then(|id| ui.app.collections.iter().find(|c| c.id == id))
        .filter(|c| !c.folders.is_empty())
        .map(|c| folder_options(&c.folders, root));
    let folders = folders.map(|folders| {
        let select = ui.select("Folder", folders, folder);
        ui.labelled("Folder", row().child(select))
    });
    row()
        .items_start()
        .gap_4()
        .child(ui.labelled("Collection", row().child(picker)))
        .children(folders)
        .into_any_element()
}

pub fn view(ui: &mut Ui) -> Option<AnyElement> {
    let open = ui.app.open_dialog()?;
    Some(ui.scoped("modal", |ui| match open {
        Open::Confirm => confirm(ui),
        Open::Exit => exit(ui),
        Open::ImportReview => import_review(ui),
        Open::NewCollection => new_collection(ui),
        Open::SaveAs => save_as(ui),
        Open::CloseTab => close_tab(ui),
        Open::Rename => rename(ui),
        Open::Settings => settings(ui),
        Open::Move => move_item(ui),
        Open::Import => import(ui),
        Open::Code => code(ui),
    }))
}

fn confirm(ui: &mut Ui) -> AnyElement {
    let Some(question) = ui.app.confirm.clone() else {
        return div().into_any_element();
    };
    let body = col().child(Label::new(question.message));
    let footer = vec![
        cancel(ui),
        gpui_kit::component::Sizable::small(
            gpui_kit::component::button::Button::new(ui.element_id("confirm"))
                .label(question.button)
                .danger(),
        )
        .on_click(ui.on(|app, _, _| app.confirm_removal()))
        .into_any_element(),
    ];
    ui.modal(&question.title, 440., body, footer)
}

fn exit(ui: &mut Ui) -> AnyElement {
    let count = ui
        .app
        .tab_manager
        .tabs
        .iter()
        .filter(|t| t.is_modified)
        .count();
    let body = col().child(Label::new(if count == 1 {
        "One request has changes you have not saved. Save it to a collection, or keep it as a draft that comes back next time.".to_owned()
    } else {
        format!("{count} requests have changes you have not saved. Save them to collections, or keep them as drafts that come back next time.")
    }));
    let buttons: [(&str, bool, Pressed); 3] = [
        (
            "Discard and quit",
            false,
            Box::new(|app, window, _| {
                app.tab_manager = super::TabManager::new();
                app.persist_drafts();
                app.quit(window);
            }),
        ),
        (
            "Keep drafts and quit",
            false,
            Box::new(|app, window, _| {
                let saved = storage::save_drafts(&app.tab_manager);
                if app.result(saved).is_some() {
                    app.quit(window);
                }
            }),
        ),
        (
            "Save all",
            true,
            Box::new(|app, window, _| {
                let modified: Vec<_> = app
                    .tab_manager
                    .tabs
                    .iter()
                    .filter(|t| t.is_modified)
                    .map(|t| t.id.clone())
                    .collect();
                if modified.iter().all(|id| app.save_tab(id, None)) {
                    app.quit(window);
                }
            }),
        ),
    ];
    let mut footer = vec![cancel(ui)];
    for (label, primary, run) in buttons {
        footer.push(if primary {
            ui.primary(label, run).into_any_element()
        } else {
            ui.button(label, run).into_any_element()
        });
    }
    ui.modal("Quit with unsaved requests?", 520., body, footer)
}

fn import_review(ui: &mut Ui) -> AnyElement {
    let lost = ui
        .app
        .pending_import
        .as_ref()
        .map_or(vec![], |import| import.diagnostics.clone());
    let body = col()
        .child(Label::new(
            "Some of the source has no place here and would be left out. Nothing has been imported yet.",
        ))
        .children(lost.into_iter().map(|item| {
            ui.card()
                .gap_1()
                .child(ui.mono(item.path))
                .child(Label::new(item.message))
        }));
    let footer = vec![
        cancel(ui),
        ui.primary("Import without them", |app, _, _| {
            if let Some(import) = app.pending_import.take() {
                app.finish_import(import);
            }
        })
        .into_any_element(),
    ];
    ui.modal("Review what cannot be imported", 640., body, footer)
}

fn new_collection(ui: &mut Ui) -> AnyElement {
    let name = ui.input_then(
        "Collection name",
        "Payments API",
        lens!(new_name),
        |app, _, _| app.create_collection(),
    );
    let body = col().child(ui.labelled("Name", name));
    let ready = !ui.app.new_name.trim().is_empty();
    let footer = vec![
        cancel(ui),
        ui.primary("Create", |app, _, _| app.create_collection())
            .disabled(!ready)
            .into_any_element(),
    ];
    ui.modal("New collection", 420., body, footer)
}

fn save_as(ui: &mut Ui) -> AnyElement {
    let body = if ui.app.collections.is_empty() {
        col()
            .items_start()
            .child(Label::new(
                "A request is saved inside a collection. Create one first.",
            ))
            .child(ui.button("New collection", |app, _, _| {
                app.show_new_collection = true;
                app.view.focus = Some("dialog/modal/Collection name".into());
            }))
    } else {
        let place = destination(
            ui,
            None,
            "Top of the collection",
            lens!(save_collection),
            lens!(save_folder),
        );
        col().child(place)
    };
    let ready = ui.app.save_collection.is_some();
    let footer = vec![
        cancel(ui),
        ui.primary("Save", |app, _, _| app.save_into())
            .disabled(!ready)
            .into_any_element(),
    ];
    ui.modal("Save request", 480., body, footer)
}

fn close_tab(ui: &mut Ui) -> AnyElement {
    let Some(id) = ui.app.close_pending.clone() else {
        return div().into_any_element();
    };
    let name = ui
        .app
        .tab_manager
        .tabs
        .iter()
        .find(|tab| tab.id == id)
        .map_or_else(String::new, |tab| tab.request.name.clone());
    let body = col().child(Label::new(format!(
        "\u{201c}{name}\u{201d} has changes that are not in a collection yet."
    )));
    let (discard, save) = (id.clone(), id);
    let footer = vec![
        cancel(ui),
        ui.button("Discard changes", move |app, _, _| {
            app.close_tab(&discard);
            app.close_pending = None;
        })
        .into_any_element(),
        ui.primary("Save", move |app, _, _| {
            if app.save_tab(&save, None) {
                app.close_tab(&save);
                app.close_pending = None;
            }
        })
        .into_any_element(),
    ];
    ui.modal("Save this request?", 460., body, footer)
}

fn rename(ui: &mut Ui) -> AnyElement {
    let new = ui
        .app
        .view
        .modal
        .as_ref()
        .is_none_or(|(title, _)| title != "Rename");
    if new {
        ui.app.view.focus = Some(ui.id("New name"));
    }
    let name = Lens::new(|app| app.rename.as_mut().map(|rename| &mut rename.3));
    // Applied outside `edit`: a renamed request is saved at once and stays unmodified.
    let input = ui.input_then("New name", "", name, |app, _, _| app.apply_rename());
    let ready = ui
        .app
        .rename
        .as_ref()
        .is_some_and(|rename| !rename.3.trim().is_empty());
    let apply = gpui_kit::component::Sizable::small(
        gpui_kit::component::button::Button::new(ui.element_id("Rename"))
            .label("Rename")
            .primary(),
    )
    .disabled(!ready)
    .on_click(ui.cx.listener(|app, _, _, cx| {
        app.apply_rename();
        cx.notify();
    }));
    let footer = vec![cancel(ui), apply.into_any_element()];
    ui.modal(
        "Rename",
        420.,
        col().child(ui.labelled("Name", input)),
        footer,
    )
}

fn settings(ui: &mut Ui) -> AnyElement {
    let folder = ui.app.edit.clone().and_then(|(_, folder)| folder);
    let draft = Lens::new(|app| app.edit_draft.as_mut());
    macro_rules! part {
        ($field:ident) => {{
            let folder = folder.clone();
            draft.and_then(move |c: &mut Collection| match &folder {
                Some(id) => c.folder_mut(id).map(|f| &mut f.$field),
                None => Some(&mut c.$field),
            })
        }};
    }
    let name = ui.text_field("Name", "", part!(name));
    let about = ui.area("About", "What belongs here", 2, part!(description));
    let variables = variable_map(ui, part!(variables));
    let auth = ui.scoped("auth", |ui| auth_editor::view(ui, part!(auth), false));
    let before = ui.code("Pre-request script", "javascript", 100., part!(pre_script));
    let after = ui.code(
        "Post-response script",
        "javascript",
        100.,
        part!(post_script),
    );
    let body = col()
        .child(name)
        .child(ui.labelled("Description", about))
        .child(
            col()
                .gap_2()
                .child(ui.heading("Variables"))
                .child(variables),
        )
        .child(
            col()
                .gap_2()
                .child(ui.heading("Authentication"))
                .child(auth),
        )
        .child(
            col()
                .gap_2()
                .child(ui.heading("Scripts"))
                .child(ui.hint("Run around every request in here."))
                .child(ui.labelled("Before the request", before))
                .child(ui.labelled("After the response", after)),
        );
    let footer = vec![
        cancel(ui),
        ui.primary("Save", |app, _, _| {
            if let Some(c) = app.edit_draft.clone() {
                if app.commit_collection(c) {
                    app.edit = None;
                }
            }
        })
        .into_any_element(),
    ];
    let title = if folder.is_some() {
        "Folder settings"
    } else {
        "Collection settings"
    };
    ui.modal(title, 680., body, footer)
}
type VariableMap = std::collections::HashMap<String, String>;
fn variable_map(ui: &mut Ui, vars: Lens<VariableMap>) -> AnyElement {
    let mut names: Vec<_> = vars
        .get(ui.app)
        .map_or(vec![], |vars| vars.keys().cloned().collect());
    names.sort();
    let mut table = col().gap_1();
    for (index, name) in names.iter().enumerate() {
        let line = ui.scoped(format!("variable/{index}"), |ui| {
            let (read, write, remove) = (vars.clone(), vars.clone(), vars.clone());
            let (of, to, gone) = (name.clone(), name.clone(), name.clone());
            let value = ui.input(
                "Variable value",
                "Value",
                Bind::new(
                    move |app| read.get(app).and_then(|vars| vars.get(&of).cloned()),
                    move |app, text| {
                        if let Some(value) = write.get(app).and_then(|vars| vars.get_mut(&to)) {
                            *value = text.into();
                        }
                    },
                ),
            );
            let key = ui.mono(name.clone()).w(px(200.)).truncate();
            row()
                .gap_2()
                .child(key)
                .child(div().flex_1().child(value))
                .child(
                    ui.icon_button(IconName::Close, "Remove variable", move |app, _, _| {
                        if let Some(vars) = remove.get(app) {
                            vars.remove(&gone);
                        }
                    }),
                )
        });
        table = table.child(line);
    }
    let draft = ui.id("new-variable");
    ui.app.view.drafts.entry(draft.clone()).or_default();
    let add: std::rc::Rc<dyn Fn(&mut RustApiApp)> = {
        let draft = draft.clone();
        std::rc::Rc::new(move |app| {
            let name = app
                .view
                .drafts
                .get(&draft)
                .map_or("", |name| name.trim())
                .to_owned();
            if name.is_empty() {
                return;
            }
            if let Some(vars) = vars.get(app) {
                vars.entry(name).or_default();
            }
            app.view.drafts.insert(draft.clone(), String::new());
        })
    };
    let enter = add.clone();
    let name = ui.input_then(
        "New variable name",
        "New variable name",
        Lens::new(move |app| app.view.drafts.get_mut(&draft)),
        move |app, _, _| enter(app),
    );
    table
        .child(
            row().gap_2().child(div().w(px(200.)).child(name)).child(
                ui.button("Add variable", move |app, _, _| add(app))
                    .icon(IconName::Plus),
            ),
        )
        .into_any_element()
}

fn move_item(ui: &mut Ui) -> AnyElement {
    let folder = ui.app.moving_folder;
    let place = destination(
        ui,
        None,
        "Top of the collection",
        lens!(move_collection),
        lens!(move_folder),
    );
    let name = ui.app.move_request.as_ref().and_then(|(cid, id)| {
        let c = ui.app.collections.iter().find(|c| &c.id == cid)?;
        if folder {
            find_folder_name(&c.folders, id).map(String::from)
        } else {
            c.request(id).map(|r| r.name.clone())
        }
    });
    let body = col()
        .children(name.map(|name| Label::new(format!("Move \u{201c}{name}\u{201d} to:"))))
        .child(place);
    let ready = ui.app.move_collection.is_some();
    let footer = vec![
        cancel(ui),
        ui.primary("Move", |app, _, _| {
            if let (Some((cid, id)), Some(target)) =
                (app.move_request.clone(), app.move_collection.clone())
            {
                app.move_to(&cid, &id, &target, app.move_folder.clone(), None);
            }
        })
        .disabled(!ready)
        .into_any_element(),
    ];
    let title = if folder {
        "Move folder"
    } else {
        "Move request"
    };
    ui.modal(title, 480., body, footer)
}

fn import(ui: &mut Ui) -> AnyElement {
    let known = |app: &RustApiApp, id: &String| app.collections.iter().any(|c| &c.id == id);
    if ui
        .app
        .import_collection
        .as_ref()
        .is_some_and(|id| !known(ui.app, id))
    {
        ui.app.import_collection = None;
        ui.app.import_folder = None;
    }
    let command = ui.code("cURL command", "bash", 120., lens!(import_text));
    let place = destination(
        ui,
        Some("A new collection"),
        "Top of the collection",
        lens!(import_collection),
        lens!(import_folder),
    );
    let ready = !ui.app.import_text.trim().is_empty();
    let body = col()
        .child(ui.heading("From a file"))
        .child(ui.hint(
            "Collections, environments and OpenAPI files. A copy is made; the original is not changed.",
        ))
        .child(
            row()
                .gap_2()
                .child(
                    ui.button("Choose a file", |app, window, cx| app.choose_import(window, cx))
                        .icon(IconName::File),
                )
                .child(
                    ui.button("Choose a v3 collection folder", |app, window, cx| {
                        super::files::folder("Import a v3 collection folder").then(
                            app,
                            window,
                            cx,
                            |app, path, _, _| app.import(rustapi::import::path(&path)),
                        );
                    })
                    .icon(IconName::Folder),
                ),
        )
        .child(div().pt_2().child(ui.heading("From a cURL command")))
        .child(command)
        .child(place)
        .child(
            row().child(
                ui.primary("Import cURL", |app, _, _| app.import_curl_command())
                    .disabled(!ready),
            ),
        );
    let footer = vec![ui
        .button("Close", |app, _, cx| app.dismiss(cx))
        .into_any_element()];
    ui.modal("Import", 620., body, footer)
}

fn code(ui: &mut Ui) -> AnyElement {
    let language = ui.select(
        "Language",
        options(CodeGenLanguage::all(), |language| language.as_str().into()),
        lens!(code_language),
    );
    let include = ui.check("Include credentials", lens!(include_secrets));
    let text = ui.app.generated_code();
    let copy = text.clone();
    let viewer = ui.viewer("Generated code", "bash", 340., text);
    let body = col()
        .child(row().gap_4().child(language).child(include))
        .child(viewer);
    let footer = vec![
        ui.button("Close", |app, _, cx| app.dismiss(cx))
            .into_any_element(),
        ui.primary("Copy code", move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
        })
        .icon(IconName::Copy)
        .into_any_element(),
    ];
    ui.modal("Generate code", 760., body, footer)
}
impl RustApiApp {
    /// The active request as source code, without credentials unless asked for.
    pub(crate) fn generated_code(&self) -> String {
        let Some(tab) = self.tab_manager.active_tab() else {
            return String::new();
        };
        let request = self.contextual_request(tab);
        let resolved = match self
            .variables_for_request(&request)
            .resolve_request(&request)
        {
            Ok(request) => request,
            Err(error) => return error.to_string(),
        };
        if self.include_secrets {
            return crate::http::generate_code(&resolved, self.code_language, None);
        }
        let mut code = crate::http::generate_code(
            &rustapi::secrets::redact_request(&resolved),
            self.code_language,
            None,
        );
        for value in self.secrets.values().chain(self.session_secrets.values()) {
            if !value.is_empty() {
                code = code.replace(value, "[redacted]");
            }
        }
        code
    }
}
