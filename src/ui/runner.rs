//! Runs a whole collection or folder and reports what passed.
use super::{kit::*, theme::colour};
use gpui_kit::{
    assets::IconName,
    component::{label::Label, Icon},
    div,
    prelude::*,
    px, AnyElement,
};
use rustapi::runner::{RunEntry, RunReport};

pub fn page(ui: &mut Ui) -> AnyElement {
    if ui.app.collections.is_empty() {
        let action = ui
            .button("Import a collection", |app, _, _| app.open_import())
            .into_any_element();
        return ui
            .empty(
                "Nothing to run yet",
                "Save some requests in a collection, then run them all in order from here.",
                Some(action),
            )
            .into_any_element();
    }
    let place = super::dialogs::destination(
        ui,
        None,
        "The whole collection",
        lens!(run_collection),
        lens!(run_folder),
    );
    let iterations = ui.number("Iterations", 0..=100_000, lens!(run_options.iterations));
    let delay = ui.number(
        "Delay between requests (ms)",
        0..=60_000,
        lens!(run_options.delay_ms),
    );
    let stop = ui.check(
        "Stop at the first failure",
        lens!(run_options.stop_on_failure),
    );
    let data = ui.input(
        "Data file",
        "CSV or JSON, one row per iteration",
        lens!(data_path),
    );
    let environment = ui
        .app
        .environment()
        .map_or("no environment".to_owned(), |e| e.name.clone());
    let button = match &ui.app.run_cancel {
        Some(cancel) => {
            let cancel = cancel.clone();
            ui.button("Cancel run", move |_, _, _| cancel.cancel())
                .icon(IconName::Close)
        }
        None => ui
            .primary("Run", |app, _, _| app.start_run())
            .icon(IconName::Play),
    };
    let running = ui.app.run_cancel.is_some();
    let form = col()
        .gap_3()
        .child(place)
        .child(
            row()
                .gap_4()
                .child(ui.labelled("Iterations (0 runs once per data row)", iterations))
                .child(ui.labelled("Delay between requests (ms)", delay)),
        )
        .child(
            ui.labelled(
                "Data file",
                row()
                    .gap_2()
                    .child(div().flex_1().child(data))
                    .child(ui.button("Choose", |app, window, cx| {
                        super::files::open("Choose iteration data")
                            .filter("Data", &["csv", "json"])
                            .then(app, window, cx, |app, path, _, _| {
                                app.data_path = path.to_string_lossy().into();
                            });
                    })),
            ),
        )
        .child(stop)
        .child(
            row()
                .gap_3()
                .child(button)
                .child(ui.hint(format!("Uses the saved requests, with {environment}."))),
        );
    let report = ui.app.report.take();
    let results = report.as_ref().map(|report| results(ui, report, running));
    if ui.app.report.is_none() {
        ui.app.report = report;
    }
    let content = col()
        .max_w(px(820.))
        .child(ui.heading("Run a collection"))
        .child(form)
        .children(results);
    ui.page("runner", content)
}

fn results(ui: &mut Ui, report: &RunReport, running: bool) -> AnyElement {
    let p = ui.palette();
    let passed = report.entries.iter().filter(|entry| entry.passed()).count();
    let total = report.entries.len();
    let (title, tint) = if running {
        ("Running", p.info)
    } else if report.cancelled {
        ("Cancelled", p.warn)
    } else if report.passed() {
        ("Passed", p.ok)
    } else {
        ("Failed", p.danger)
    };
    let json = serde_json::to_vec_pretty(report).unwrap_or_default();
    let junit = report.junit().into_bytes();
    let export = |label: &'static str, name: &'static str, bytes: Vec<u8>| {
        ui.button(label, move |app, window, cx| {
            let bytes = bytes.clone();
            super::files::save("Export the run report")
                .named(name)
                .then(app, window, cx, move |app, path, _, _| {
                    app.result(rustapi::workspace::atomic_write(&path, &bytes));
                });
        })
    };
    let summary = row()
        .gap_3()
        .child(ui.heading(title).text_color(colour(tint)))
        .child(ui.hint(format!("{passed} of {total} requests passed")))
        .child(div().flex_1())
        .child(export("Export JSON", "report.json", json))
        .child(export("Export JUnit", "report.xml", junit));
    let mut list = col();
    for (index, entry) in report.entries.iter().enumerate() {
        let item = run_entry(ui, index, entry);
        list = list.child(item);
    }
    col()
        .pt_3()
        .gap_2()
        .child(summary)
        .child(list)
        .into_any_element()
}
fn run_entry(ui: &mut Ui, index: usize, entry: &RunEntry) -> AnyElement {
    let p = ui.palette();
    let passed = entry.passed();
    let (icon, tint, word) = if passed {
        (IconName::CircleCheck, p.ok, "Passed")
    } else {
        (IconName::CircleX, p.danger, "Failed")
    };
    let title = format!(
        "{word}: {}, iteration {}, {} ms",
        entry.name, entry.iteration, entry.time_ms
    );
    let section = ui.section(&format!("entry/{index}"), title, !passed, |ui| {
        col()
            .gap_1()
            .child(Label::new(if entry.skipped {
                "Skipped by its script".to_owned()
            } else {
                format!("HTTP {}", entry.status)
            }))
            .children(entry.error.clone().map(|error| ui.error(error)))
            .children(entry.tests.iter().map(|test| {
                Label::new(format!(
                    "{}: {}",
                    if test.passed { "Passed" } else { "Failed" },
                    test.name
                ))
                .text_color(colour(if test.passed { p.ok } else { p.danger }))
            }))
            .into_any_element()
    });
    row()
        .items_start()
        .gap_1()
        .child(
            div()
                .pt(px(7.))
                .child(Icon::new(icon).size(px(14.)).text_color(colour(tint))),
        )
        .child(section.flex_1())
        .into_any_element()
}
