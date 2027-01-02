//! Live connections: event streams, WebSocket, MQTT, Socket.IO and gRPC.
use super::{auth_editor, kit::*, rows, theme::colour};
use crate::app::RustApiApp;
use gpui_kit::{
    assets::IconName,
    component::{label::Label, scroll::ScrollableElement, spinner::Spinner, Sizable},
    div,
    prelude::*,
    px, AnyElement, ClipboardItem,
};
use rustapi::{
    http::{Cancellation, HttpService},
    protocols::{Event, Protocol, Session, Summary},
    variables::Variables,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex, PoisonError,
    },
};
#[cfg(test)]
#[path = "../../tests/unit/protocol_ui.rs"]
mod tests;

struct Entry {
    event: Event,
    preview: String,
}
#[derive(Default)]
pub struct ProtocolConsole {
    profile: Session,
    initial: String,
    outgoing: String,
    events: Arc<Mutex<VecDeque<Entry>>>,
    completion: Option<Receiver<Result<Summary, String>>>,
    commands: Option<SyncSender<String>>,
    cancel: Option<Cancellation>,
    result: String,
}
impl Drop for ProtocolConsole {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}
impl ProtocolConsole {
    /// Takes in what happened on the connection. True when there may be something to show.
    pub fn poll(&mut self) -> bool {
        let Some(receiver) = &self.completion else {
            return false;
        };
        if let Ok(result) = receiver.try_recv() {
            self.result = result.map_or_else(
                |error| error,
                |summary| {
                    format!(
                        "{}. {} events, {} bytes.",
                        summary.reason, summary.events, summary.bytes
                    )
                },
            );
            self.cancel = None;
            self.commands = None;
            self.completion = None;
        }
        true
    }
    fn keep_initial(&mut self) {
        self.profile.messages = if self.initial.is_empty() {
            vec![]
        } else {
            vec![self.initial.clone()]
        };
    }
    fn connect(&mut self, service: Arc<HttpService>, secrets: BTreeMap<String, String>) {
        if self.cancel.is_some() {
            return;
        }
        self.keep_initial();
        let profile = self.profile.clone();
        let global = crate::storage::GlobalVariables::load(&crate::storage::get_app_data_dir())
            .map(|globals| globals.variables)
            .unwrap_or_default();
        let variables = Variables {
            global,
            secrets,
            ..Default::default()
        };
        let cancel = Cancellation::default();
        self.cancel = Some(cancel.clone());
        let events = self.events.clone();
        events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        let (sender, receiver) = mpsc::sync_channel(1);
        self.completion = Some(receiver);
        let (command_sender, command_receiver) = mpsc::sync_channel(16);
        self.commands = Some(command_sender);
        self.result = "Connecting".into();
        std::thread::spawn(move || {
            let result = rustapi::protocols::run(
                &service,
                &profile,
                &variables,
                &cancel,
                Some(&command_receiver),
                |event| {
                    let preview =
                        rustapi::utils::truncate_str(&event.data.to_string(), 4096).to_string();
                    let mut queue = events.lock().unwrap_or_else(PoisonError::into_inner);
                    if queue.len() >= 1000 {
                        queue.pop_front();
                    }
                    queue.push_back(Entry { event, preview });
                },
            )
            .map_err(|error| error.to_string());
            let _ = sender.send(result);
        });
    }
    fn send(&mut self) {
        let Some(commands) = &self.commands else {
            return;
        };
        if commands.try_send(self.outgoing.clone()).is_err() {
            self.result = "The message was not sent: disconnected, or too many are waiting.".into();
        } else {
            self.outgoing.clear();
        }
    }
}

pub fn page(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let form = form(ui);
    let log = log(ui);
    row()
        .items_stretch()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .w(gpui_kit::relative(0.5))
                .max_w(px(620.))
                .min_h_0()
                .border_r_1()
                .border_color(colour(p.line))
                .child(ui.page("protocols", form)),
        )
        .child(div().flex_1().min_w_0().child(log))
        .into_any_element()
}

fn form(ui: &mut Ui) -> gpui_kit::Div {
    let profile = lens!(protocol_console.profile);
    let kind = ui.app.protocol_console.profile.protocol;
    let tabs = ui.tabs(
        "protocol",
        &[
            (Protocol::Sse, "SSE", 0),
            (Protocol::WebSocket, "WebSocket", 0),
            (Protocol::Mqtt, "MQTT", 0),
            (Protocol::SocketIo, "Socket.IO", 0),
            (Protocol::Grpc, "gRPC", 0),
        ],
        kind,
        |app, kind| app.protocol_console.profile.protocol = kind,
    );
    let (about, address) = match kind {
        Protocol::Sse => ("Events appear while the stream is open.", "https://host/events"),
        Protocol::WebSocket => ("Text and binary frames. Send messages while connected.", "wss://host/socket"),
        Protocol::Mqtt => ("MQTT 3.1.1.", "mqtts://host:8883"),
        Protocol::SocketIo => (
            "Engine.IO v4 over WebSocket with JSON events. Binary events and acknowledgements are not supported.",
            "https://host",
        ),
        Protocol::Grpc => (
            "Needs grpcurl on PATH, or its location in RUSTAPI_GRPCURL. Reflection, descriptor sets, unary calls and server streams.",
            "https://host:443",
        ),
    };
    let endpoint = ui.text_field("Endpoint", address, lens!(profile, request.url));
    let seconds = ui.number(
        "Session seconds",
        1..=3600,
        lens!(profile, duration_seconds),
    );
    let events = ui.number("Event limit", 1..=10_000, lens!(profile, max_events));
    let mut form = col()
        .child(ui.heading("Protocols"))
        .child(tabs)
        .child(ui.hint(about))
        .child(endpoint);
    match kind {
        Protocol::Mqtt => {
            let fields = [
                ui.text_field("Topic", "sensors/#", lens!(profile, topic)),
                ui.text_field("Client ID", "", lens!(profile, mqtt_client_id)),
                ui.text_field("Username", "", lens!(profile, mqtt_username)),
                ui.secret_field(
                    "Password",
                    "Password or {{vault:name}}",
                    lens!(profile, mqtt_password),
                ),
            ];
            let subscribe = ui.check("Subscribe", lens!(profile, subscribe));
            let retain = ui.check("Retain", lens!(profile, retain));
            let qos = ui.number("QoS", 0..=2, lens!(profile, qos));
            form = form.children(fields).child(
                row()
                    .gap_4()
                    .child(subscribe)
                    .child(retain)
                    .child(ui.labelled("QoS", qos)),
            );
        }
        Protocol::SocketIo => {
            let event = ui.text_field("Event", "message", lens!(profile, socket_event));
            let space = ui.text_field("Namespace", "/", lens!(profile, socket_namespace));
            let auth = ui.secret_field(
                "Connection auth, as JSON",
                "{}",
                lens!(profile, socket_auth),
            );
            form = form.child(event).child(space).child(auth);
        }
        Protocol::Grpc => {
            let action = ui.select(
                "Action",
                options(
                    &["list", "describe", "invoke"].map(String::from),
                    Clone::clone,
                ),
                lens!(profile, grpc_action),
            );
            let method =
                ui.text_field("Service, method or symbol", "", lens!(profile, grpc_method));
            let descriptor = ui.text_field(
                "Descriptor set file",
                "Optional",
                lens!(profile, grpc_descriptor),
            );
            form = form
                .child(ui.labelled("Action", row().child(action)))
                .child(method)
                .child(descriptor);
        }
        Protocol::Sse => {
            let (read, write) = (
                lens!(profile, request.method),
                lens!(profile, request.method),
            );
            let method = ui.text_field(
                "HTTP method",
                "GET",
                Bind::new(
                    move |app| read.get(app).map(|method| method.as_str().to_owned()),
                    move |app, text| {
                        if let Some(method) = write.get(app) {
                            *method = text.to_owned().into();
                        }
                    },
                ),
            );
            form = form.child(method);
        }
        Protocol::WebSocket => {}
    }
    let message = if matches!(kind, Protocol::Grpc | Protocol::Sse) {
        let body = ui.code("Request body", "json", 100., lens!(profile, request.body));
        ui.labelled("Request body", body)
    } else {
        let first = ui.code(
            "First message",
            "json",
            80.,
            lens!(protocol_console.initial),
        );
        ui.labelled("First message, sent on connecting (optional)", first)
    };
    let access = ui.section("access", "Authentication and headers", false, |ui| {
        let auth = auth_editor::view(ui, lens!(profile, request.auth), false);
        let headers = rows::key_values(
            ui,
            "headers",
            rows::RowKind::Headers,
            lens!(profile, request.headers),
        );
        col()
            .gap_3()
            .child(auth)
            .child(ui.labelled("Headers", headers))
            .into_any_element()
    });
    let connection = match &ui.app.protocol_console.cancel {
        Some(cancel) => {
            let cancel = cancel.clone();
            ui.button("Disconnect", move |_, _, _| cancel.cancel())
                .icon(IconName::Close)
        }
        None => ui.primary("Connect", |app, _, _| {
            let (service, secrets) = (app.service.clone(), app.execution_secrets());
            app.protocol_console.connect(service, secrets);
        }),
    };
    form.child(
        row()
            .gap_4()
            .child(ui.labelled("Close after (seconds)", seconds))
            .child(ui.labelled("Close after (events)", events)),
    )
    .child(message)
    .child(access)
    .child(
        row()
            .gap_2()
            .child(connection)
            .child(ui.button("Load profile", |app, window, cx| {
                super::files::open("Load a protocol profile").then(app, window, cx, load_profile);
            }))
            .child(ui.button("Save profile", |app, window, cx| {
                app.protocol_console.keep_initial();
                super::files::save("Save the protocol profile")
                    .json("protocol")
                    .then(app, window, cx, |app, path, _, _| {
                        let console = &mut app.protocol_console;
                        console.result = serde_json::to_vec_pretty(&console.profile)
                            .map_err(anyhow::Error::from)
                            .and_then(|bytes| rustapi::workspace::atomic_write(&path, &bytes))
                            .map_or_else(|error| error.to_string(), |()| "Profile saved.".into());
                    });
            })),
    )
    .child(ui.hint(
        "Profiles keep the settings. Write {{vault:name}} for credentials. Received events stay in memory.",
    ))
}
fn load_profile(
    app: &mut RustApiApp,
    path: std::path::PathBuf,
    _: &mut gpui_kit::Window,
    _: &mut gpui_kit::Context<RustApiApp>,
) {
    let console = &mut app.protocol_console;
    let loaded = rustapi::tools_cli::read(&path, 8 * 1024 * 1024)
        .and_then(|text| Ok(serde_json::from_str::<Session>(&text)?));
    match loaded {
        Ok(profile) => {
            console.initial = profile.messages.first().cloned().unwrap_or_default();
            console.profile = profile;
            console.result.clear();
        }
        Err(error) => console.result = error.to_string(),
    }
}

fn log(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let console = &ui.app.protocol_console;
    let connected = console.cancel.is_some();
    let result = console.result.clone();
    let can_send = console.commands.is_some()
        && matches!(
            console.profile.protocol,
            Protocol::WebSocket | Protocol::SocketIo | Protocol::Mqtt
        );
    let entries: Vec<_> = {
        let events = console
            .events
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        events
            .iter()
            .enumerate()
            .rev()
            .take(100)
            .map(|(index, entry)| {
                (
                    index,
                    entry.event.elapsed_ms,
                    entry.event.kind.clone(),
                    entry.event.data.to_string(),
                    entry.preview.clone(),
                )
            })
            .collect()
    };
    let composer = can_send.then(|| {
        let input = ui.input_then(
            "Message",
            "Message to send",
            lens!(protocol_console.outgoing),
            |app, _, _| app.protocol_console.send(),
        );
        row()
            .flex_none()
            .p_3()
            .gap_2()
            .border_t_1()
            .border_color(colour(p.line))
            .child(div().flex_1().child(input))
            .child(ui.primary("Send message", |app, _, _| app.protocol_console.send()))
    });
    let list = if entries.is_empty() {
        ui.empty(
            "No events yet",
            "Connect to watch them arrive here, newest first.",
            None,
        )
        .size_full()
        .into_any_element()
    } else {
        let mut lines = col().p_3();
        for (index, elapsed, kind, data, preview) in entries {
            let copy = ui.scoped(format!("event/{index}"), |ui| {
                ui.icon_button(IconName::Copy, "Copy event", move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(data.clone()));
                })
            });
            lines = lines.child(
                col()
                    .py_1()
                    .border_b_1()
                    .border_color(colour(p.line))
                    .child(
                        row()
                            .gap_2()
                            .child(Label::new(kind.to_string()).text_color(colour(p.info)))
                            .child(ui.hint(format!("{elapsed} ms")).flex_1())
                            .child(copy),
                    )
                    .child(ui.mono(preview)),
            );
        }
        lines
            .size_full()
            .overflow_y_scrollbar()
            .id("protocol-events")
            .into_any_element()
    };
    col()
        .size_full()
        .child(
            row()
                .flex_none()
                .h(px(40.))
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(colour(p.line))
                .child(ui.heading("Events"))
                .children(connected.then(|| Spinner::new().small()))
                .child(ui.hint(result)),
        )
        .child(div().flex_1().min_h_0().child(list))
        .children(composer)
        .into_any_element()
}
