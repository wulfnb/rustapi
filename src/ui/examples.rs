//! Responses kept with a request, to show others what to expect and to try again.
use super::{
    kit::*,
    rows::{key_values, RowKind},
    shell::active_request,
};
use crate::{app::Action, models::*};
use gpui_kit::{assets::IconName, div, prelude::*, px, AnyElement};

pub fn view(ui: &mut Ui) -> AnyElement {
    let Some(tab) = ui.app.tab_manager.active_tab() else {
        return div().into_any_element();
    };
    let tab_id = tab.id.clone();
    let source = tab
        .collection_id
        .clone()
        .map(|collection| (collection, tab.request.id.clone()));
    let examples = tab.request.examples.clone();
    let can_save = examples.len() < 100
        && tab.response.as_ref().is_some_and(|response| {
            response.error.is_none() && !response.skipped && (100..=599).contains(&response.status)
        });
    let failed = ui
        .app
        .view
        .example_error
        .clone()
        .filter(|(tab, _)| *tab == tab_id)
        .map(|(_, error)| error);
    ui.section(
        "examples",
        format!("Saved examples ({})", examples.len()),
        false,
        |ui| {
            let save = enabled(
                ui.button("Save response as example", |app, _, _| app.save_example()),
                can_save,
            );
            let mut list = col()
                .gap_2()
                .child(row().child(save))
                .children(failed.map(|error| ui.error(error)));
            for (index, example) in examples.iter().enumerate() {
                let item = example_editor(ui, index, example, source.clone());
                list = list.child(item);
            }
            list.child(ui.hint(
                "Known sensitive fields are redacted when an example is saved. Save the request to keep your changes.",
            ))
            .into_any_element()
        },
    )
    .into_any_element()
}

fn example_editor(
    ui: &mut Ui,
    index: usize,
    example: &RequestExample,
    source: Option<(String, String)>,
) -> AnyElement {
    let all = lens!(active_request(), examples);
    let item = all.at(index);
    ui.section(&example.id, example.name.clone(), false, |ui| {
        let request = item.map(|example| example.request.as_mut());
        let name = ui.text_field("Example name", "", lens!(item, name));
        let url = ui.text_field("Saved request URL", "", lens!(request, url));
        let headers = key_values(ui, "headers", RowKind::Headers, lens!(request, headers));
        let body = ui.code("Saved request body", "text", 90., lens!(request, body));
        let status = ui.number("Status", 100..=599, lens!(item, response.status));
        let text = ui.input(
            "Status text",
            "Status text",
            lens!(item, response.status_text),
        );
        let mut response_headers = col().gap_1();
        for line in 0..example.response.headers.len() {
            let row = ui.scoped(format!("response-header/{line}"), |ui| {
                let pair = lens!(item, response.headers).at(line);
                let key = ui.input("Header", "Header", pair.map(|pair| &mut pair.0));
                let value = ui.input("Header value", "Value", pair.map(|pair| &mut pair.1));
                let pairs = lens!(item, response.headers);
                row()
                    .gap_2()
                    .child(div().w(px(220.)).child(key))
                    .child(div().flex_1().child(value))
                    .child(
                        ui.icon_button(IconName::Close, "Remove header", move |app, _, _| {
                            if let Some(pairs) = pairs.get(app) {
                                pairs.remove(line);
                            }
                        }),
                    )
            });
            response_headers = response_headers.child(row);
        }
        let (read, write) = (item.clone(), item.clone());
        let response = ui.code(
            "Response body",
            "json",
            120.,
            Bind::new(
                move |app| read.get(app).map(|example| example.response.body.clone()),
                move |app, text| {
                    if text.len() <= 1024 * 1024 {
                        if let Some(example) = write.get(app) {
                            example.set_text(text.into());
                        }
                    }
                },
            ),
        );
        let try_it = Action::TryExample(Box::new(example.clone()), source);
        let (copy, remove, pairs) = (all.clone(), all, lens!(item, response.headers));
        ui.card()
            .child(
                row()
                    .gap_2()
                    .child(ui.primary("Try", move |app, window, cx| {
                        app.run(try_it.clone(), window, cx);
                    }))
                    .child(ui.button("Duplicate example", move |app, _, _| {
                        if let Some(examples) = copy.get(app).filter(|all| all.len() < 100) {
                            let mut example = examples[index].clone();
                            example.id = uuid::Uuid::new_v4().to_string();
                            example.name.push_str(" (copy)");
                            examples.push(example);
                        }
                    }))
                    .child(ui.button("Delete example", move |app, _, _| {
                        if let Some(examples) = remove.get(app) {
                            examples.remove(index);
                        }
                    })),
            )
            .child(name)
            .child(url)
            .child(ui.labelled("Saved request headers", headers))
            .child(ui.labelled("Saved request body", body))
            .child(ui.labelled("Status", row().gap_2().child(status).child(text)))
            .child(ui.labelled("Response headers", response_headers))
            .child(
                row().child(ui.button("Add response header", move |app, _, _| {
                    if let Some(pairs) = pairs.get(app) {
                        pairs.push(Default::default());
                    }
                })),
            )
            .child(ui.labelled(
                "Response body. Editing replaces saved binary data with text.",
                response,
            ))
            .into_any_element()
    })
    .into_any_element()
}
impl crate::app::RustApiApp {
    fn save_example(&mut self) {
        let Some(tab) = self.tab_manager.active_tab_mut() else {
            return;
        };
        let Some(response) = &tab.response else {
            return;
        };
        let name = format!("{} {}", tab.request.name, response.status);
        match RequestExample::capture(name, &tab.request, response) {
            Ok(example) => {
                let mut redacted = tab.request.clone();
                redacted.examples = vec![example];
                let example = rustapi::secrets::redact_request(&redacted)
                    .examples
                    .remove(0);
                tab.request.examples.push(example);
                self.view.example_error = None;
            }
            Err(error) => self.view.example_error = Some((tab.id.clone(), error.to_string())),
        }
    }
}
