//! Saved runs with data and a schedule, and load tests built from them.
use super::{files, kit::*};
use crate::storage;
use gpui_kit::{
    component::{label::Label, spinner::Spinner, Sizable},
    div,
    prelude::*,
    px, AnyElement,
};
use rustapi::{
    automation::{self, RunProfile, RunRecord},
    http::{Cancellation, HttpService},
    performance::{LoadProfile, Stage},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
#[cfg(test)]
#[path = "../../tests/unit/automation_ui.rs"]
mod tests;

enum Event {
    Finished(Result<String, String>),
    Message(String),
    SchedulerStopped(Result<(), String>),
}
#[derive(Clone, Default)]
struct Mailbox(Arc<Mutex<std::collections::VecDeque<Event>>>);
impl Mailbox {
    fn send(&self, event: Event) -> Result<(), ()> {
        let mut queue = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if queue.len() >= 64 {
            let index = queue
                .iter()
                .position(|e| matches!(e, Event::Message(_)))
                .unwrap_or(0);
            queue.remove(index);
        }
        queue.push_back(event);
        Ok(())
    }
    fn try_recv(&self) -> Result<Event, ()> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pop_front()
            .ok_or(())
    }
}
pub struct AutomationTools {
    form: RunProfile,
    profiles: Vec<RunProfile>,
    history: Vec<RunRecord>,
    before: String,
    after: String,
    load: LoadProfile,
    result: String,
    sender: Mailbox,
    receiver: Mailbox,
    job: Option<Cancellation>,
    scheduler: Option<Cancellation>,
}
impl Default for AutomationTools {
    fn default() -> Self {
        let sender = Mailbox::default();
        let receiver = sender.clone();
        Self {
            form: RunProfile::default(),
            profiles: vec![],
            history: vec![],
            before: String::new(),
            after: String::new(),
            load: LoadProfile::default(),
            result: String::new(),
            sender,
            receiver,
            job: None,
            scheduler: None,
        }
    }
}
impl Drop for AutomationTools {
    fn drop(&mut self) {
        if let Some(cancel) = &self.job {
            cancel.cancel();
        }
        if let Some(cancel) = &self.scheduler {
            cancel.cancel();
        }
    }
}
impl AutomationTools {
    /// Takes in finished background work. True while there may be something to show.
    pub fn poll(&mut self) -> bool {
        let mut changed = self.job.is_some();
        while let Ok(event) = self.receiver.try_recv() {
            changed = true;
            match event {
                Event::Finished(result) => {
                    self.job = None;
                    self.result = result.unwrap_or_else(|error| error);
                }
                Event::Message(message) => self.result = message,
                Event::SchedulerStopped(result) => {
                    self.scheduler = None;
                    if let Err(error) = result {
                        self.result = error;
                    }
                }
            }
        }
        changed
    }
    /// Runs `work` in the background as the one active job.
    fn start(
        &mut self,
        work: impl FnOnce(&Cancellation) -> anyhow::Result<String> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        let cancel = Cancellation::default();
        self.job = Some(cancel.clone());
        self.result.clear();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = work(&cancel).map_err(|error| error.to_string());
            let _ = sender.send(Event::Finished(result));
        });
    }
    fn run_profile(&mut self, service: Arc<HttpService>, secrets: BTreeMap<String, String>) {
        let (profile, root) = (self.form.clone(), storage::get_app_data_dir());
        self.start(move |cancel| {
            automation::save(&root, &profile)?;
            let record = automation::run(&root, &service, &profile, secrets, cancel)?;
            Ok(serde_json::to_string_pretty(&record)?)
        });
    }
    fn run_load(&mut self, secrets: BTreeMap<String, String>) {
        let (profile, root) = (self.load.clone(), storage::get_app_data_dir());
        self.start(move |cancel| {
            let report = rustapi::performance::run(&root, &profile, secrets, cancel)?;
            Ok(serde_json::to_string_pretty(&report)?)
        });
    }
    fn start_scheduler(&mut self, service: Arc<HttpService>, secrets: BTreeMap<String, String>) {
        if self.scheduler.is_some() {
            return;
        }
        let root = storage::get_app_data_dir();
        let cancel = Cancellation::default();
        self.scheduler = Some(cancel.clone());
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = automation::watch(&root, &service, secrets, &cancel, |record| {
                let message = record.map_or_else(
                    |_| "A scheduled run failed. Check its files and the vault.".into(),
                    |record| {
                        let outcome = if record.report.passed() {
                            "passed"
                        } else {
                            "failed"
                        };
                        format!("Scheduled run {} {outcome}.", record.profile_name)
                    },
                );
                let _ = sender.send(Event::Message(message));
            })
            .map_err(|error| error.to_string());
            let _ = sender.send(Event::SchedulerStopped(result));
        });
    }
    fn report(&mut self, result: anyhow::Result<String>) {
        self.result = result.unwrap_or_else(|error| error.to_string());
    }
}

/// A checkbox that switches an optional setting on with a starting value, or off.
fn optional<T: Clone + 'static>(
    ui: &mut Ui,
    label: &str,
    lens: Lens<Option<T>>,
    start: T,
) -> AnyElement {
    let on = lens.get(ui.app).is_some_and(|value| value.is_some());
    ui.check_with(label, on, move |app, on| {
        if let Some(value) = lens.get(app) {
            *value = on.then(|| start.clone());
        }
    })
    .into_any_element()
}

pub fn runs(ui: &mut Ui) -> AnyElement {
    let form = lens!(api_tools.automation.form);
    let tools = &ui.app.api_tools.automation;
    let (id, name) = (tools.form.id.clone(), tools.form.name.clone());
    let (scheduled, busy) = (tools.scheduler.clone(), tools.job.is_some());
    let mut profiles = vec![(id.clone(), name)];
    profiles.extend(
        tools
            .profiles
            .iter()
            .filter(|profile| profile.id != id)
            .map(|profile| (profile.id.clone(), profile.name.clone())),
    );
    let records: Vec<_> = tools
        .history
        .iter()
        .map(|record| {
            let outcome = if record.report.passed() {
                "passed"
            } else {
                "failed"
            };
            (
                record.id.clone(),
                format!("{}, {} ({outcome})", record.started_at, record.profile_name),
            )
        })
        .collect();
    let (dataset, environment, interval, alert) = (
        tools.form.dataset.is_some(),
        tools.form.environment.is_some(),
        tools.form.interval_seconds.is_some(),
        tools.form.alert_url_env.is_some(),
    );
    let collections: Vec<_> = ui
        .app
        .collections
        .iter()
        .filter_map(|c| Some((super::flow_editor::workspace_path(c).ok()?, c.name.clone())))
        .collect();

    let profile = ui.choose("Saved profile", &id, profiles, |app, id| {
        let tools = &mut app.api_tools.automation;
        if let Some(profile) = tools.profiles.iter().find(|profile| profile.id == id) {
            tools.form = profile.clone();
        }
    });
    let name = ui.text_field("Profile name", "", lens!(form, name));
    let collection = ui.select("Run collection", collections, lens!(form, collection));
    let iterations = ui.number(
        "Profile iterations",
        0..=10_000,
        lens!(form, options.iterations),
    );
    let delay = ui.number(
        "Profile delay (ms)",
        0..=60_000,
        lens!(form, options.delay_ms),
    );
    let stop = ui.check(
        "Stop at the first failed check",
        lens!(form, options.stop_on_failure),
    );
    let mut content = col()
        .gap_3()
        .child(ui.hint(
            "A profile remembers what to run and how. Files are named relative to this workspace; write {{vault:name}} for credentials.",
        ))
        .child(
            row()
                .gap_2()
                .items_end()
                .child(ui.labelled("Saved profile", row().child(profile)))
                .child(ui.button("Load saved profiles", |app, _, _| {
                    match automation::profiles(&storage::get_app_data_dir()) {
                        Ok(profiles) => app.api_tools.automation.profiles = profiles,
                        Err(error) => app.api_tools.automation.report(Err(error)),
                    }
                }))
                .child(ui.button("New profile", |app, _, _| {
                    app.api_tools.automation.form = RunProfile::default();
                })),
        )
        .child(name)
        .child(ui.labelled("Collection", row().child(collection)))
        .child(
            row()
                .gap_4()
                .child(ui.labelled("Iterations (0 runs once per data row)", iterations))
                .child(ui.labelled("Delay between requests (ms)", delay)),
        )
        .child(stop);

    let check = optional(
        ui,
        "Use an environment file",
        lens!(form, environment),
        String::new(),
    );
    content = content.child(check);
    if environment {
        let path = ui.input(
            "Environment file",
            "environments/staging.json",
            lens!(form, environment).and_then(Option::as_mut),
        );
        content = content.child(path);
    }
    let check = optional(ui, "Use a data set", lens!(form, dataset), String::new());
    content = content.child(row().gap_3().child(check).child(ui.button(
        "Import CSV or JSON",
        |app, window, cx| {
            files::open("Import a data set")
                .filter("Data", &["csv", "json"])
                .then(app, window, cx, |app, source, _, _| {
                    let name = source
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("dataset.json")
                        .to_owned();
                    let root = storage::get_app_data_dir();
                    let tools = &mut app.api_tools.automation;
                    match automation::import_dataset(&root, &source, &name) {
                        Ok(_) => tools.form.dataset = Some(format!("datasets/{name}")),
                        Err(error) => tools.report(Err(error)),
                    }
                });
        },
    )));
    if dataset {
        let path = ui.input(
            "Data set file",
            "datasets/users.csv",
            lens!(form, dataset).and_then(Option::as_mut),
        );
        content = content.child(path);
    }
    let check = optional(
        ui,
        "Repeat while the scheduler runs",
        lens!(form, interval_seconds),
        3600,
    );
    content = content.child(check);
    if interval {
        let seconds = ui.number(
            "Repeat every (seconds)",
            60..=2_592_000,
            lens!(form, interval_seconds).and_then(Option::as_mut),
        );
        content = content.child(ui.labelled("Repeat every (seconds)", seconds));
    }
    let check = optional(
        ui,
        "Call a webhook when it fails",
        lens!(form, alert_url_env),
        "RUSTAPI_ALERT_URL".to_owned(),
    );
    content = content.child(check);
    if alert {
        let variable = ui.text_field(
            "Environment variable that holds the webhook URL",
            "RUSTAPI_ALERT_URL",
            lens!(form, alert_url_env).and_then(Option::as_mut),
        );
        content = content.child(variable);
    }

    let scheduler = match scheduled.clone() {
        Some(cancel) => ui.button("Stop scheduler", move |_, _, _| cancel.cancel()),
        None => ui.button("Start scheduler", |app, _, _| {
            let (service, secrets) = (app.service.clone(), app.execution_secrets());
            app.api_tools.automation.start_scheduler(service, secrets);
        }),
    };
    let before = ui.select(
        "Earlier run",
        records.clone(),
        lens!(api_tools.automation.before),
    );
    let after = ui.select(
        "Later run",
        records.clone(),
        lens!(api_tools.automation.after),
    );
    content
        .child(
            row()
                .gap_2()
                .flex_wrap()
                .child(enabled(
                    ui.primary("Run profile", |app, _, _| {
                        let (service, secrets) = (app.service.clone(), app.execution_secrets());
                        app.api_tools.automation.run_profile(service, secrets);
                    }),
                    !busy,
                ))
                .child(ui.button("Save profile", |app, _, _| {
                    let tools = &mut app.api_tools.automation;
                    let saved = automation::save(&storage::get_app_data_dir(), &tools.form);
                    tools.report(saved.map(|path| format!("Profile saved: {}", path.display())));
                }))
                .child(scheduler),
        )
        .children(scheduled.map(|_| {
            ui.hint("The scheduler is running, one profile at a time. It stops when you quit.")
        }))
        .child(div().pt_2().child(ui.heading("Compare two runs")))
        .child(
            row()
                .gap_2()
                .flex_wrap()
                .child(ui.button("Load run history", |app, _, _| {
                    let tools = &mut app.api_tools.automation;
                    match automation::history(&storage::get_app_data_dir()) {
                        Ok(history) => tools.history = history,
                        Err(error) => tools.report(Err(error)),
                    }
                }))
                .children((!records.is_empty()).then(|| {
                    row().gap_2().child(before).child(after).child(ui.button(
                        "Compare runs",
                        |app, _, _| {
                            let tools = &mut app.api_tools.automation;
                            let find = |id: &str| tools.history.iter().find(|r| r.id == id);
                            if let (Some(before), Some(after)) =
                                (find(&tools.before), find(&tools.after))
                            {
                                let changes = automation::compare(before, after);
                                tools.result =
                                    serde_json::to_string_pretty(&changes).unwrap_or_default();
                            }
                        },
                    ))
                })),
        )
        .into_any_element()
}

pub fn load(ui: &mut Ui) -> AnyElement {
    let load = lens!(api_tools.automation.load);
    let tools = &ui.app.api_tools.automation;
    let (run, stages, busy) = (
        tools.load.run.name.clone(),
        tools.load.stages.len(),
        tools.job.is_some(),
    );
    let p95 = tools.load.max_p95_ms.is_some();
    let numbers = [
        (
            "Users at once",
            ui.number("Users at once", 1..=64, lens!(load, users)),
        ),
        (
            "Duration (seconds)",
            ui.number(
                "Duration (seconds)",
                1..=3600,
                lens!(load, duration_seconds),
            ),
        ),
        (
            "Ramp up (seconds)",
            ui.number("Ramp up (seconds)", 0..=3600, lens!(load, ramp_seconds)),
        ),
        (
            "Pause between requests (ms)",
            ui.number(
                "Pause between requests (ms)",
                0..=60_000,
                lens!(load, pacing_ms),
            ),
        ),
        (
            "Most requests",
            ui.number("Most requests", 1..=100_000, lens!(load, max_requests)),
        ),
        (
            "Most failures (0 to 1)",
            ui.number(
                "Most failures (0 to 1)",
                0.0..=1.0,
                lens!(load, max_error_rate),
            ),
        ),
    ]
    .map(|(label, input)| ui.labelled(label, input).w(px(190.)));
    let limit = optional(
        ui,
        "Limit the 95th percentile time",
        lens!(load, max_p95_ms),
        1000,
    );
    let mut content = col()
        .gap_3()
        .child(
            row()
                .gap_3()
                .child(Label::new(format!("Repeats the profile {run}")))
                .child(ui.button("Use the profile above", |app, _, _| {
                    let tools = &mut app.api_tools.automation;
                    tools.load.run = tools.form.clone();
                })),
        )
        .child(row().gap_3().flex_wrap().children(numbers))
        .child(limit);
    if p95 {
        let ms = ui.number(
            "95th percentile limit (ms)",
            1..=3_600_000,
            lens!(load, max_p95_ms).and_then(Option::as_mut),
        );
        content = content.child(ui.labelled("95th percentile limit (ms)", ms));
    }
    for index in 0..stages {
        let stage = lens!(load, stages).at(index);
        let line = ui.scoped(format!("stage/{index}"), |ui| {
            let users = ui.number("Stage users", 1..=64, lens!(stage, users));
            let seconds = ui.number("Stage seconds", 1..=3600, lens!(stage, duration_seconds));
            row()
                .gap_2()
                .child(Label::new(format!("Stage {}", index + 1)).w(px(70.)))
                .child(users)
                .child(ui.hint("users for"))
                .child(seconds)
                .child(ui.hint("seconds"))
                .child(ui.button("Remove stage", move |app, _, _| {
                    app.api_tools.automation.load.stages.remove(index);
                }))
        });
        content = content.child(line);
    }
    content
        .child(row().child(ui.button("Add stage", |app, _, _| {
            let load = &mut app.api_tools.automation.load;
            load.stages.push(Stage {
                users: load.users,
                duration_seconds: 10,
            });
        })))
        .child(ui.hint(
            "Stages replace the duration and ramp above. Every user keeps separate cookies and tokens.",
        ))
        .child(
            row()
                .gap_2()
                .flex_wrap()
                .child(enabled(
                    ui.primary("Start load test", |app, _, _| {
                        let secrets = app.execution_secrets();
                        app.api_tools.automation.run_load(secrets);
                    }),
                    !busy,
                ))
                .child(ui.button("Open load profile", |app, window, cx| {
                    files::open("Open a load profile").then(app, window, cx, |app, path, _, _| {
                        let tools = &mut app.api_tools.automation;
                        let loaded = rustapi::tools_cli::read(&path, 8 * 1024 * 1024)
                            .and_then(|text| Ok(serde_json::from_str(&text)?));
                        match loaded {
                            Ok(profile) => tools.load = profile,
                            Err(error) => tools.report(Err(error)),
                        }
                    });
                }))
                .child(ui.button("Save load profile", |app, window, cx| {
                    files::save("Save the load profile").json("load").then(
                        app,
                        window,
                        cx,
                        |app, path, _, _| {
                            let tools = &mut app.api_tools.automation;
                            let saved = tools.load.validate().and_then(|()| {
                                let bytes = serde_json::to_vec_pretty(&tools.load)?;
                                rustapi::workspace::atomic_write(&path, &bytes)
                            });
                            tools.report(saved.map(|()| "Load profile saved.".into()));
                        },
                    );
                })),
        )
        .into_any_element()
}

/// The active job and the last outcome of anything above.
pub fn progress(ui: &mut Ui) -> Option<AnyElement> {
    let tools = &ui.app.api_tools.automation;
    let (job, result) = (tools.job.clone(), tools.result.clone());
    if job.is_none() && result.is_empty() {
        return None;
    }
    let running = job.map(|cancel| {
        row()
            .gap_2()
            .child(Spinner::new().small())
            .child(Label::new("Running"))
            .child(ui.button("Cancel job", move |_, _, _| cancel.cancel()))
    });
    let result = (!result.is_empty()).then(|| {
        let viewer = ui.viewer("Run result", "json", 220., result);
        ui.labelled("Run result", viewer)
    });
    Some(
        col()
            .gap_2()
            .children(running)
            .children(result)
            .into_any_element(),
    )
}
