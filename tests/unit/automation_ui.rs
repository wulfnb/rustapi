use super::*;
use crate::{
    app::RustApiApp,
    models::{ApiRequest, Collection},
    test_support::{Harness, Profile},
    ui::{
        files::{Kind, Selections},
        Page,
    },
};
use gpui_kit::TestAppContext;

/// API tools with a saved collection whose one request cannot be sent.
fn open(cx: &TestAppContext, sections: &[&str]) -> Harness {
    let mut collection = Collection::new("Runnable");
    collection.requests.push(ApiRequest::new("No URL"));
    storage::save_collection(&collection, None).unwrap();
    let app = RustApiApp {
        page: Page::ApiTools,
        collections: vec![collection],
        ..Default::default()
    };
    let mut h = Harness::new(cx, app);
    // Make room for the long sections.
    h.click("OpenAPI specification");
    h.click("Documentation from a collection");
    for section in sections {
        h.click(section);
    }
    h
}
fn tools<R>(h: &Harness, read: impl FnOnce(&AutomationTools) -> R) -> R {
    h.read(|app| read(&app.api_tools.automation))
}
const RUNS: &str = "Saved runs, data and schedule";

#[gpui_kit::test]
fn a_profile_is_saved_run_and_compared(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let data = profile.path().join("source.csv");
    std::fs::write(&data, "id\n1\n").unwrap();
    let _files = Selections::new(vec![(Kind::Open, vec![data])]);
    let mut h = open(cx, &[RUNS]);
    h.fill("Profile name", "Nightly");
    h.pick("Run collection: Choose run collection", "Runnable");
    h.click("Import CSV or JSON");
    assert_eq!(h.find("Data set file").value(), Some("datasets/source.csv"));
    h.click("Repeat while the scheduler runs");
    h.fill("Repeat every (seconds)", "5");
    assert_eq!(
        tools(&h, |t| t.form.interval_seconds),
        Some(3600),
        "Below the minimum"
    );
    h.fill("Repeat every (seconds)", "120");
    assert_eq!(tools(&h, |t| t.form.interval_seconds), Some(120));
    h.click("Call a webhook when it fails");
    assert!(h.has("Environment variable that holds the webhook URL"));
    h.click("Use an environment file");
    h.click("Use an environment file");
    assert!(tools(&h, |t| t.form.environment.is_none()));
    h.click("Save profile");
    assert!(tools(&h, |t| t.result.starts_with("Profile saved")));

    h.click("New profile");
    h.click("Load saved profiles");
    let current = tools(&h, |t| t.form.name.clone());
    h.pick(&format!("Saved profile: {current}"), "Nightly");
    assert_eq!(tools(&h, |t| t.form.interval_seconds), Some(120));
    h.click("Run profile");
    h.wait(|app| app.api_tools.automation.job.is_none());
    assert!(h.find("Run result").value().unwrap().contains("Nightly"));

    h.click("Load run history");
    let run = tools(&h, |t| t.history[0].started_at.to_string());
    let run = format!("{run}, Nightly (failed)");
    h.pick("Earlier run: Choose earlier run", &run);
    h.pick("Later run: Choose later run", &run);
    h.click("Compare runs");
    assert!(tools(&h, |t| !t.result.contains("Nightly")));
}

#[gpui_kit::test]
fn the_scheduler_starts_and_stops(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, &[RUNS]);
    h.click("Start scheduler");
    assert!(h.sees("The scheduler is running"));
    h.click("Stop scheduler");
    h.wait(|app| app.api_tools.automation.scheduler.is_none());
    assert!(h.has("Start scheduler"));
}

#[gpui_kit::test]
fn a_load_test_is_set_up_saved_and_run(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let file = profile.path().join("load.json");
    let _files = Selections::new(vec![
        (Kind::Save, vec![file.clone()]),
        (Kind::Open, vec![file]),
    ]);
    let mut h = open(cx, &[RUNS]);
    h.pick("Run collection: Choose run collection", "Runnable");
    h.fill("Profile name", "Smoke");
    h.click("Load test");
    h.click("Use the profile above");
    assert!(h.sees("Repeats the profile Smoke"));
    h.fill("Users at once", "2");
    h.fill("Most requests", "3");
    h.fill("Duration (seconds)", "2");
    h.click("Limit the 95th percentile time");
    h.fill("95th percentile limit (ms)", "250");
    h.click("Add stage");
    h.fill("Stage seconds", "1");
    assert_eq!(tools(&h, |t| t.load.stages[0].duration_seconds), 1);
    h.click("Remove stage");
    h.click("Save load profile");
    assert_eq!(tools(&h, |t| t.result.clone()), "Load profile saved.");
    h.fill("Users at once", "9");
    h.click("Open load profile");
    assert_eq!(
        tools(&h, |t| (t.load.users, t.load.max_p95_ms)),
        (2, Some(250))
    );
    h.click("Start load test");
    assert!(h.has("Cancel job"));
    h.wait(|app| app.api_tools.automation.job.is_none());
    assert!(h.has("Run result") && !h.has("Cancel job"));
}

#[test]
fn waiting_messages_are_limited_but_the_outcome_is_kept() {
    let mut tools = AutomationTools::default();
    for i in 0..100 {
        tools.sender.send(Event::Message(i.to_string())).unwrap();
    }
    let done = Event::Finished(Ok("Done".into()));
    tools.sender.send(done).unwrap();
    assert_eq!(tools.sender.0.lock().unwrap().len(), 64);
    assert!(tools.poll());
    assert_eq!(tools.result, "Done");
}
