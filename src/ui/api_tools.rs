//! Work around an API: its specification, documentation, mocks, saved runs and load tests.
use super::kit::*;
use crate::{app::RustApiApp, storage};
use gpui_kit::{component::label::Label, prelude::*, px, AnyElement};
use rustapi::openapi::Specification;
use std::sync::atomic::Ordering;
#[cfg(test)]
#[path = "../../tests/unit/api_tools_ui.rs"]
mod tests;

const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Default)]
pub struct ApiTools {
    collection: String,
    spec: String,
    saved: String,
    source: Option<std::path::PathBuf>,
    result: String,
    mock_config: String,
    mock: Option<rustapi::mocks::MockServer>,
    checkpoint: String,
    pub(super) automation: super::automation_tools::AutomationTools,
}
impl ApiTools {
    pub fn recover() -> Self {
        let root = storage::get_app_data_dir();
        let loaded = (|| -> anyhow::Result<Self> {
            let path = storage::owned_path(&root, &[".local", "specification-draft.json"])?;
            if !path.exists() {
                return Ok(Self::default());
            }
            let text = rustapi::tools_cli::read(&path, 24 * 1024 * 1024)?;
            let draft: serde_json::Value = serde_json::from_str(&text)?;
            Ok(Self {
                spec: draft["text"].as_str().unwrap_or_default().into(),
                saved: draft["saved"].as_str().unwrap_or_default().into(),
                source: draft["source"].as_str().map(std::path::PathBuf::from),
                checkpoint: text,
                ..Default::default()
            })
        })();
        loaded.unwrap_or_else(|error| Self {
            result: format!("Specification draft recovery failed: {error}"),
            ..Default::default()
        })
    }
    /// Keeps an unsaved specification safe from a crash.
    pub fn checkpoint(&mut self) {
        let draft = serde_json::json!({"text":self.spec,"saved":self.saved,"source":self.source})
            .to_string();
        if draft == self.checkpoint {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            anyhow::ensure!(
                draft.len() <= 24 * 1024 * 1024,
                "Specification draft exceeds 24 MiB"
            );
            let path = storage::owned_path(
                &storage::get_app_data_dir(),
                &[".local", "specification-draft.json"],
            )?;
            rustapi::workspace::atomic_write(&path, draft.as_bytes())
        })();
        match result {
            Ok(()) => self.checkpoint = draft,
            Err(error) => self.result = error.to_string(),
        }
    }
    /// Takes in finished background work. True while there may be something to show.
    pub fn poll(&mut self) -> bool {
        self.automation.poll() || self.mock.is_some()
    }
    fn open(&mut self, path: std::path::PathBuf) {
        match rustapi::tools_cli::read(&path, LIMIT) {
            Ok(text) => {
                self.spec.clone_from(&text);
                self.saved = text;
                self.source = Some(path);
                self.result.clear();
            }
            Err(error) => self.result = error.to_string(),
        }
    }
    fn save(&mut self, path: std::path::PathBuf) {
        let unchanged = Some(&path) != self.source.as_ref()
            || std::fs::read_to_string(&path).ok().as_ref() == Some(&self.saved);
        if !unchanged {
            self.result =
                "The file changed on disk. Choose another path, or reopen it before saving.".into();
            return;
        }
        match rustapi::workspace::atomic_write(&path, self.spec.as_bytes()) {
            Ok(()) => {
                self.source = Some(path);
                self.saved.clone_from(&self.spec);
                self.result = "Specification saved.".into();
            }
            Err(error) => self.result = error.to_string(),
        }
    }
    fn compare(&self, path: &std::path::Path) -> anyhow::Result<String> {
        let before = Specification::parse(&self.spec)?;
        let after = Specification::parse(&rustapi::tools_cli::read(path, LIMIT)?)?;
        Ok(serde_json::to_string_pretty(&before.drift(&after)?)?)
    }
}
impl RustApiApp {
    fn tools_collection(&self) -> Option<&crate::models::Collection> {
        self.collections
            .iter()
            .find(|c| c.id == self.api_tools.collection)
    }
}

pub fn page(ui: &mut Ui) -> AnyElement {
    let specification = specification(ui);
    let collection = collection_tools(ui);
    let mocks = ui.section("mocks", "Mock server", false, mocks);
    let runs = ui.section("runs", "Saved runs, data and schedule", false, |ui| {
        super::automation_tools::runs(ui)
    });
    let load = ui.section("load", "Load test", false, |ui| {
        super::automation_tools::load(ui)
    });
    let progress = super::automation_tools::progress(ui);
    let result = ui.app.api_tools.result.clone();
    let result = (!result.is_empty()).then(|| {
        let viewer = ui.viewer("Result", "json", 180., result);
        ui.labelled("Result", viewer)
    });
    let content = col()
        .max_w(px(960.))
        .child(ui.heading("API tools"))
        .child(specification)
        .children(result)
        .child(collection)
        .child(mocks)
        .child(runs)
        .child(load)
        .children(progress);
    ui.page("api-tools", content)
}

fn specification(ui: &mut Ui) -> AnyElement {
    let tools = &ui.app.api_tools;
    let dirty = tools.spec != tools.saved;
    let blank = tools.spec.trim().is_empty();
    let source = tools.source.as_ref().map(|path| path.display().to_string());
    ui.section("specification", "OpenAPI specification", true, |ui| {
        let editor = ui.code("Specification", "yaml", 260., lens!(api_tools.spec));
        col()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(enabled(
                        ui.button("Open", |app, window, cx| {
                            super::files::open("Open a specification").then(
                                app,
                                window,
                                cx,
                                |app, path, _, _| app.api_tools.open(path),
                            );
                        }),
                        !dirty,
                    ))
                    .child(enabled(
                        ui.button("Save as", |app, window, cx| {
                            super::files::save("Save the specification")
                                .named("openapi.yaml")
                                .then(app, window, cx, |app, path, _, _| app.api_tools.save(path));
                        }),
                        !blank,
                    ))
                    .child(enabled(
                        ui.button("Discard edits", |app, _, _| {
                            app.api_tools.spec = app.api_tools.saved.clone();
                        }),
                        dirty,
                    )),
            )
            .children(source.map(|source| ui.hint(source)))
            .child(editor)
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(enabled(
                        ui.button("Lint", |app, _, _| {
                            let tools = &mut app.api_tools;
                            tools.result = Specification::parse(&tools.spec).map_or_else(
                                |error| error.to_string(),
                                |spec| {
                                    serde_json::to_string_pretty(&spec.lint()).unwrap_or_default()
                                },
                            );
                        }),
                        !blank,
                    ))
                    .child(enabled(
                        ui.button("Compare with a file", |app, window, cx| {
                            super::files::open("Compare with a specification").then(
                                app,
                                window,
                                cx,
                                |app, path, _, _| {
                                    app.api_tools.result = app
                                        .api_tools
                                        .compare(&path)
                                        .unwrap_or_else(|error| error.to_string());
                                },
                            );
                        }),
                        !blank,
                    ))
                    .child(enabled(
                        ui.primary("Import as a collection", |app, _, _| {
                            let imported =
                                Specification::parse(&app.api_tools.spec).and_then(|spec| {
                                    rustapi::import::json(&serde_json::to_vec(&spec.value)?)
                                });
                            match imported {
                                Ok(imported) => app.import(Ok(imported)),
                                Err(error) => app.api_tools.result = error.to_string(),
                            }
                        }),
                        !blank,
                    )),
            )
            .into_any_element()
    })
    .into_any_element()
}

fn collection_tools(ui: &mut Ui) -> AnyElement {
    if ui.app.tools_collection().is_none() {
        ui.app.api_tools.collection = ui
            .app
            .collections
            .first()
            .map(|c| c.id.clone())
            .unwrap_or_default();
    }
    ui.section("collection", "Documentation from a collection", true, |ui| {
        if ui.app.collections.is_empty() {
            return ui
                .hint("Create or import a collection to document or mock it.")
                .into_any_element();
        }
        let choices = options(&ui.app.collections, |c| c.name.clone())
            .into_iter()
            .map(|(c, name)| (c.id, name))
            .collect();
        let collection = ui.select("Collection", choices, lens!(api_tools.collection));
        col()
            .gap_2()
            .child(ui.labelled("Collection", row().child(collection)))
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(ui.button("Write documentation", |app, window, cx| {
                        super::files::folder("Choose where to write the documentation").then(
                            app,
                            window,
                            cx,
                            |app, parent, _, _| {
                                let name = uuid::Uuid::new_v4().simple();
                                let path = parent.join(format!("rustapi-docs-{name}"));
                                let Some(collection) = app.tools_collection() else {
                                    return;
                                };
                                let written =
                                    rustapi::documentation::write(collection, &path, false);
                                app.api_tools.result = written.map_or_else(
                                    |error| error.to_string(),
                                    |()| format!("Documentation written to {}", path.display()),
                                );
                            },
                        );
                    }))
                    .child(ui.button("Create mock rules from examples", |app, _, _| {
                        let Some(collection) = app.tools_collection() else {
                            return;
                        };
                        match rustapi::mocks::MockConfig::from_examples(collection) {
                            Ok(config) => {
                                app.api_tools.mock_config =
                                    serde_json::to_string_pretty(&config).unwrap_or_default();
                                app.view.toggled.insert("mocks".into(), true);
                            }
                            Err(error) => app.api_tools.result = error.to_string(),
                        }
                    })),
            )
            .child(ui.hint(
                "Written as Markdown and HTML that work offline, from saved requests and examples. Credentials are redacted.",
            ))
            .into_any_element()
    })
    .into_any_element()
}

fn mocks(ui: &mut Ui) -> AnyElement {
    let rules = ui.code("Mock rules", "json", 180., lens!(api_tools.mock_config));
    let (state, address) = match &ui.app.api_tools.mock {
        Some(mock) => (
            Some(format!(
                "Running at http://{}. {} requests, {} without a matching rule.",
                mock.server.address,
                mock.requests.load(Ordering::Relaxed),
                mock.unmatched.load(Ordering::Relaxed)
            )),
            Some(format!("http://{}", mock.server.address)),
        ),
        None => (None, None),
    };
    let blank = ui.app.api_tools.mock_config.trim().is_empty();
    let server = if address.is_some() {
        ui.button("Stop mock server", |app, _, _| app.api_tools.mock = None)
    } else {
        enabled(
            ui.primary("Start mock server", |app, _, _| {
                let started = serde_json::from_str(&app.api_tools.mock_config)
                    .map_err(anyhow::Error::from)
                    .and_then(rustapi::mocks::MockServer::start);
                match started {
                    Ok(server) => app.api_tools.mock = Some(server),
                    Err(error) => app.api_tools.result = error.to_string(),
                }
            }),
            !blank,
        )
    };
    col()
        .gap_2()
        .child(ui.hint(
            "The first rule that matches answers. Rules can match the path, query, headers and body, and can delay, fail or disconnect. The X-RustAPI-Example header picks an example by name.",
        ))
        .child(rules)
        .child(
            row()
                .gap_2()
                .flex_wrap()
                .child(server)
                .child(ui.button("Load mock profile", |app, window, cx| {
                    super::files::open("Load a mock profile").then(
                        app,
                        window,
                        cx,
                        |app, path, _, _| match rustapi::tools_cli::read(&path, 2 * LIMIT) {
                            Ok(text) => app.api_tools.mock_config = text,
                            Err(error) => app.api_tools.result = error.to_string(),
                        },
                    );
                }))
                .child(enabled(
                    ui.button("Save mock profile", |app, window, cx| {
                        super::files::save("Save the mock profile").json("mock").then(
                            app,
                            window,
                            cx,
                            |app, path, _, _| {
                                let tools = &mut app.api_tools;
                                let saved = (|| -> anyhow::Result<()> {
                                    let config: rustapi::mocks::MockConfig =
                                        serde_json::from_str(&tools.mock_config)?;
                                    config.validate()?;
                                    rustapi::workspace::atomic_write(
                                        &path,
                                        &serde_json::to_vec_pretty(&config)?,
                                    )
                                })();
                                tools.result = saved.map_or_else(
                                    |error| error.to_string(),
                                    |()| "Mock profile saved.".into(),
                                );
                            },
                        );
                    }),
                    !blank,
                )),
        )
        .children(state.map(Label::new))
        .into_any_element()
}
