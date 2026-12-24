//! What will be sent: the URL bar and the request's tabs.
use super::{
    auth_editor, autocomplete, examples,
    kit::*,
    rows::{header_presets, key_values, RowKind},
    shell::active_request,
    theme::colour,
};
use crate::models::*;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        Disableable, Sizable,
    },
    div,
    prelude::*,
    px, AnyElement, FontWeight,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RequestTab {
    #[default]
    Params,
    Headers,
    Body,
    Auth,
    Tests,
    Scripts,
    Settings,
    Description,
}

fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘ {key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// Method, URL and the primary action in one field.
pub fn url_bar(ui: &mut Ui) -> AnyElement {
    ui.scoped("url", |ui| {
        let p = ui.palette();
        let request = active_request();
        let Some(tab) = ui.app.tab_manager.active_tab() else {
            return div().into_any_element();
        };
        let (method, url) = (tab.request.method.clone(), tab.request.url.clone());
        let pending = tab.pending.as_ref().map(|(_, cancel)| cancel.clone());
        let tint = colour(p.method(&method));
        let mut items: Vec<_> = HttpMethod::all()
            .iter()
            .map(|choice| {
                let set = choice.clone();
                MenuItem::new(choice.as_str(), move |app, _, _| {
                    app.edit(|app| {
                        if let Some(tab) = app.tab_manager.active_tab_mut() {
                            tab.request.method = set.clone();
                        }
                    });
                })
                .checked(*choice == method)
            })
            .collect();
        let custom = matches!(method, HttpMethod::Custom(_));
        items.push(MenuItem::Separator);
        items.push(
            MenuItem::new("Custom method", |app, _, _| {
                app.edit(|app| {
                    if let Some(tab) = app.tab_manager.active_tab_mut() {
                        if !matches!(tab.request.method, HttpMethod::Custom(_)) {
                            tab.request.method = HttpMethod::Custom("CUSTOM".into());
                        }
                    }
                });
            })
            .checked(custom),
        );
        let method_button = ui.menu(
            Button::new("method")
                .label(if custom { "Custom" } else { method.as_str() }.to_owned())
                .accessibility_label(format!("Method: {}", method.as_str()))
                .ghost()
                .small()
                .dropdown_caret(true)
                .min_w(px(92.))
                .font_weight(FontWeight::BOLD)
                .text_color(tint),
            items,
        );
        let custom_name = custom.then(|| {
            let name = request.and_then(|request| match &mut request.method {
                HttpMethod::Custom(name) => Some(name),
                _ => None,
            });
            let input = ui.input("Custom method name", "METHOD", name);
            div().w(px(110.)).flex_none().child(input)
        });
        let address = ui
            .input_then(
                "Request URL",
                "https://api.example.com/items",
                lens!(request, url),
                |app, _, _| app.send_request(),
            )
            .appearance(false)
            .font_family(
                gpui_kit::component::ActiveTheme::theme(&**ui.cx)
                    .mono_font_family
                    .clone(),
            );
        let send = match pending {
            Some(cancel) => ui
                .button("Cancel request", move |_, _, _| cancel.cancel())
                .icon(IconName::Close),
            None => ui
                .primary("Send", |app, _, _| app.send_request())
                .tooltip(format!("Send the request ({})", shortcut("Enter")))
                .min_w(px(76.))
                .disabled(url.trim().is_empty()),
        };
        row()
            .mx_3()
            .my_2()
            .p_1()
            .gap_1()
            .flex_none()
            .rounded(px(8.))
            .border_1()
            .border_color(colour(p.line))
            .bg(colour(p.raised))
            .child(
                div()
                    .flex_none()
                    .rounded(px(5.))
                    .bg(tint.opacity(0.14))
                    .child(method_button),
            )
            .children(custom_name)
            .child(div().flex_1().min_w_0().child(address))
            .child(send)
            .into_any_element()
    })
}

pub fn view(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let Some(tab) = ui.app.tab_manager.active_tab() else {
        return div().into_any_element();
    };
    let r = &tab.request;
    let used = |rows: &[KeyValue]| {
        rows.iter()
            .filter(|row| row.enabled && !row.key.is_empty())
            .count()
    };
    let has = |filled: bool| usize::from(filled);
    let counts = [
        (
            RequestTab::Params,
            "Params",
            used(&r.query_params) + used(&r.path_params),
        ),
        (RequestTab::Headers, "Headers", used(&r.headers)),
        (RequestTab::Body, "Body", 0),
        (RequestTab::Auth, "Auth", 0),
        (
            RequestTab::Tests,
            "Tests",
            r.checks.len() + r.extractors.len(),
        ),
        (
            RequestTab::Scripts,
            "Scripts",
            has(!r.pre_script.is_empty()) + has(!r.post_script.is_empty()),
        ),
        (RequestTab::Settings, "Settings", 0),
        (RequestTab::Description, "Description", 0),
    ];
    let current = ui.app.request_tab;
    let tabs = ui.tabs("request-tabs", &counts, current, |app, tab| {
        app.request_tab = tab;
    });
    let request = active_request();
    let content = match current {
        RequestTab::Params => params(ui, &request),
        RequestTab::Headers => col()
            .gap_3()
            .child(key_values(
                ui,
                "headers",
                RowKind::Headers,
                lens!(request, headers),
            ))
            .child(header_presets(ui, lens!(request, headers)))
            .into_any_element(),
        RequestTab::Body => body(ui, &request),
        RequestTab::Auth => ui.scoped("auth", |ui| {
            auth_editor::view(ui, lens!(request, auth), true)
        }),
        RequestTab::Tests => tests(ui, &request),
        RequestTab::Scripts => scripts(ui, &request),
        RequestTab::Settings => settings(ui, &request),
        RequestTab::Description => ui
            .area(
                "Request description",
                "What this request does, in plain text or Markdown",
                6,
                lens!(request, description),
            )
            .into_any_element(),
    };
    let saved = examples::view(ui);
    col()
        .size_full()
        .child(
            div()
                .flex_none()
                .px_2()
                .border_b_1()
                .border_color(colour(p.line))
                .child(tabs),
        )
        .child(div().flex_1().min_h_0().child(scroller(
            ui.element_id(format!("scroll/{current:?}")),
            col().p_3().gap_3().child(content).child(saved),
        )))
        .into_any_element()
}

fn params(ui: &mut Ui, request: &Lens<ApiRequest>) -> AnyElement {
    let query = key_values(ui, "query", RowKind::Plain, lens!(request, query_params));
    let path = key_values(ui, "path", RowKind::Plain, lens!(request, path_params));
    let palette = ui.section("variables", "Insert a variable into the URL", false, |ui| {
        let vars = ui
            .app
            .tab_manager
            .active_tab()
            .map(|tab| {
                ui.app
                    .variables_for_request(&ui.app.contextual_request(tab))
            })
            .unwrap_or_default();
        row()
            .flex_wrap()
            .gap_1()
            .children(
                autocomplete::suggest_variables("", &vars)
                    .into_iter()
                    .take(24)
                    .map(|(name, scope)| {
                        let text = format!("{{{{{name}}}}}");
                        let insert = text.clone();
                        ui.button(&text, move |app, _, _| {
                            if let Some(tab) = app.tab_manager.active_tab_mut() {
                                tab.request.url.push_str(&insert);
                            }
                        })
                        .xsmall()
                        .tooltip(format!("From: {scope}"))
                    }),
            )
            .into_any_element()
    });
    col()
        .gap_3()
        .child(
            col()
                .gap_1()
                .child(ui.heading("Query parameters"))
                .child(query),
        )
        .child(
            col()
                .gap_1()
                .child(ui.heading("Path variables"))
                .child(ui.hint("Each key fills a :key segment of the URL."))
                .child(path),
        )
        .child(palette)
        .into_any_element()
}

fn body(ui: &mut Ui, request: &Lens<ApiRequest>) -> AnyElement {
    let Some((graphql, kind)) = request
        .get(ui.app)
        .map(|r| (r.graphql.is_some(), r.body_type.clone()))
    else {
        return div().into_any_element();
    };
    let set_kind = |app: &mut crate::app::RustApiApp, graphql: bool, kind: Option<&BodyType>| {
        let Some(tab) = app.tab_manager.active_tab_mut() else {
            return;
        };
        if graphql {
            tab.request.graphql.get_or_insert_with(Default::default);
            tab.request.method = HttpMethod::POST;
        } else {
            tab.request.graphql = None;
        }
        if let Some(kind) = kind {
            tab.request.body_type = kind.clone();
        }
    };
    let mut kinds = row().flex_wrap().gap_1();
    for choice in BodyType::all() {
        let on = !graphql && *choice == kind;
        let button = ui.button(choice.as_str(), move |app, _, _| {
            set_kind(app, false, Some(choice));
        });
        kinds = kinds.child(if on {
            button.toggled(true).primary()
        } else {
            button.ghost()
        });
    }
    let button = ui.button("GraphQL", move |app, _, _| set_kind(app, true, None));
    kinds = kinds.child(if graphql {
        button.toggled(true).primary()
    } else {
        button.ghost()
    });
    let editor = if graphql {
        graphql_editor(ui, &request.and_then(|r| r.graphql.as_mut()))
    } else {
        plain_body(ui, request, &kind)
    };
    col().gap_3().child(kinds).child(editor).into_any_element()
}

fn plain_body(ui: &mut Ui, request: &Lens<ApiRequest>, kind: &BodyType) -> AnyElement {
    let format = |name: &'static str, run: fn(&str) -> String| {
        move |ui: &Ui| {
            ui.button(name, move |app, _, _| {
                if let Some(tab) = app.tab_manager.active_tab_mut() {
                    tab.request.body = run(&tab.request.body);
                }
            })
        }
    };
    match kind {
        BodyType::None => ui
            .hint("This request is sent without a body.")
            .into_any_element(),
        BodyType::Json | BodyType::Text | BodyType::Xml | BodyType::Html => {
            let (language, tidy) = match kind {
                BodyType::Json => (
                    "json",
                    Some(format("Format JSON", crate::http::format_json)(ui)),
                ),
                BodyType::Xml => (
                    "xml",
                    Some(format("Format XML", crate::http::format_xml)(ui)),
                ),
                BodyType::Html => ("html", None),
                _ => ("text", None),
            };
            let editor = ui.code("Request body", language, 220., lens!(request, body));
            col()
                .gap_2()
                .child(editor)
                .children(tidy.map(|button| row().child(button)))
                .into_any_element()
        }
        BodyType::UrlEncoded => key_values(ui, "form", RowKind::Plain, lens!(request, form_data)),
        BodyType::FormData => {
            let table = key_values(ui, "form", RowKind::Plain, lens!(request, form_data));
            let parts = request.get(ui.app).map_or(vec![], |r| r.form_data.clone());
            let mut files = col().gap_2();
            for (index, part) in parts.iter().enumerate() {
                let line = ui.scoped(format!("part/{index}"), |ui| {
                    let item = lens!(request, form_data).at(index);
                    let name = if part.key.is_empty() {
                        "This part"
                    } else {
                        &part.key
                    };
                    let on = lens!(item, file);
                    let file =
                        ui.check_with(&format!("{name} is a file"), part.file, move |app, v| {
                            if let Some(file) = on.get(app) {
                                *file = v;
                            }
                        });
                    let mime = ui.input("Part MIME type", "MIME type", lens!(item, content_type));
                    row()
                        .gap_2()
                        .child(div().w(px(220.)).child(file))
                        .children(part.file.then(|| {
                            ui.button("Choose files", move |app, window, cx| {
                                super::files::files("Choose files to send").then_all(
                                    app,
                                    window,
                                    cx,
                                    move |app, paths, _, _| app.attach_files(index, &paths),
                                );
                            })
                        }))
                        .child(div().w(px(200.)).child(mime))
                });
                files = files.child(line);
            }
            col().gap_3().child(table).child(files).into_any_element()
        }
        BodyType::Binary => {
            let path = ui.input(
                "File to send",
                "Path of the file to send",
                lens!(request, binary_file),
            );
            row()
                .gap_2()
                .child(div().flex_1().child(path))
                .child(ui.button("Choose file", |app, window, cx| {
                    super::files::open("Choose the file to send").then(
                        app,
                        window,
                        cx,
                        |app, path, _, _| {
                            app.edit(|app| {
                                if let Some(tab) = app.tab_manager.active_tab_mut() {
                                    tab.request.binary_file = path.to_string_lossy().into();
                                }
                            });
                        },
                    );
                }))
                .into_any_element()
        }
    }
}
impl crate::app::RustApiApp {
    /// Puts the first file in a form part, and each further one in a copy of that part.
    fn attach_files(&mut self, index: usize, paths: &[std::path::PathBuf]) {
        self.edit(|app| {
            let Some(rows) = app
                .tab_manager
                .active_tab_mut()
                .map(|tab| &mut tab.request.form_data)
                .filter(|rows| index < rows.len())
            else {
                return;
            };
            let parts: Vec<_> = paths
                .iter()
                .map(|path| KeyValue {
                    value: path.to_string_lossy().into(),
                    ..rows[index].clone()
                })
                .collect();
            if !parts.is_empty() {
                rows.splice(index..=index, parts);
            }
        });
    }
}

fn graphql_editor(ui: &mut Ui, graphql: &Lens<rustapi::graphql::Graphql>) -> AnyElement {
    let Some(value) = graphql.get(ui.app).cloned() else {
        return div().into_any_element();
    };
    let query = ui.code("Query or mutation", "graphql", 200., lens!(graphql, query));
    let variables = ui.code("Variables", "json", 90., lens!(graphql, variables));
    let operation = ui.text_field(
        "Operation name",
        "Only needed when the document has several",
        lens!(graphql, operation_name),
    );
    let (tidy, introspect) = (graphql.clone(), graphql.clone());
    let schema = lens!(graphql, schema);
    let catalog = ui.section("schema", "Schema fields", false, |ui| {
        let editor = ui.code("Schema", "graphql", 110., schema);
        let text = value.schema.clone();
        let source = value.clone();
        let result = ui
            .app
            .view
            .catalog
            .as_ref()
            .filter(|(of, _)| *of == text)
            .map(|(_, result)| result.clone());
        let list = result.map(|result| match result {
            Ok(fields) => col()
                .gap_0p5()
                .children(fields.into_iter().take(200).map(|field| ui.mono(field)))
                .into_any_element(),
            Err(error) => ui.error(error).into_any_element(),
        });
        col()
            .gap_2()
            .child(ui.hint("Paste the schema or an introspection response to list its fields."))
            .child(editor)
            .child(
                row().child(ui.button("List schema fields", move |app, _, _| {
                    let fields = source.fields().map_err(|error| error.to_string());
                    app.view.catalog = Some((source.schema.clone(), fields));
                })),
            )
            .children(list)
            .into_any_element()
    });
    let problem = value.body().err().map(|error| ui.error(error.to_string()));
    let (query, variables) = (
        ui.labelled("Query or mutation", query),
        ui.labelled("Variables, as JSON", variables),
    );
    col()
        .gap_3()
        .child(query)
        .children(problem)
        .child(
            row()
                .gap_2()
                .child(ui.button("Format GraphQL", move |app, _, _| {
                    let failed = tidy.get(app).and_then(|g| g.format().err());
                    if let Some(error) = failed {
                        app.error = Some(error.to_string());
                    }
                }))
                .child(ui.button("Use introspection query", move |app, _, _| {
                    if let Some(g) = introspect.get(app) {
                        g.query = rustapi::graphql::INTROSPECTION.into();
                        g.operation_name = "RustAPIIntrospection".into();
                        g.variables = "{}".into();
                    }
                })),
        )
        .child(variables)
        .child(operation)
        .child(catalog)
        .into_any_element()
}

fn tests(ui: &mut Ui, request: &Lens<ApiRequest>) -> AnyElement {
    let (checks, extractors) = request
        .get(ui.app)
        .map_or((0, 0), |r| (r.checks.len(), r.extractors.len()));
    let kinds = options(
        &[
            AssertionKind::Status,
            AssertionKind::Header,
            AssertionKind::Json,
            AssertionKind::BodyContains,
            AssertionKind::MaxTime,
            AssertionKind::JsonSchema,
            AssertionKind::OpenApi,
        ],
        |kind| {
            match kind {
                AssertionKind::Status => "Status is",
                AssertionKind::Header => "Header is",
                AssertionKind::Json => "JSON value is",
                AssertionKind::BodyContains => "Body contains",
                AssertionKind::MaxTime => "Faster than (ms)",
                AssertionKind::JsonSchema => "Matches JSON Schema",
                AssertionKind::OpenApi => "Matches OpenAPI",
            }
            .into()
        },
    );
    let mut list = col().gap_2();
    for index in 0..checks {
        let card = ui.scoped(format!("check/{index}"), |ui| {
            let check = lens!(request, checks).at(index);
            let Some(kind) = check.get(ui.app).map(|check| check.kind.clone()) else {
                return div().into_any_element();
            };
            let name = ui.input("Check name", "Name of this check", lens!(check, name));
            let select = ui.select("Check", kinds.clone(), lens!(check, kind));
            let target = match kind {
                AssertionKind::Header => Some("Header name"),
                AssertionKind::Json | AssertionKind::JsonSchema => {
                    Some("JSON Pointer, e.g. /user/id")
                }
                AssertionKind::OpenApi => Some("Operation"),
                _ => None,
            }
            .map(|hint| {
                let input = ui.input("Target", hint, lens!(check, target));
                div().w(px(220.)).child(input)
            });
            let document = matches!(kind, AssertionKind::JsonSchema | AssertionKind::OpenApi);
            let all = lens!(request, checks);
            let remove = ui.icon_button(IconName::Close, "Remove check", move |app, _, _| {
                if let Some(checks) = all.get(app) {
                    checks.remove(index);
                }
            });
            let line = row().gap_2().child(select).children(target);
            let line = if document {
                // A document needs the full width of its own line.
                let expected = ui.code("Expected", "json", 120., lens!(check, expected));
                col().gap_2().child(line).child(expected)
            } else {
                let expected = ui.input("Expected", "Expected value", lens!(check, expected));
                line.child(div().flex_1().child(expected))
            };
            ui.card()
                .child(
                    row()
                        .gap_2()
                        .child(div().flex_1().child(name))
                        .child(remove),
                )
                .child(line)
                .into_any_element()
        });
        list = list.child(card);
    }
    let mut values = col().gap_1();
    for index in 0..extractors {
        let line = ui.scoped(format!("extract/{index}"), |ui| {
            let item = lens!(request, extractors).at(index);
            let variable = ui.input("Variable", "Variable name", lens!(item, variable));
            let pointer = ui.input(
                "JSON Pointer",
                "JSON Pointer, e.g. /token",
                lens!(item, pointer),
            );
            let all = lens!(request, extractors);
            row()
                .gap_2()
                .child(div().w(px(220.)).child(variable))
                .child(div().flex_1().child(pointer))
                .child(
                    ui.icon_button(IconName::Close, "Remove extraction", move |app, _, _| {
                        if let Some(items) = all.get(app) {
                            items.remove(index);
                        }
                    }),
                )
        });
        values = values.child(line);
    }
    let (add_check, add_value) = (lens!(request, checks), lens!(request, extractors));
    col()
        .gap_4()
        .child(
            col()
                .gap_2()
                .child(ui.heading("Checks on the response"))
                .child(ui.hint(
                    "All of them must pass. For a JSON Schema, an empty target checks the whole response; schema text is used as written, without variables.",
                ))
                .child(list)
                .child(row().child(
                    ui.button("Add check", move |app, _, _| {
                        if let Some(checks) = add_check.get(app) {
                            checks.push(Default::default());
                        }
                    })
                    .icon(IconName::Plus),
                )),
        )
        .child(
            col()
                .gap_2()
                .child(ui.heading("Values to keep"))
                .child(ui.hint("Saved from the JSON response as local variables for later requests."))
                .child(values)
                .child(row().child(
                    ui.button("Add extraction", move |app, _, _| {
                        if let Some(items) = add_value.get(app) {
                            items.push(Default::default());
                        }
                    })
                    .icon(IconName::Plus),
                )),
        )
        .into_any_element()
}

fn scripts(ui: &mut Ui, request: &Lens<ApiRequest>) -> AnyElement {
    let before = ui.code(
        "Pre-request script",
        "javascript",
        130.,
        lens!(request, pre_script),
    );
    let after = ui.code(
        "Post-response script",
        "javascript",
        130.,
        lens!(request, post_script),
    );
    col()
        .gap_3()
        .child(ui.hint(
            "Supports pm.test, pm.expect, and the response and variable APIs. A script may run for 250 ms and use 16 MiB.",
        ))
        .child(ui.labelled("Before the request", before))
        .child(ui.labelled("After the response", after))
        .into_any_element()
}

fn settings(ui: &mut Ui, request: &Lens<ApiRequest>) -> AnyElement {
    let s = lens!(request, settings);
    let timeout = ui.number("Timeout (ms)", 1..=3_600_000, lens!(s, timeout_ms));
    let limit = ui.number(
        "Largest response (bytes)",
        1..=256 * 1024 * 1024,
        lens!(s, max_response_bytes),
    );
    let checks = [
        ui.check("Follow redirects", lens!(s, follow_redirects)),
        ui.check("Verify TLS certificates", lens!(s, verify_tls)),
        ui.check("Use workspace cookies", lens!(s, use_cookies)),
    ];
    let proxy = ui.text_field("Proxy URL", "Empty uses the system proxy", lens!(s, proxy));
    let ca = ui.text_field("CA certificate file", "PEM file", lens!(s, ca_file));
    let identity = ui.text_field(
        "Client certificate and key file",
        "PEM file with both",
        lens!(s, identity_file),
    );
    col()
        .gap_3()
        .max_w(px(560.))
        .child(
            row()
                .gap_4()
                .child(ui.labelled("Timeout (ms)", timeout))
                .child(ui.labelled("Largest response (bytes)", limit)),
        )
        .child(col().gap_2().children(checks))
        .child(proxy)
        .child(ca)
        .child(identity)
        .into_any_element()
}
