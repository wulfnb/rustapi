//! Requests joined into a flow that branches on success and failure.
use super::{kit::*, theme::colour};
use crate::{models::Collection, storage};
use gpui_kit::{
    assets::IconName,
    canvas,
    component::{label::Label, scroll::ScrollableElement, spinner::Spinner, Sizable},
    div, point,
    prelude::*,
    px, AnyElement, Bounds, Context, DragMoveEvent, PathBuilder, Pixels, Point, Render, Role,
    SharedString, TestSupportExt, Window,
};
use rustapi::{
    automation::{self, RunProfile},
    flows::{Flow, Node},
    http::{Cancellation, HttpService},
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    rc::Rc,
    sync::{
        mpsc::{self, Receiver},
        Arc, Mutex, PoisonError,
    },
};
#[cfg(test)]
#[path = "../../tests/unit/flow_ui.rs"]
mod tests;

const NODE: (f32, f32) = (180., 56.);

#[derive(Default)]
pub struct FlowEditor {
    flow: Flow,
    selected: String,
    requests: Vec<(String, String)>,
    profiles: Vec<RunProfile>,
    result: String,
    cancel: Option<Cancellation>,
    receiver: Option<Receiver<Result<String, String>>>,
    last: Arc<Mutex<Option<String>>>,
    /// Where the canvas was last drawn, to turn pointer positions into node positions.
    canvas: Arc<Mutex<Option<Bounds<Pixels>>>>,
}
impl Drop for FlowEditor {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}
/// The path of a collection inside the workspace, as run profiles name it.
pub(super) fn workspace_path(collection: &Collection) -> Result<String, String> {
    let root = storage::get_app_data_dir();
    let path = collection.file_path.as_ref().map_or_else(
        || {
            root.join("collections")
                .join(format!("{}.json", collection.id))
        },
        std::path::PathBuf::from,
    );
    let (base, path) = root
        .canonicalize()
        .and_then(|base| Ok((base, path.canonicalize()?)))
        .map_err(|error| error.to_string())?;
    path.strip_prefix(base)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .map_err(|_| "Import or save the collection inside this workspace first.".into())
}
impl FlowEditor {
    /// Takes in a finished run. True while one is going on.
    pub fn poll(&mut self) -> bool {
        let Some(receiver) = &self.receiver else {
            return false;
        };
        if let Ok(result) = receiver.try_recv() {
            self.result = result.unwrap_or_else(|error| error);
            self.cancel = None;
            self.receiver = None;
        }
        true
    }
    /// Lays the collection's requests out in order, each leading to the next on success.
    fn build(&mut self, collection: &Collection) {
        let path = match workspace_path(collection) {
            Ok(path) => path,
            Err(error) => {
                self.result = error;
                return;
            }
        };
        let requests = collection.ordered_requests(None);
        self.requests = requests
            .iter()
            .map(|r| (r.id.clone(), r.name.clone()))
            .collect();
        let mut nodes: Vec<Node> = requests
            .iter()
            .enumerate()
            .map(|(index, request)| Node {
                id: uuid::Uuid::new_v4().to_string(),
                request_id: request.id.clone(),
                success: None,
                failure: None,
                position: [
                    30. + (index % 3) as f32 * 230.,
                    30. + (index / 3) as f32 * 110.,
                ],
            })
            .collect();
        for index in 0..nodes.len().saturating_sub(1) {
            nodes[index].success = Some(nodes[index + 1].id.clone());
        }
        self.flow = Flow {
            profile: RunProfile {
                collection: path,
                ..Default::default()
            },
            start: nodes.first().map(|n| n.id.clone()).unwrap_or_default(),
            nodes,
            ..Default::default()
        };
        self.selected.clear();
        self.result.clear();
    }
    fn reload_requests(&mut self) {
        match automation::inputs(&storage::get_app_data_dir(), &self.flow.profile) {
            Ok((collection, _, _)) => {
                self.requests = collection
                    .ordered_requests(self.flow.profile.options.folder.as_deref())
                    .iter()
                    .map(|r| (r.id.clone(), r.name.clone()))
                    .collect();
            }
            Err(error) => self.result = error.to_string(),
        }
    }
    fn name_of(&self, node: &Node) -> String {
        self.requests
            .iter()
            .find(|(id, _)| *id == node.request_id)
            .map_or_else(|| node.request_id.clone(), |(_, name)| name.clone())
    }
    fn add_node(&mut self) {
        let Some((request_id, _)) = self.requests.first() else {
            return;
        };
        let id = uuid::Uuid::new_v4().to_string();
        self.flow.nodes.push(Node {
            id: id.clone(),
            request_id: request_id.clone(),
            success: None,
            failure: None,
            position: [30., 30.],
        });
        if self.flow.start.is_empty() {
            self.flow.start.clone_from(&id);
        }
        self.selected = id;
    }
    fn delete_selected(&mut self) {
        let id = std::mem::take(&mut self.selected);
        self.flow.nodes.retain(|node| node.id != id);
        for node in &mut self.flow.nodes {
            for edge in [&mut node.success, &mut node.failure] {
                if edge.as_ref() == Some(&id) {
                    *edge = None;
                }
            }
        }
        if self.flow.start == id {
            self.flow.start = self
                .flow
                .nodes
                .first()
                .map(|n| n.id.clone())
                .unwrap_or_default();
        }
    }
    fn move_node(&mut self, id: &str, pointer: Point<Pixels>, grip: Point<Pixels>) {
        let bounds = *self.canvas.lock().unwrap_or_else(PoisonError::into_inner);
        let (Some(bounds), None) = (bounds, &self.cancel) else {
            return;
        };
        if let Some(node) = self.flow.nodes.iter_mut().find(|node| node.id == id) {
            let place = pointer - grip - bounds.origin;
            let widest = (f32::from(bounds.size.width) - NODE.0).max(0.);
            node.position = [
                f32::from(place.x).clamp(0., widest),
                f32::from(place.y).clamp(0., 9_900.),
            ];
        }
    }
    fn run(&mut self, service: Arc<HttpService>, secrets: BTreeMap<String, String>) {
        if self.cancel.is_some() {
            return;
        }
        let (flow, root) = (self.flow.clone(), storage::get_app_data_dir());
        let cancel = Cancellation::default();
        self.cancel = Some(cancel.clone());
        let (sender, receiver) = mpsc::sync_channel(1);
        self.receiver = Some(receiver);
        self.result.clear();
        let last = self.last.clone();
        std::thread::spawn(move || {
            let result = rustapi::flows::run(&root, &service, &flow, secrets, &cancel, |step| {
                *last.lock().unwrap_or_else(PoisonError::into_inner) = Some(step.node.clone());
            })
            .and_then(|report| Ok(serde_json::to_string_pretty(&report)?))
            .map_err(|error| error.to_string());
            let _ = sender.send(result);
        });
    }
}

pub fn page(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let name = ui.input("Flow name", "Flow name", lens!(flow_editor.flow.name));
    let sources: Vec<_> = ui
        .app
        .collections
        .iter()
        .map(|c| {
            let id = c.id.clone();
            MenuItem::new(c.name.clone(), move |app, _, _| {
                if let Some(c) = app.collections.iter().find(|c| c.id == id).cloned() {
                    app.flow_editor.build(&c);
                }
            })
        })
        .collect();
    let build = (!sources.is_empty()).then(|| {
        ui.menu(
            Sizable::small(
                gpui_kit::component::button::Button::new("flow-source")
                    .label("Build from a collection"),
            )
            .dropdown_caret(true),
            sources,
        )
    });
    let run = match &ui.app.flow_editor.cancel {
        Some(cancel) => {
            let cancel = cancel.clone();
            ui.button("Cancel flow", move |_, _, _| cancel.cancel())
                .icon(IconName::Close)
        }
        None => enabled(
            ui.primary("Run flow", |app, _, _| {
                let (service, secrets) = (app.service.clone(), app.execution_secrets());
                app.flow_editor.run(service, secrets);
            })
            .icon(IconName::Play),
            !ui.app.flow_editor.flow.nodes.is_empty(),
        ),
    };
    let tools = row()
        .flex_none()
        .flex_wrap()
        .p_3()
        .gap_2()
        .border_b_1()
        .border_color(colour(p.line))
        .child(div().w(px(220.)).child(name))
        .children(build)
        .child(ui.button("Open flow", |app, window, cx| {
            super::files::open("Open a flow").then(app, window, cx, |app, path, _, _| {
                let editor = &mut app.flow_editor;
                let loaded = rustapi::tools_cli::read(&path, 8 * 1024 * 1024)
                    .and_then(|text| Ok(serde_json::from_str::<Flow>(&text)?))
                    .and_then(|flow| {
                        flow.validate()?;
                        Ok(flow)
                    });
                match loaded {
                    Ok(flow) => {
                        editor.flow = flow;
                        editor.selected.clear();
                        editor.result.clear();
                        editor.reload_requests();
                    }
                    Err(error) => editor.result = error.to_string(),
                }
            });
        }))
        .child(ui.button("Save flow", |app, _, _| {
            let editor = &mut app.flow_editor;
            editor.result = editor.flow.save(&storage::get_app_data_dir()).map_or_else(
                |error| error.to_string(),
                |path| format!("Flow saved: {}", path.display()),
            );
        }))
        .child(div().flex_1())
        .children(ui.app.flow_editor.cancel.is_some().then(Spinner::new))
        .child(run);
    let board = board(ui);
    let details = details(ui);
    col()
        .flex_1()
        .min_h_0()
        .child(tools)
        .child(
            row()
                .items_stretch()
                .flex_1()
                .min_h_0()
                .child(div().flex_1().min_w_0().child(board))
                .child(
                    div()
                        .flex_none()
                        .w(px(300.))
                        .border_l_1()
                        .border_color(colour(p.line))
                        .child(details),
                ),
        )
        .into_any_element()
}

#[derive(Clone)]
struct Dragged {
    id: String,
    /// Where in the node it was picked up, so it does not jump to the pointer.
    grip: Rc<Cell<Point<Pixels>>>,
}
struct Nothing;
impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn board(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let editor = &ui.app.flow_editor;
    if editor.flow.nodes.is_empty() {
        return ui
            .empty(
                "An empty flow",
                "Build one from a saved collection, then drag the steps around and choose what follows a success or a failure.",
                None,
            )
            .size_full()
            .into_any_element();
    }
    let height = editor
        .flow
        .nodes
        .iter()
        .map(|node| node.position[1] + 120.)
        .fold(400., f32::max)
        .min(10_000.);
    let width = editor
        .flow
        .nodes
        .iter()
        .map(|node| node.position[0] + NODE.0 + 40.)
        .fold(0., f32::max);
    let last = editor
        .last
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let mut edges = vec![];
    for node in &editor.flow.nodes {
        for (target, tint) in [(&node.success, p.ok), (&node.failure, p.danger)] {
            let target = target
                .as_ref()
                .and_then(|id| editor.flow.nodes.iter().find(|n| &n.id == id));
            if let Some(target) = target.filter(|target| target.id != node.id) {
                edges.push((node.position, target.position, colour(tint)));
            }
        }
    }
    let place = editor.canvas.clone();
    let lines = canvas(
        move |bounds, _, _| {
            *place.lock().unwrap_or_else(PoisonError::into_inner) = Some(bounds);
        },
        move |bounds, (), window, _| {
            for (from, to, tint) in edges {
                let (start, end) = edge_ends(from, to);
                let start = bounds.origin + point(px(start.0), px(start.1));
                let end = bounds.origin + point(px(end.0), px(end.1));
                draw_arrow(start, end, tint, window);
            }
        },
    )
    .absolute()
    .size_full();
    let nodes: Vec<_> = editor
        .flow
        .nodes
        .iter()
        .map(|node| {
            let selected = editor.selected == node.id;
            let ran = last.as_ref() == Some(&node.id);
            let start = editor.flow.start == node.id;
            let name = editor.name_of(node);
            let (pick, id) = (node.id.clone(), node.id.clone());
            pressable(
                SharedString::from(format!("node/{}", node.id)),
                name.clone(),
                Role::Button,
            )
            .aria_selected(selected)
            .on_click(ui.on(move |app, _, _| app.flow_editor.selected = pick.clone()))
            .on_drag(
                Dragged {
                    id,
                    grip: Rc::default(),
                },
                |dragged, offset, _, cx| {
                    dragged.grip.set(offset);
                    cx.new(|_| Nothing)
                },
            )
            .absolute()
            .left(px(node.position[0]))
            .top(px(node.position[1]))
            .w(px(NODE.0))
            .h(px(NODE.1))
            .px_3()
            .gap_2()
            .rounded(px(7.))
            .border_1()
            .border_color(colour(if selected {
                p.ember
            } else if ran {
                p.ok
            } else {
                p.line
            }))
            .bg(colour(p.raised))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(Label::new(name).truncate())
                    .children(
                        (start || ran)
                            .then(|| ui.hint(if start { "Starts here" } else { "Ran last" })),
                    ),
            )
            .test_support()
        })
        .collect();
    let surface = div()
        .id("flow-canvas")
        .relative()
        .w_full()
        .min_w(px(width))
        .h(px(height))
        .on_drag_move(
            ui.cx
                .listener(|app, event: &DragMoveEvent<Dragged>, _, cx| {
                    let dragged = event.drag(cx).clone();
                    let grip = dragged.grip.get();
                    app.flow_editor
                        .move_node(&dragged.id, event.event.position, grip);
                    cx.notify();
                }),
        )
        .child(lines)
        .children(nodes);
    div()
        .size_full()
        .child(surface)
        .overflow_scrollbar()
        .id("flow-scroll")
        .into_any_element()
}
/// Where an arrow leaves one node and meets the next: on the sides that face each other.
fn edge_ends(from: [f32; 2], to: [f32; 2]) -> ((f32, f32), (f32, f32)) {
    let (w, h) = NODE;
    if to[1] >= from[1] + h {
        ((from[0] + w / 2., from[1] + h), (to[0] + w / 2., to[1]))
    } else if from[1] >= to[1] + h {
        ((from[0] + w / 2., from[1]), (to[0] + w / 2., to[1] + h))
    } else if to[0] >= from[0] {
        ((from[0] + w, from[1] + h / 2.), (to[0], to[1] + h / 2.))
    } else {
        ((from[0], from[1] + h / 2.), (to[0] + w, to[1] + h / 2.))
    }
}
fn draw_arrow(start: Point<Pixels>, end: Point<Pixels>, tint: gpui_kit::Hsla, window: &mut Window) {
    let (dx, dy) = (f32::from(end.x - start.x), f32::from(end.y - start.y));
    let length = dx.hypot(dy);
    if length < 2. {
        return;
    }
    let (ux, uy) = (dx / length, dy / length);
    let neck = end - point(px(ux * 9.), px(uy * 9.));
    let mut line = PathBuilder::stroke(px(1.5));
    line.move_to(start);
    line.line_to(neck);
    if let Ok(path) = line.build() {
        window.paint_path(path, tint);
    }
    let mut head = PathBuilder::fill();
    head.move_to(end);
    head.line_to(neck + point(px(-uy * 4.5), px(ux * 4.5)));
    head.line_to(neck + point(px(uy * 4.5), px(-ux * 4.5)));
    head.close();
    if let Ok(path) = head.build() {
        window.paint_path(path, tint);
    }
}

fn details(ui: &mut Ui) -> AnyElement {
    let editor = &ui.app.flow_editor;
    let choices: Vec<_> = editor
        .flow
        .nodes
        .iter()
        .map(|node| (Some(node.id.clone()), editor.name_of(node)))
        .collect();
    let selected = editor
        .flow
        .nodes
        .iter()
        .find(|node| node.id == editor.selected)
        .map(|node| (node.id.clone(), node.id == editor.flow.start));
    let requests = editor.requests.clone();
    let result = editor.result.clone();
    let (profile, profiles) = (editor.flow.profile.clone(), editor.profiles.clone());
    let mut panel = col();
    if let Some((id, start)) = selected {
        let node = Lens::new(move |app| app.flow_editor.flow.nodes.iter_mut().find(|n| n.id == id));
        let request = ui.select("Request", requests.clone(), lens!(node, request_id));
        let edges = |label: &str| {
            let mut edges = vec![(None, label.to_owned())];
            edges.extend(choices.clone());
            edges
        };
        let success = ui.select("On success", edges("End the flow"), lens!(node, success));
        let failure = ui.select("On failure", edges("End the flow"), lens!(node, failure));
        panel = panel
            .child(ui.heading("Selected step"))
            .child(ui.labelled("Request", row().child(request)))
            .child(ui.labelled("On success", row().child(success)))
            .child(ui.labelled("On failure", row().child(failure)))
            .child(
                row()
                    .gap_2()
                    .child(enabled(
                        ui.button("Start here", |app, _, _| {
                            let editor = &mut app.flow_editor;
                            editor.flow.start.clone_from(&editor.selected);
                        }),
                        !start,
                    ))
                    .child(ui.button("Delete step", |app, _, _| app.flow_editor.delete_selected())),
            );
    } else {
        panel = panel.child(ui.heading("Steps")).child(ui.hint(
            "Pick a step to choose its request and what comes next. Green arrows follow a success, red ones a failure.",
        ));
    }
    let steps = ui.number("Most steps", 1..=1000, lens!(flow_editor.flow.max_steps));
    let seconds = ui.number(
        "Most seconds",
        1..=3600,
        lens!(flow_editor.flow.duration_seconds),
    );
    let mut known = vec![(profile.id.clone(), profile.name.clone())];
    known.extend(
        profiles
            .iter()
            .filter(|other| other.id != profile.id)
            .map(|other| (other.id.clone(), other.name.clone())),
    );
    let run_profile = ui.choose("Run profile", &profile.id, known, |app, id| {
        let editor = &mut app.flow_editor;
        if let Some(profile) = editor.profiles.iter().find(|profile| profile.id == id) {
            editor.flow.profile = profile.clone();
        }
    });
    panel = panel
        .child(row().child(enabled(
            ui.button("Add step", |app, _, _| app.flow_editor.add_node())
                .icon(IconName::Plus),
            !requests.is_empty(),
        )))
        .child(div().pt_2().child(ui.heading("Limits")))
        .child(
            row()
                .gap_3()
                .child(ui.labelled("Most steps", steps))
                .child(ui.labelled("Most seconds", seconds)),
        )
        .child(div().pt_2().child(ui.heading("Run profile")))
        .child(ui.hint(
            "Supplies the collection, environment and data. A step succeeds when its checks pass or, without checks, on HTTP 2xx.",
        ))
        .child(row().child(run_profile))
        .child(
            row()
                .gap_2()
                .flex_wrap()
                .child(ui.button("Load saved profiles", |app, _, _| {
                    match automation::profiles(&storage::get_app_data_dir()) {
                        Ok(profiles) => app.flow_editor.profiles = profiles,
                        Err(error) => app.flow_editor.result = error.to_string(),
                    }
                }))
                .child(ui.button("Refresh request names", |app, _, _| {
                    app.flow_editor.reload_requests();
                })),
        );
    if !result.is_empty() {
        let viewer = ui.viewer("Flow result", "json", 220., result);
        panel = panel
            .child(div().pt_2().child(ui.heading("Result")))
            .child(viewer);
    }
    ui.page("flow-details", panel)
}
