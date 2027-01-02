//! Tables of key/value rows, with descriptions, bulk editing, and header presets.
use super::{autocomplete, kit::*};
use crate::{models::KeyValue, storage};
use gpui_kit::{
    assets::IconName,
    component::{button::ButtonVariants, label::Label, tooltip::Tooltip, Icon},
    div,
    prelude::*,
    px, AnyElement, SharedString,
};

#[derive(Default)]
pub struct PresetEditor {
    presets: storage::HeaderPresets,
    root: Option<std::path::PathBuf>,
    pub name: String,
    pub error: String,
}
#[derive(Clone, Copy, PartialEq)]
pub enum RowKind {
    Plain,
    Headers,
}

/// An editable table. `name` keeps its controls apart from other tables on the page.
pub fn key_values(ui: &mut Ui, name: &str, kind: RowKind, rows: Lens<Vec<KeyValue>>) -> AnyElement {
    ui.scoped(name, |ui| {
        let count = rows.get(ui.app).map_or(0, |rows| rows.len());
        let mut table = col().gap_1();
        if count > 0 {
            table = table.child(
                row()
                    .gap_2()
                    .pl(px(26.))
                    .child(div().w(px(220.)).child(ui.hint("Key")))
                    .child(div().flex_1().child(ui.hint("Value"))),
            );
        }
        for index in 0..count {
            let line = ui.scoped(index.to_string(), |ui| key_value(ui, kind, index, &rows));
            table = table.child(line);
        }
        let (add, bulk_rows) = (rows.clone(), rows);
        let bulk = ui.is_open("bulk", false);
        let actions = row()
            .gap_2()
            .pt_1()
            .child(
                ui.button("Add row", move |app, _, _| {
                    if let Some(rows) = add.get(app) {
                        rows.push(KeyValue::new("", ""));
                    }
                })
                .icon(IconName::Plus),
            )
            .child(
                ui.button("Edit as JSON", |_, _, _| {})
                    .on_click(ui.toggle("bulk", bulk))
                    .ghost(),
            );
        table = table.child(actions);
        if bulk {
            table = table.child(bulk_editor(ui, bulk_rows));
        }
        table.into_any_element()
    })
}
fn key_value(ui: &mut Ui, kind: RowKind, index: usize, rows: &Lens<Vec<KeyValue>>) -> AnyElement {
    let item = rows.at(index);
    let Some(value) = item.get(ui.app).cloned() else {
        return div().into_any_element();
    };
    let on = item.map(|row| &mut row.enabled);
    let enabled = ui.check_with("Use this row", value.enabled, move |app, use_it| {
        if let Some(enabled) = on.get(app) {
            *enabled = use_it;
        }
    });
    let key = ui.input("Key", "Key", lens!(item, key));
    let text = ui.input("Value", "Value", lens!(item, value));
    let used = autocomplete::extract_variables(&value.value);
    let suggestions: Vec<_> = if kind == RowKind::Headers && !value.key.is_empty() {
        autocomplete::suggest_headers(&value.key)
            .into_iter()
            .filter(|name| *name != value.key)
            .take(5)
            .collect()
    } else {
        vec![]
    };
    let described = ui.is_open("description", !value.description.is_empty());
    let remove = rows.clone();
    let mut line = col().gap_1().child(
        row()
            .gap_2()
            .child(
                enabled
                    .label("")
                    .accessibility_label("Use this row")
                    .into_any_element(),
            )
            .child(div().w(px(220.)).flex_none().child(key))
            .child(
                div()
                    .id(ui.element_id("value"))
                    .flex_1()
                    .min_w(px(80.))
                    .child(text)
                    .when(!used.is_empty(), |cell| {
                        let used = SharedString::from(format!("Uses {}", used.join(", ")));
                        cell.tooltip(move |window, cx| Tooltip::new(used.clone()).build(window, cx))
                    }),
            )
            .child(
                ui.icon_button(IconName::FileText, "Row description", |_, _, _| {})
                    .on_click(ui.toggle("description", described)),
            )
            .child(
                ui.icon_button(IconName::Close, "Delete row", move |app, _, _| {
                    if let Some(rows) = remove.get(app) {
                        rows.remove(index);
                    }
                }),
            ),
    );
    if !suggestions.is_empty() && !is_known_header(&value.key) {
        line = line.child(row().pl(px(26.)).gap_1().flex_wrap().children(
            suggestions.into_iter().map(|name| {
                let key = lens!(item, key);
                ui.button(name, move |app, _, _| {
                    if let Some(key) = key.get(app) {
                        *key = name.into();
                    }
                })
                .ghost()
            }),
        ));
    }
    if described {
        let area = ui.area(
            "Description",
            "What this row is for",
            1,
            lens!(item, description),
        );
        line = line.child(div().pl(px(26.)).child(area));
    }
    line.into_any_element()
}
/// True once the key is itself a known header, when suggestions would only distract.
fn is_known_header(key: &str) -> bool {
    autocomplete::STANDARD_HEADERS
        .iter()
        .any(|header| header.eq_ignore_ascii_case(key))
}
fn bulk_editor(ui: &mut Ui, rows: Lens<Vec<KeyValue>>) -> AnyElement {
    let draft = ui.id("bulk-draft");
    let error = ui.id("bulk-error");
    if !ui.app.view.drafts.contains_key(&draft) {
        let text = rows
            .get(ui.app)
            .and_then(|rows| serde_json::to_string_pretty(rows).ok())
            .unwrap_or_default();
        ui.app.view.drafts.insert(draft.clone(), text);
    }
    let text = {
        let draft = draft.clone();
        Lens::new(move |app| app.view.drafts.get_mut(&draft))
    };
    let editor = ui.code("Rows as JSON", "json", 180., text);
    let message = ui.app.view.drafts.get(&error).cloned();
    let (apply, reload) = ((draft.clone(), error.clone(), rows), (draft, error));
    ui.card()
        .child(ui.hint(
            "Keeps the order, disabled rows, repeated keys and descriptions. Nothing changes until you apply, and only if the JSON is valid.",
        ))
        .child(editor)
        .children(message.map(|message| ui.error(message)))
        .child(
            row()
                .gap_2()
                .child(ui.button("Apply rows", move |app, _, _| {
                    let (draft, error, rows) = &apply;
                    let text = app.view.drafts.get(draft).cloned().unwrap_or_default();
                    match storage::parse_bulk_rows(&text) {
                        Ok(value) => {
                            app.view.drafts.remove(error);
                            if let Some(rows) = rows.get(app) {
                                *rows = value;
                            }
                        }
                        Err(problem) => {
                            app.view.drafts.insert(error.clone(), problem.to_string());
                        }
                    }
                }))
                .child(ui.button("Reload from table", move |app, _, _| {
                    app.view.drafts.remove(&reload.0);
                    app.view.drafts.remove(&reload.1);
                })),
        )
        .into_any_element()
}

/// Named sets of headers kept with the workspace, outside version control.
pub fn header_presets(ui: &mut Ui, rows: Lens<Vec<KeyValue>>) -> AnyElement {
    let root = storage::get_app_data_dir();
    if ui.app.view.presets.root.as_ref() != Some(&root) {
        let editor = &mut ui.app.view.presets;
        match storage::HeaderPresets::load(&root) {
            Ok(presets) => editor.presets = presets,
            Err(error) => editor.error = error.to_string(),
        }
        editor.root = Some(root);
    }
    ui.section("presets", "Header presets", false, |ui| {
        let name = ui.input("Preset name", "Preset name", lens!(view.presets.name));
        let source = rows.clone();
        let mut list = col().gap_2().child(
            row()
                .gap_2()
                .child(div().w(px(220.)).child(name))
                .child(ui.button("Save headers as preset", move |app, _, _| {
                    let Some(headers) = source.get(app).cloned() else {
                        return;
                    };
                    let editor = &mut app.view.presets;
                    let mut next = editor.presets.clone();
                    let saved = next
                        .add(&editor.name, &headers)
                        .and_then(|()| next.save(&storage::get_app_data_dir()));
                    match saved {
                        Ok(()) => {
                            editor.presets = next;
                            editor.name.clear();
                            editor.error.clear();
                        }
                        Err(error) => editor.error = error.to_string(),
                    }
                }))
                .child(ui.icon_button(IconName::RefreshCw, "Reload presets", |app, _, _| {
                    app.view.presets.root = None;
                })),
        );
        for (index, preset) in ui.app.view.presets.presets.presets.clone().into_iter().enumerate() {
            let line = ui.scoped(&preset.id, |ui| {
                let (append, replace) = (rows.clone(), rows.clone());
                let (more, all) = (preset.headers.clone(), preset.headers.clone());
                row()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Star)
                            .size(px(13.))
                            .text_color(ui.dim()),
                    )
                    .child(Label::new(preset.name.clone()).w(px(200.)).truncate())
                    .child(ui.button("Append", move |app, _, _| {
                        if let Some(rows) = append.get(app) {
                            rows.extend(more.clone());
                        }
                    }))
                    .child(ui.button("Replace all", move |app, _, _| {
                        if let Some(rows) = replace.get(app) {
                            *rows = all.clone();
                        }
                    }))
                    .child(ui.icon_button(IconName::Close, "Delete preset", move |app, _, _| {
                        let editor = &mut app.view.presets;
                        let mut next = editor.presets.clone();
                        next.presets.remove(index);
                        match next.save(&storage::get_app_data_dir()) {
                            Ok(()) => editor.presets = next,
                            Err(error) => editor.error = error.to_string(),
                        }
                    }))
            });
            list = list.child(line);
        }
        let error = ui.app.view.presets.error.clone();
        list.children((!error.is_empty()).then(|| ui.error(error)))
            .child(ui.hint(
                "Presets stay on this computer in .local/. Credentials must be written as variables such as {{vault:token}}.",
            ))
            .into_any_element()
    })
    .into_any_element()
}
