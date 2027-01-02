//! The collections tree: open, search, arrange by dragging, and act on every item.
use super::{kit::*, theme::colour};
use crate::{
    app::{method_tag, Action, DragRequestPayload, RustApiApp},
    models::*,
};
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        label::Label,
        Icon, Sizable,
    },
    div,
    prelude::*,
    px, AnyElement, Context, Div, DragMoveEvent, FontWeight, Render, Role, SharedString, Stateful,
    Window,
};

/// Where a dragged request would land if it were let go now.
#[derive(Clone, Debug, PartialEq)]
pub enum DropSpot {
    /// Next to this request.
    Beside { id: String, below: bool },
    /// Last in this collection or folder.
    Into(String),
}
/// One parent in the tree: a collection, or a folder inside it.
#[derive(Clone)]
struct Parent {
    collection: String,
    folder: Option<String>,
}
impl Parent {
    fn id(&self) -> &str {
        self.folder.as_deref().unwrap_or(&self.collection)
    }
}

struct DragPreview(DragRequestPayload);
impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = super::theme::palette(cx);
        row()
            .px_2()
            .py_1()
            .gap_2()
            .rounded(px(6.))
            .border_1()
            .border_color(colour(p.ember))
            .bg(colour(p.raised))
            .text_color(colour(p.ink))
            .text_size(px(13.))
            .child(
                Label::new(method_tag(&self.0.method))
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(11.))
                    .text_color(colour(p.method(&self.0.method))),
            )
            .child(Label::new(self.0.request_name.clone()))
    }
}

fn act(label: &str, action: Action) -> MenuItem {
    MenuItem::new(label, move |app, window, cx| {
        app.run(action.clone(), window, cx)
    })
}
fn collection_menu(id: &str) -> Vec<MenuItem> {
    let id = || id.to_owned();
    vec![
        act("Add request", Action::Add(id(), None)),
        act("Add folder", Action::NewFolder(id(), None)),
        act("Collection settings", Action::Edit(id(), None)),
        MenuItem::Separator,
        act("Export (redacted)", Action::Export(id())),
        act("Export v2.1 (redacted)", Action::ExportPortable(id())),
        act("Export v3 directory (redacted)", Action::ExportV3(id())),
        act(
            "Export including credentials",
            Action::ExportCredentials(id()),
        ),
        MenuItem::Separator,
        act("Delete collection", Action::DeleteCollection(id())).danger(),
    ]
}
fn folder_menu(parent: &Parent, folder: &str) -> Vec<MenuItem> {
    let c = || parent.collection.clone();
    let f = || folder.to_owned();
    vec![
        act("Add request", Action::Add(c(), Some(f()))),
        act("Add folder", Action::NewFolder(c(), Some(f()))),
        act("Rename", Action::Rename(c(), f(), true)),
        act("Folder settings", Action::Edit(c(), Some(f()))),
        MenuItem::Separator,
        act("Move folder", Action::MoveFolder(c(), f())),
        act(
            "Move up",
            Action::Reorder(c(), parent.folder.clone(), f(), true),
        ),
        act(
            "Move down",
            Action::Reorder(c(), parent.folder.clone(), f(), false),
        ),
        MenuItem::Separator,
        act("Delete folder", Action::DeleteFolder(c(), f())).danger(),
    ]
}
fn request_menu(parent: &Parent, request: &str) -> Vec<MenuItem> {
    let c = || parent.collection.clone();
    let r = || request.to_owned();
    vec![
        act("Rename", Action::Rename(c(), r(), false)),
        act("Duplicate", Action::Duplicate(c(), r())),
        MenuItem::Separator,
        act("Move to folder or collection", Action::Move(c(), r())),
        act(
            "Move up",
            Action::Reorder(c(), parent.folder.clone(), r(), true),
        ),
        act(
            "Move down",
            Action::Reorder(c(), parent.folder.clone(), r(), false),
        ),
        MenuItem::Separator,
        act("Delete request", Action::Delete(c(), r())).danger(),
    ]
}

pub fn view(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let search = ui
        .input("Search requests", "Search requests", lens!(search))
        .prefix(
            Icon::new(IconName::Search)
                .size(px(14.))
                .text_color(ui.dim()),
        )
        .cleanable(true);
    let active = ui
        .app
        .tab_manager
        .active_tab()
        .filter(|tab| tab.collection_id.is_some())
        .map(|tab| tab.request.id.clone());
    let mut tree = Tree {
        search: ui.app.search.trim().to_lowercase(),
        active,
        rows: vec![],
    };
    let collections = std::mem::take(&mut ui.app.collections);
    for collection in &collections {
        tree.collection(ui, collection);
    }
    let none = collections.is_empty();
    ui.app.collections = collections;
    let new = |app: &mut RustApiApp| {
        app.show_new_collection = true;
        app.view.focus = Some("dialog/modal/Collection name".into());
    };
    let body = if none {
        let create = ui.scoped("empty", |ui| {
            ui.button("Create a collection", move |app, _, _| new(app))
        });
        ui.empty(
            "No collections yet",
            "A collection keeps related requests together, with their shared variables and sign-in.",
            Some(create.into_any_element()),
        )
        .into_any_element()
    } else if tree.rows.is_empty() {
        ui.empty(
            "No matching requests",
            "Search looks at names and URLs.",
            None,
        )
        .into_any_element()
    } else {
        scroller("collections", col().px_1p5().pb_4().children(tree.rows))
    };
    col()
        .size_full()
        .bg(colour(p.panel))
        .child(
            row()
                .flex_none()
                .h(px(36.))
                .pl_3()
                .pr_1p5()
                .justify_between()
                .child(ui.heading("Collections"))
                .child(ui.icon_button(IconName::Plus, "New collection", move |app, _, _| new(app))),
        )
        .child(div().flex_none().px_2().pb_2().child(search))
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

struct Tree {
    search: String,
    active: Option<String>,
    rows: Vec<AnyElement>,
}
impl Tree {
    fn matches(&self, request: &ApiRequest) -> bool {
        self.search.is_empty()
            || format!("{} {}", request.name, request.url)
                .to_lowercase()
                .contains(&self.search)
    }
    fn any_match(&self, requests: &[ApiRequest], folders: &[Folder]) -> bool {
        self.search.is_empty()
            || requests.iter().any(|r| self.matches(r))
            || folders
                .iter()
                .any(|f| self.any_match(&f.requests, &f.folders))
    }
    fn collection(&mut self, ui: &Ui, c: &Collection) {
        if !self.any_match(&c.requests, &c.folders) {
            return;
        }
        let parent = Parent {
            collection: c.id.clone(),
            folder: None,
        };
        let open = self.header(ui, &parent, &c.name, 0, collection_menu(&c.id));
        if open {
            self.children(ui, &parent, 1, &c.requests, &c.folders, &c.order);
        }
    }
    /// A collection or folder row. Returns whether its content is shown.
    fn header(
        &mut self,
        ui: &Ui,
        parent: &Parent,
        name: &str,
        depth: usize,
        menu: Vec<MenuItem>,
    ) -> bool {
        let p = ui.palette();
        let key = format!("tree/{}", parent.id());
        let open = !self.search.is_empty() || ui.is_open(&key, true);
        let folder = parent.folder.is_some();
        let icon = match (folder, open) {
            (false, _) => IconName::Inbox,
            (true, true) => IconName::FolderOpen,
            (true, false) => IconName::Folder,
        };
        let item = tree_row(&key, name, depth)
            .aria_expanded(open)
            .on_click(ui.toggle(&key, open))
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(px(13.))
                .text_color(ui.dim()),
            )
            .child(Icon::new(icon).size(px(14.)).text_color(ui.dim()))
            .child(
                Label::new(name.to_owned())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(!folder, |label| label.font_weight(FontWeight::SEMIBOLD)),
            )
            .child(more_button(ui, &key, name, menu.clone()));
        let item = drop_into(ui, item, parent, p.ember);
        self.rows.push(ui.with_context_menu(item, menu));
        open
    }
    fn children(
        &mut self,
        ui: &Ui,
        parent: &Parent,
        depth: usize,
        requests: &[ApiRequest],
        folders: &[Folder],
        order: &[String],
    ) {
        let siblings = child_order(requests, folders, order);
        for (index, id) in siblings.iter().enumerate() {
            if let Some(request) = requests.iter().find(|r| &r.id == id) {
                if self.matches(request) {
                    self.request(ui, parent, depth, request, siblings.get(index + 1));
                }
            } else if let Some(folder) = folders.iter().find(|f| &f.id == id) {
                if !self.any_match(&folder.requests, &folder.folders) {
                    continue;
                }
                let inside = Parent {
                    collection: parent.collection.clone(),
                    folder: Some(folder.id.clone()),
                };
                let menu = folder_menu(parent, &folder.id);
                if self.header(ui, &inside, &folder.name, depth, menu) {
                    self.children(
                        ui,
                        &inside,
                        depth + 1,
                        &folder.requests,
                        &folder.folders,
                        &folder.order,
                    );
                }
            }
        }
        if requests.is_empty() && folders.is_empty() {
            let id = SharedString::from(format!("empty/{}", parent.id()));
            let area = row()
                .id(id)
                .h(px(26.))
                .pl(indent(depth))
                .rounded(px(5.))
                .child(ui.hint(if parent.folder.is_some() {
                    "Empty folder"
                } else {
                    "Empty. Drop requests here."
                }));
            self.rows
                .push(drop_into(ui, area, parent, ui.palette().ember).into_any_element());
        }
    }
    fn request(
        &mut self,
        ui: &Ui,
        parent: &Parent,
        depth: usize,
        request: &ApiRequest,
        next: Option<&String>,
    ) {
        let p = ui.palette();
        let selected = self.active.as_deref() == Some(&request.id);
        let key = format!("request/{}", request.id);
        let menu = request_menu(parent, &request.id);
        let payload = DragRequestPayload {
            source_collection_id: parent.collection.clone(),
            request_id: request.id.clone(),
            request_name: request.name.clone(),
            method: request.method.clone(),
        };
        let open = Action::Open(parent.collection.clone(), Box::new(request.clone()));
        let spot = ui.app.view.drop.as_ref().and_then(|spot| match spot {
            DropSpot::Beside { id, below } if *id == request.id => Some(*below),
            _ => None,
        });
        let (hover, dropped) = (request.id.clone(), request.id.clone());
        let (target, next) = (parent.clone(), next.cloned());
        let label = format!("{} {}", request.method.as_str(), request.name);
        let item = tree_row(&key, &label, depth)
            .aria_selected(selected)
            .when(selected, |item| item.bg(colour(p.selected)))
            .on_click(ui.on(move |app, window, cx| app.run(open.clone(), window, cx)))
            .on_drag(payload, |payload, _, _, cx| {
                cx.new(|_| DragPreview(payload.clone()))
            })
            .on_drag_move(ui.cx.listener(
                move |app, event: &DragMoveEvent<DragRequestPayload>, _, cx| {
                    let inside = event.bounds.contains(&event.event.position);
                    // The upper half of a row inserts before it, the lower half after it.
                    let below = event.event.position.y > event.bounds.center().y;
                    let spot = DropSpot::Beside {
                        id: hover.clone(),
                        below,
                    };
                    let own = event.drag(cx).request_id == hover;
                    app.hover_drop(spot, inside && !own, cx);
                },
            ))
            .on_drop(
                ui.cx
                    .listener(move |app, payload: &DragRequestPayload, window, cx| {
                        let below = matches!(
                            app.view.drop.take(),
                            Some(DropSpot::Beside { below: true, .. })
                        );
                        let before = if below {
                            next.clone()
                        } else {
                            Some(dropped.clone())
                        };
                        if payload.request_id != dropped {
                            app.run(
                                Action::MoveTo(
                                    payload.source_collection_id.clone(),
                                    payload.request_id.clone(),
                                    target.collection.clone(),
                                    target.folder.clone(),
                                    before,
                                ),
                                window,
                                cx,
                            );
                        }
                        cx.notify();
                    }),
            )
            .children(spot.map(|below| {
                div()
                    .absolute()
                    .left(indent(depth))
                    .right_0()
                    .h(px(2.))
                    .bg(colour(p.ember))
                    .map(|line| if below { line.bottom_0() } else { line.top_0() })
            }))
            .child(
                ui.mono(method_tag(&request.method))
                    .flex_none()
                    .w(px(42.))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(colour(p.method(&request.method))),
            )
            .child(
                Label::new(request.name.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(more_button(ui, &key, &request.name, menu.clone()));
        self.rows.push(ui.with_context_menu(item, menu));
        for example in &request.examples {
            let try_it = Action::TryExample(
                Box::new(example.clone()),
                Some((parent.collection.clone(), request.id.clone())),
            );
            let row = tree_row(
                &format!("example/{}", example.id),
                &format!("Example: {}", example.name),
                depth + 1,
            )
            .on_click(ui.on(move |app, window, cx| app.run(try_it.clone(), window, cx)))
            .child(
                Icon::new(IconName::FileText)
                    .size(px(13.))
                    .text_color(ui.dim()),
            )
            .child(ui.hint(example.name.clone()).flex_1().min_w_0().truncate());
            self.rows
                .push(gpui_kit::TestSupportExt::test_support(row).into_any_element());
        }
    }
}

fn indent(depth: usize) -> gpui_kit::Pixels {
    px(6. + 14. * depth as f32)
}
fn tree_row(id: &str, label: &str, depth: usize) -> Stateful<Div> {
    pressable(
        SharedString::from(id.to_owned()),
        label.to_owned(),
        Role::Button,
    )
    .relative()
    .group(SharedString::from(id.to_owned()))
    .flex_none()
    .h(px(28.))
    .pl(indent(depth))
    .pr_1()
    .gap_1p5()
}
/// The same menu as a right click, for those who look for a button.
fn more_button(ui: &Ui, group: &str, name: &str, menu: Vec<MenuItem>) -> Div {
    let button = Button::new(SharedString::from(format!("more/{group}")))
        .icon(IconName::Ellipsis)
        .ghost()
        .xsmall()
        .compact()
        .tab_stop(false)
        .accessibility_label(format!("Actions for {name}"));
    div()
        .flex_none()
        .invisible()
        .group_hover(SharedString::from(group.to_owned()), |style| {
            style.visible()
        })
        .child(ui.menu(button, menu))
}
/// Lets a request be dropped into `parent`, and outlines it while one hovers.
fn drop_into(ui: &Ui, item: Stateful<Div>, parent: &Parent, ember: u32) -> Stateful<Div> {
    let here = DropSpot::Into(parent.id().to_owned());
    let hovered = ui.app.view.drop.as_ref() == Some(&here);
    let (hover, target) = (parent.clone(), parent.clone());
    item.on_drag_move(ui.cx.listener(
        move |app, event: &DragMoveEvent<DragRequestPayload>, _, cx| {
            let inside = event.bounds.contains(&event.event.position);
            let welcome = !app.is_directly_in(event.drag(cx), &hover);
            app.hover_drop(DropSpot::Into(hover.id().to_owned()), inside && welcome, cx);
        },
    ))
    .on_drop(
        ui.cx
            .listener(move |app, payload: &DragRequestPayload, window, cx| {
                app.view.drop = None;
                if !app.is_directly_in(payload, &target) {
                    app.run(
                        Action::MoveTo(
                            payload.source_collection_id.clone(),
                            payload.request_id.clone(),
                            target.collection.clone(),
                            target.folder.clone(),
                            None,
                        ),
                        window,
                        cx,
                    );
                }
                cx.notify();
            }),
    )
    .border_1()
    .border_color(if hovered {
        colour(ember)
    } else {
        gpui_kit::transparent_black()
    })
}
impl RustApiApp {
    fn hover_drop(&mut self, spot: DropSpot, inside: bool, cx: &mut Context<Self>) {
        let next = if inside {
            Some(spot)
        } else if self
            .view
            .drop
            .as_ref()
            .is_some_and(|now| now.same_place(&spot))
        {
            None
        } else {
            return;
        };
        if self.view.drop != next {
            self.view.drop = next;
            cx.notify();
        }
    }
    fn is_directly_in(&self, payload: &DragRequestPayload, parent: &Parent) -> bool {
        let Some(c) = self
            .collections
            .iter()
            .find(|c| c.id == parent.collection && c.id == payload.source_collection_id)
        else {
            return false;
        };
        let requests = match &parent.folder {
            None => &c.requests,
            Some(id) => match find_folder(&c.folders, id) {
                Some(folder) => &folder.requests,
                None => return false,
            },
        };
        requests.iter().any(|r| r.id == payload.request_id)
    }
}
impl DropSpot {
    fn same_place(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Beside { id: a, .. }, Self::Beside { id: b, .. }) => a == b,
            _ => self == other,
        }
    }
}
fn find_folder<'a>(folders: &'a [Folder], id: &str) -> Option<&'a Folder> {
    folders.iter().find_map(|folder| {
        if folder.id == id {
            Some(folder)
        } else {
            find_folder(&folder.folders, id)
        }
    })
}
