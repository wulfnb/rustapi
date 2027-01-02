//! What came back.
use super::{kit::*, response_detail as detail, theme::colour};
use crate::{http::format_json, models::ApiResponse};
use gpui_kit::{
    assets::IconName,
    component::{label::Label, spinner::Spinner, Icon},
    div,
    prelude::*,
    px, relative, AnyElement, ClipboardItem, FontWeight, SharedString,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResponseTab {
    #[default]
    Body,
    Headers,
    Tree,
    Raw,
    Preview,
    Timing,
}

pub fn view(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let Some(tab) = ui.app.tab_manager.active_tab() else {
        return div().into_any_element();
    };
    let pending = tab.pending.is_some();
    // Taken out while drawing, so the views can borrow both it and the app.
    let index = ui.app.tab_manager.active_tab_idx.unwrap_or_default();
    let response = ui.app.tab_manager.tabs[index].response.take();
    let content = match &response {
        _ if pending => row()
            .flex_1()
            .justify_center()
            .gap_2()
            .child(Spinner::new())
            .child(ui.hint("Waiting for the response"))
            .into_any_element(),
        Some(response) => answered(ui, response),
        None => {
            let shortcut = if cfg!(target_os = "macos") {
                "⌘ Enter"
            } else {
                "Ctrl+Enter"
            };
            ui.empty(
                "No response yet",
                &format!("Press Send, or {shortcut}, and the answer appears here."),
                None,
            )
            .into_any_element()
        }
    };
    ui.app.tab_manager.tabs[index].response = response;
    col()
        .size_full()
        .bg(colour(p.canvas))
        .child(content)
        .into_any_element()
}

fn answered(ui: &mut Ui, response: &ApiResponse) -> AnyElement {
    let p = ui.palette();
    let tint = colour(p.status(response.status));
    let fact = |label: &'static str, value: String| {
        row()
            .gap_1()
            .child(ui.hint(label))
            .child(Label::new(value).text_size(px(12.)))
    };
    let status = row()
        .px_2()
        .py_0p5()
        .gap_1p5()
        .rounded(px(5.))
        .bg(tint.opacity(0.16))
        .child(div().size(px(7.)).rounded_full().bg(tint))
        .child(
            Label::new(if response.skipped {
                "Not sent".to_owned()
            } else if response.error.is_some() {
                "Failed".to_owned()
            } else {
                format!("{} {}", response.status, response.status_text)
            })
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(tint),
        );
    let summary = row()
        .flex_none()
        .px_3()
        .h(px(36.))
        .gap_3()
        .border_b_1()
        .border_color(colour(p.line))
        .bg(colour(p.panel))
        .child(status)
        .child(fact("Time", format!("{} ms", response.time_ms)))
        .child(fact("Size", format_size(response.size)));
    if response.skipped {
        return col()
            .size_full()
            .child(summary)
            .child(ui.empty(
                "The request was not sent",
                "Its pre-request script asked to skip it.",
                None,
            ))
            .into_any_element();
    }
    if let Some(error) = &response.error {
        return col()
            .size_full()
            .child(summary)
            .child(
                row()
                    .id(ui.element_id("failure"))
                    .items_start()
                    .p_4()
                    .gap_2()
                    .overflow_y_scroll()
                    .child(
                        Icon::new(IconName::CircleX)
                            .size(px(16.))
                            .text_color(colour(p.danger)),
                    )
                    .child(div().flex_1().min_w_0().child(ui.error(error.clone()))),
            )
            .into_any_element();
    }
    let search = ui
        .input(
            "Search response",
            "Find in response",
            lens!(response_search),
        )
        .prefix(
            Icon::new(IconName::Search)
                .size(px(13.))
                .text_color(ui.dim()),
        )
        .cleanable(true);
    let matches = (!ui.app.response_search.is_empty()).then(|| {
        let found = response
            .body
            .matches(ui.app.response_search.as_str())
            .count();
        ui.hint(if found == 1 {
            "1 match".to_owned()
        } else {
            format!("{found} matches")
        })
    });
    let body = response.body.clone();
    let bytes = if response.raw_body.is_empty() {
        response.body.clone().into_bytes()
    } else {
        response.raw_body.clone()
    };
    let bytes = std::rc::Rc::new(bytes);
    let format = ui.check("Format JSON", lens!(format_json));
    let summary = summary
        .child(div().flex_1())
        .children(matches)
        .child(div().w(px(190.)).child(search))
        .child(
            ui.icon_button(IconName::Copy, "Copy response", move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(body.clone()));
            }),
        )
        .child(ui.icon_button(
            IconName::Download,
            "Download response",
            move |app, window, cx| {
                let bytes = bytes.clone();
                super::files::save("Save the response").then(
                    app,
                    window,
                    cx,
                    move |app, path, _, _| {
                        app.result(rustapi::workspace::atomic_write(&path, &bytes));
                    },
                );
            },
        ));
    let current = ui.app.response_tab;
    let tabs = ui.tabs(
        "response-tabs",
        &[
            (ResponseTab::Body, "Body", 0),
            (ResponseTab::Headers, "Headers", response.headers.len()),
            (ResponseTab::Tree, "JSON tree", 0),
            (ResponseTab::Raw, "Raw", 0),
            (ResponseTab::Preview, "Preview", 0),
            (ResponseTab::Timing, "Timing", 0),
        ],
        current,
        |app, tab| app.response_tab = tab,
    );
    let checks = checks(ui, response);
    let bounded = response.size > response.body.len();
    let content = ui.scoped(format!("{current:?}"), |ui| {
        tab_content(ui, response, current)
    });
    col()
        .size_full()
        .child(summary)
        .children(checks)
        .children(bounded.then(|| {
            div().px_3().pt_1().child(
                ui.hint("Showing the start of a large response as text. Download saves all of it."),
            )
        }))
        .child(
            row()
                .flex_none()
                .px_2()
                .pr_3()
                .justify_between()
                .border_b_1()
                .border_color(colour(p.line))
                .child(tabs)
                .children((current == ResponseTab::Body).then_some(format)),
        )
        .child(div().flex_1().min_h_0().child(content))
        .into_any_element()
}

/// How the request's own checks went; failures are shown without having to ask.
fn checks(ui: &mut Ui, response: &ApiResponse) -> Option<AnyElement> {
    if response.tests.is_empty() {
        return None;
    }
    let p = ui.palette();
    let passed = response.tests.iter().filter(|test| test.passed).count();
    let total = response.tests.len();
    let section = ui.section(
        "checks",
        format!("Checks: {passed} of {total} passed"),
        passed < total,
        |ui| {
            col()
                .id(ui.element_id("results"))
                .gap_1()
                .max_h(px(120.))
                .overflow_y_scroll()
                .children(response.tests.iter().map(|test| {
                    let (icon, tint, word) = if test.passed {
                        (IconName::CircleCheck, p.ok, "Passed")
                    } else {
                        (IconName::CircleX, p.danger, "Failed")
                    };
                    row()
                        .gap_2()
                        .child(Icon::new(icon).size(px(14.)).text_color(colour(tint)))
                        .child(Label::new(format!("{word}: {}", test.name)))
                        .child(ui.hint(test.message.clone()))
                }))
                .into_any_element()
        },
    );
    Some(
        div()
            .flex_none()
            .px_3()
            .pt_1()
            .child(section)
            .into_any_element(),
    )
}

fn tab_content(ui: &mut Ui, response: &ApiResponse, tab: ResponseTab) -> AnyElement {
    let scroll =
        |ui: &Ui, content: gpui_kit::Div| scroller(ui.element_id("scroll"), content.p_3().gap_2());
    match tab {
        ResponseTab::Body => {
            let is_json = serde_json::from_str::<serde::de::IgnoredAny>(&response.body).is_ok();
            let mut text = if ui.app.format_json && is_json {
                format_json(&response.body)
            } else {
                response.body.clone()
            };
            let search = &ui.app.response_search;
            if !search.is_empty() {
                text = text
                    .lines()
                    .filter(|line| line.contains(search.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            detail::code(ui, &text, if is_json { "json" } else { "text" })
        }
        ResponseTab::Headers => {
            let p = ui.palette();
            let content = col().children(response.headers.iter().map(|(key, value)| {
                row()
                    .items_start()
                    .py_1()
                    .gap_3()
                    .border_b_1()
                    .border_color(colour(p.line))
                    .child(
                        div()
                            .w(px(220.))
                            .flex_none()
                            .child(Label::new(key.clone()).font_weight(FontWeight::MEDIUM)),
                    )
                    .child(div().flex_1().min_w_0().child(ui.mono(value.clone())))
            }));
            scroll(ui, content.gap_0())
        }
        ResponseTab::Tree => {
            let tree = detail::tree(ui, response);
            scroll(ui, col().child(tree))
        }
        ResponseTab::Raw => {
            let bytes = if response.raw_body.is_empty() {
                response.body.as_bytes()
            } else {
                &response.raw_body
            };
            let hex = ui.viewer("Bytes", "text", 200., detail::response_hex(bytes));
            let text = ui.viewer("Raw text", "text", 200., response.body.clone());
            let content = col()
                .child(ui.labelled("Text as received", text))
                .child(ui.labelled("First 4096 bytes, in hexadecimal", hex));
            scroll(ui, content)
        }
        ResponseTab::Preview => detail::preview(ui, response),
        ResponseTab::Timing => timing(ui, response),
    }
}

fn timing(ui: &Ui, response: &ApiResponse) -> AnyElement {
    let p = ui.palette();
    let total = response.time_ms.max(1) as f32;
    let transfer = response.time_ms.saturating_sub(response.headers_time_ms);
    let bar = |label: &'static str, from: f32, ms: u128, tint: u32| {
        row()
            .gap_3()
            .child(div().w(px(150.)).child(Label::new(label)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h(px(10.))
                    .rounded(px(3.))
                    .bg(colour(p.panel))
                    .child(
                        div()
                            .absolute()
                            .left(relative(from / total))
                            .w(relative((ms as f32 / total).max(0.005)))
                            .h_full()
                            .rounded(px(3.))
                            .bg(colour(tint)),
                    ),
            )
            .child(
                div()
                    .w(px(80.))
                    .child(Label::new(SharedString::from(format!("{ms} ms")))),
            )
    };
    col()
        .p_4()
        .gap_3()
        .max_w(px(720.))
        .child(bar("Until headers", 0., response.headers_time_ms, p.info))
        .child(bar("Body transfer", response.headers_time_ms as f32, transfer, p.ok))
        .child(bar("Total", 0., response.time_ms, p.options))
        .child(ui.hint(
            "Time until headers includes connecting and waiting for the server. It is not split further.",
        ))
        .into_any_element()
}

pub fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
