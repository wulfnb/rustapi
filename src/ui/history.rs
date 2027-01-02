//! Requests that were sent, newest first.
use super::{kit::*, theme::colour};
use crate::{
    app::{method_tag, Confirm, Removal},
    storage,
};
use gpui_kit::{
    component::label::Label, div, prelude::*, px, AnyElement, FontWeight, Role, TestSupportExt,
};

pub fn page(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let history = storage::load_history();
    let count = history.entries.len();
    let mut content = col().child(row().justify_between().child(ui.heading("History")).child(
        enabled(
            ui.button("Clear history", |app, _, _| {
                app.confirm = Some(Confirm {
                    title: "Clear the history?".into(),
                    message: "This removes the record of every request sent from this workspace."
                        .into(),
                    button: "Clear history",
                    removal: Removal::History,
                });
            }),
            count > 0,
        ),
    ));
    if count == 0 {
        content = content.child(ui.empty(
            "Nothing sent yet",
            "Requests you send are listed here, without bodies and with credentials removed.",
            None,
        ));
        return ui.page("history", content);
    }
    content = content.max_w(px(1000.));
    content = content.child(ui.hint(
        "Pick one to open it as a new request. Bodies are left out and credentials removed, so check it before sending.",
    ));
    let rows = history.entries.iter().enumerate().map(|(index, entry)| {
        let request = entry.request.clone();
        let (status, tint) = match &entry.response {
            Some(response) if response.error.is_none() => {
                (response.status.to_string(), p.status(response.status))
            }
            _ => ("Failed".into(), p.danger),
        };
        let label = format!("{} {}", request.method.as_str(), request.url);
        pressable(
            ui.element_id(format!("history/{index}")),
            label,
            Role::Button,
        )
        .on_click(ui.on(move |app, _, _| {
            app.tab_manager.open_tab(request.clone(), None);
            app.page = super::Page::Requests;
        }))
        .h(px(32.))
        .px_2()
        .gap_3()
        .rounded_none()
        .border_b_1()
        .border_color(colour(p.line))
        .child(
            ui.mono(method_tag(&entry.request.method))
                .w(px(52.))
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .text_size(px(11.))
                .text_color(colour(p.method(&entry.request.method))),
        )
        .child(
            Label::new(status)
                .w(px(52.))
                .flex_none()
                .text_color(colour(tint)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(ui.mono(entry.request.url.clone()).truncate()),
        )
        .child(
            ui.hint(
                entry
                    .timestamp
                    .with_timezone(&chrono::Local)
                    .format("%d %b, %H:%M:%S")
                    .to_string(),
            ),
        )
        .test_support()
    });
    content = content.child(col().children(rows));
    ui.page("history", content)
}
