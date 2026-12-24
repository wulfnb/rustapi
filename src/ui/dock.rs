//! The panel along the bottom that explains what happened: the console, and the variables
//! and headers the active request would be sent with.
use super::{kit::*, theme::colour};
use crate::models::Environment;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        label::Label,
        Selectable, Sizable,
    },
    div,
    prelude::*,
    px, AnyElement, ClipboardItem,
};
use rustapi::variables::Variables;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    Console,
    Inspector,
}

pub fn status_bar(ui: &Ui) -> AnyElement {
    let p = ui.palette();
    let toggle = |dock: Dock, label: &'static str, icon: IconName| -> Button {
        let open = ui.app.dock == Some(dock);
        ui.button(label, move |app, _, _| {
            app.dock = (!open).then_some(dock);
            app.reveal_inspector = false;
        })
        .icon(icon)
        .ghost()
        .xsmall()
        .selected(open)
    };
    let key = |name: &str| {
        if cfg!(target_os = "macos") {
            format!("⌘{name}")
        } else {
            format!("Ctrl+{name}")
        }
    };
    row()
        .flex_none()
        .h(px(28.))
        .px_2()
        .gap_1()
        .border_t_1()
        .border_color(colour(p.line))
        .bg(colour(p.panel))
        .child(toggle(Dock::Console, "Console", IconName::SquareTerminal))
        .child(toggle(
            Dock::Inspector,
            "Variables in use",
            IconName::Inspector,
        ))
        .child(div().flex_1())
        .child(
            ui.hint(format!(
                "{} send     {} save     {} new request     {} import",
                key("Enter"),
                key("S"),
                key("T"),
                key("O")
            ))
            .text_size(px(11.)),
        )
        .into_any_element()
}

pub fn view(ui: &mut Ui) -> Option<AnyElement> {
    let dock = ui.app.dock?;
    let p = ui.palette();
    let content = ui.scoped("dock", |ui| match dock {
        Dock::Console => console(ui),
        Dock::Inspector => inspector(ui),
    });
    Some(
        div()
            .flex_none()
            .h(px(260.))
            .border_t_1()
            .border_color(colour(p.line))
            .bg(colour(p.canvas))
            .child(content)
            .into_any_element(),
    )
}
fn frame(ui: &Ui, title: &str, tools: gpui_kit::Div, content: gpui_kit::Div) -> AnyElement {
    let p = ui.palette();
    col()
        .size_full()
        .child(
            row()
                .flex_none()
                .h(px(36.))
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(colour(p.line))
                .child(ui.heading(title.to_owned()))
                .child(tools.flex_1())
                .child(ui.icon_button(IconName::Close, "Close panel", |app, _, _| {
                    app.dock = None;
                    app.reveal_inspector = false;
                })),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(scroller(ui.element_id("scroll"), content.p_3().gap_1())),
        )
        .into_any_element()
}

fn console(ui: &mut Ui) -> AnyElement {
    let events = ui.app.service.debug.snapshot();
    let filter = ui
        .input("Filter console", "Filter", lens!(debug_filter))
        .cleanable(true);
    let copy = serde_json::json!({ "schema_version": 1, "events": events });
    let tools = row()
        .gap_2()
        .child(ui.hint(format!("{} of 256 events kept", events.len())))
        .child(div().flex_1())
        .child(div().w(px(200.)).child(filter))
        .child(
            ui.icon_button(IconName::Copy, "Copy redacted events", move |_, _, cx| {
                let text = serde_json::to_string_pretty(&copy).unwrap_or_default();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }),
        )
        .child(ui.button("Clear console", |app, _, _| app.service.debug.clear()));
    let wanted = ui.app.debug_filter.to_lowercase();
    let mut list = col().child(ui.hint(
        "Kept in memory for this session. Paths, query values, headers and bodies are left out. Look through script output before sharing it.",
    ));
    if events.is_empty() {
        list = list.child(ui.empty(
            "Nothing logged yet",
            "Send a request or run a script to see what it does here.",
            None,
        ));
    }
    for (index, event) in events.iter().enumerate() {
        let text = serde_json::to_string(event).unwrap_or_default();
        if !wanted.is_empty() && !text.to_lowercase().contains(&wanted) {
            continue;
        }
        let details = serde_json::to_string_pretty(&event.details).unwrap_or_default();
        let section = ui.section(
            &format!("{index}/{}", event.time),
            describe(event),
            false,
            |ui| ui.mono(details).into_any_element(),
        );
        list = list.child(section);
    }
    frame(ui, "Console", tools, list)
}

/// An event in one line: when, and what happened.
fn describe(event: &rustapi::debug::DebugEvent) -> String {
    let time = chrono::DateTime::parse_from_rfc3339(&event.time).map_or_else(
        |_| event.time.clone(),
        |time| {
            time.with_timezone(&chrono::Local)
                .format("%H:%M:%S%.3f")
                .to_string()
        },
    );
    let details = &event.details;
    let text = |key: &str| details[key].as_str().unwrap_or_default();
    let what = match (event.kind.as_str(), text("event")) {
        ("network", "request") => format!("Request {} {}", text("method"), text("url")),
        ("network", "response") => {
            let ms = &details["total_ms"];
            if details["cancelled"] == true {
                format!("Request cancelled after {ms} ms")
            } else if details["error"] == true {
                format!("Request failed after {ms} ms")
            } else {
                format!("Response {} in {ms} ms", details["status"])
            }
        }
        ("script", _) => {
            let words: Vec<_> = details["args"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|arg| arg.as_str().map_or_else(|| arg.to_string(), String::from))
                .collect();
            format!("Script {}: {}", event.level, words.join(" "))
        }
        (kind, "") => format!("{kind} {}", event.level),
        (kind, name) => format!("{kind}: {name}"),
    };
    let what = what.replace(['\n', '\r'], " ");
    format!("{time}  {}", rustapi::utils::truncate_str(&what, 160))
}

/// One variable as the active request sees it.
pub struct Inspected {
    pub name: String,
    pub scope: String,
    pub raw: String,
    pub resolved: Result<String, String>,
}
/// Lists every variable in scope, the scope that wins, and its value. Values that are secret,
/// or lead to a secret, stay masked unless `reveal` is set.
pub fn inspect_variables(
    variables: &Variables,
    mut origins: BTreeMap<String, (String, bool)>,
    environment: Option<&Environment>,
    reveal: bool,
) -> Vec<Inspected> {
    for key in variables.global.keys() {
        origins
            .entry(key.clone())
            .or_insert(("Global".into(), false));
    }
    if let Some(environment) = environment {
        for row in environment.variables.iter().filter(|row| row.enabled) {
            origins.insert(
                row.key.clone(),
                (
                    format!("Environment: {}", environment.name),
                    row.value_type.eq_ignore_ascii_case("secret"),
                ),
            );
        }
    }
    for key in variables.local_overrides.keys() {
        origins.insert(key.clone(), ("Environment (local override)".into(), false));
    }
    for (scope, values) in [("Iteration", &variables.data), ("Local", &variables.local)] {
        for key in values.keys() {
            origins.insert(key.clone(), (scope.into(), false));
        }
    }
    for key in variables.secrets.keys() {
        origins.insert(format!("vault:{key}"), ("Vault".into(), true));
    }
    let merged = variables.merged();
    let mut secret: BTreeSet<String> = origins
        .iter()
        .filter(|(key, (_, typed))| *typed || rustapi::secrets::sensitive(key))
        .map(|(key, _)| key.clone())
        .collect();
    secret.extend(
        merged
            .keys()
            .filter(|key| rustapi::secrets::sensitive(key))
            .cloned(),
    );
    // A value that refers to a secret is secret too, however long the chain.
    for _ in 0..16 {
        let next: Vec<_> = merged
            .iter()
            .filter(|(_, value)| {
                super::autocomplete::extract_variables(value)
                    .iter()
                    .any(|name| secret.contains(name))
            })
            .map(|(key, _)| key.clone())
            .collect();
        let size = secret.len();
        secret.extend(next);
        if size == secret.len() {
            break;
        }
    }
    merged
        .iter()
        .map(|(key, value)| {
            let masked = !reveal && (secret.contains(key) || value.contains("{{vault:"));
            let show = |text: String| if masked { "[masked]".into() } else { text };
            Inspected {
                name: key.clone(),
                scope: origins
                    .get(key)
                    .map_or("Collection or folder", |(origin, _)| origin)
                    .into(),
                raw: show(value.clone()),
                resolved: variables
                    .resolve(value)
                    .map(show)
                    .map_err(|error| error.to_string()),
            }
        })
        .collect()
}

fn inspector(ui: &mut Ui) -> AnyElement {
    let reveal = ui.check(
        "Reveal values, including credentials",
        lens!(reveal_inspector),
    );
    let tools = row().justify_end().child(reveal);
    let Some(tab) = ui.app.tab_manager.active_tab() else {
        let content = col().child(ui.empty(
            "No request open",
            "Open a request to see the variables and headers it would be sent with.",
            None,
        ));
        return frame(ui, "Variables in use", tools, content);
    };
    let app = &*ui.app;
    let request = app.contextual_request(tab);
    let variables = app.variables_for_request(&request);
    let origins = tab
        .collection_id
        .as_ref()
        .and_then(|id| app.collections.iter().find(|c| &c.id == id))
        .map(|c| c.variable_origins(&tab.request.id))
        .unwrap_or_default();
    let reveal = app.reveal_inspector;
    let p = ui.palette();
    let line = || {
        row()
            .items_start()
            .gap_3()
            .py_1()
            .border_b_1()
            .border_color(colour(p.line))
    };
    let cell = |width: f32, content: Label| {
        div()
            .w(px(width))
            .flex_none()
            .overflow_hidden()
            .child(content)
    };
    let found = inspect_variables(&variables, origins, app.environment(), reveal);
    let mut table = col();
    if found.is_empty() {
        table = table.child(ui.hint("No variables are in scope for this request."));
    } else {
        table = table.child(
            line()
                .child(cell(170., ui.hint("Variable")))
                .child(cell(200., ui.hint("Comes from")))
                .child(cell(220., ui.hint("Value as written")))
                .child(ui.hint("Value when sent")),
        );
    }
    for item in found {
        table = table.child(
            line()
                .child(cell(170., ui.mono(item.name)))
                .child(cell(200., Label::new(item.scope)))
                .child(cell(220., ui.mono(item.raw)))
                .child(div().flex_1().min_w_0().child(match item.resolved {
                    Ok(value) => ui.mono(value),
                    Err(error) => ui.error(error),
                })),
        );
    }
    let mut headers = col();
    match variables
        .resolve_request(&request)
        .and_then(|request| rustapi::http::effective_headers(&request))
    {
        Ok(list) => {
            for (key, value) in list {
                // Masked whatever the name, since custom headers carry credentials too.
                let value = if reveal { value } else { "[masked]".into() };
                headers = headers.child(
                    line()
                        .child(cell(170., ui.mono(key.to_string())))
                        .child(div().flex_1().min_w_0().child(ui.mono(value))),
                );
            }
        }
        Err(error) => headers = headers.child(ui.error(error.to_string())),
    }
    let content = col()
        .child(table)
        .child(div().pt_3().child(ui.heading("Headers that would be sent")))
        .child(headers)
        .child(ui.hint(
            "A narrower scope wins over a broader one. Cookies, Host and Content-Length are added while sending.",
        ));
    frame(ui, "Variables in use", tools, content)
}
