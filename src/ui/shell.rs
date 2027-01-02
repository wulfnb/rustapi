//! The frame around every page: top bar, page rail, messages, and the request workbench.
use super::{
    kit::*,
    theme::{apply_theme, colour},
};
use crate::{
    app::{method_tag, quoted_path, reveal_in_file_manager, RustApiApp},
    models::{ApiRequest, AuthType},
    storage::{self, ThemeChoice},
};
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        label::Label,
        resizable::{h_resizable, resizable_panel, v_resizable, ResizablePanelGroup},
        ActiveTheme, Icon, Sizable,
    },
    div,
    prelude::*,
    px, AnyElement, Context, Div, FontWeight, KeystrokeEvent, MouseButton, Render, Role,
    SharedString, TestSupportExt, Window,
};
use std::time::Duration;

/// A place in the window, picked in the rail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Requests,
    History,
    Runner,
    Variables,
    Cookies,
    Documents,
    ApiTools,
    Protocols,
    Flows,
    Team,
}
impl Page {
    pub const ALL: [(Self, &'static str, IconName); 10] = [
        (Self::Requests, "Requests", IconName::Send),
        (Self::History, "History", IconName::Clock),
        (Self::Runner, "Runner", IconName::Play),
        (Self::Variables, "Variables", IconName::Braces),
        (Self::Cookies, "Cookies", IconName::Cookie),
        (Self::Documents, "Documents", IconName::BookOpen),
        (Self::ApiTools, "API tools", IconName::Wrench),
        (Self::Protocols, "Protocols", IconName::Radio),
        (Self::Flows, "Flows", IconName::Workflow),
        (Self::Team, "Team", IconName::Users),
    ];
}

impl RustApiApp {
    /// Connects the app to its window: theme, shortcuts, closing, and background results.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        apply_theme(self.theme, window.appearance(), cx);
        cx.observe_window_appearance(window, |app, window, cx| {
            apply_theme(app.theme, window.appearance(), cx);
        })
        .detach();
        let app = cx.weak_entity();
        let handle = window.window_handle();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == handle {
                let _ = app.update(cx, |app, cx| {
                    if app.shortcut(event, window, cx) {
                        cx.stop_propagation();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        let app = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            app.update(cx, |app, cx| {
                cx.notify();
                app.may_close()
            })
            .unwrap_or(true)
        });
        // Closing the window drops the app before the program quits; quitting from the
        // macOS menu ends the program with the window still open.
        cx.on_release(|app, _| app.persist_on_exit()).detach();
        cx.on_app_quit(|app, _| {
            app.persist_on_exit();
            async {}
        })
        .detach();
        cx.spawn(async move |app, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            let alive = app.update(cx, |app, cx| {
                if app.poll() {
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
    }
    /// Closes the window for good, once everything unsaved has been dealt with.
    pub(crate) fn quit(&mut self, window: &mut Window) {
        self.exit_pending = false;
        self.allow_exit = true;
        window.remove_window();
    }
    fn shortcut(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if key == "escape" && cx.has_active_drag() {
            self.view.drop = None;
            cx.stop_active_drag(window);
            return true;
        }
        if !modifiers.secondary(cx) || modifiers.alt || self.has_modal() {
            return false;
        }
        match (key, modifiers.shift) {
            ("o", false) => self.choose_import(window, cx),
            ("e", true) => self.export_current(window, cx),
            ("enter", false) => self.send_request(),
            ("s", false) => {
                let Some(id) = self.tab_manager.active_tab().map(|t| t.id.clone()) else {
                    return false;
                };
                self.save_tab(&id, None);
            }
            ("t" | "n", false) => self.new_request(),
            ("w", false) => {
                let Some(id) = self.tab_manager.active_tab().map(|t| t.id.clone()) else {
                    return false;
                };
                self.request_close(id);
            }
            _ => return false,
        }
        true
    }
    pub(crate) fn new_request(&mut self) {
        let mut request = ApiRequest::default();
        request.auth.auth_type = AuthType::None;
        self.tab_manager.open_tab(request, None);
        self.page = Page::Requests;
        self.view.focus = Some("url/Request URL".into());
    }
    pub(crate) fn show_page(&mut self, page: Page) {
        self.page = page;
        if page == Page::Runner && self.run_collection.is_none() {
            self.run_collection = self.collections.first().map(|c| c.id.clone());
        }
    }
    pub(crate) fn open_import(&mut self) {
        self.show_import = true;
        self.import_collection = self
            .tab_manager
            .active_tab()
            .and_then(|t| t.collection_id.clone())
            .or_else(|| self.collections.first().map(|c| c.id.clone()));
        self.import_folder = None;
    }
}

impl Render for RustApiApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view.begin_frame();
        if !cx.has_active_drag() {
            self.view.drop = None;
        }
        let mut ui = Ui::new(self, window, cx);
        let p = ui.palette();
        let top = ui.scoped("top", top_bar);
        let messages = ui.scoped("messages", |ui| messages(ui));
        let rail = ui.scoped("rail", |ui| rail(ui));
        let page = match ui.app.page {
            Page::Requests => requests_page(&mut ui),
            Page::History => super::history::page(&mut ui),
            Page::Runner => super::runner::page(&mut ui),
            Page::Variables => super::variables::page(&mut ui),
            Page::Cookies => super::cookies::page(&mut ui),
            Page::Documents => super::documents::page(&mut ui),
            Page::ApiTools => super::api_tools::page(&mut ui),
            Page::Protocols => super::protocol_console::page(&mut ui),
            Page::Flows => super::flow_editor::page(&mut ui),
            Page::Team => super::platform_tools::page(&mut ui),
        };
        let dock = super::dock::view(&mut ui);
        let status = ui.scoped("status", |ui| super::dock::status_bar(ui));
        let modal = ui.scoped("dialog", super::dialogs::view);
        if modal.is_none() && ui.app.view.modal.take().is_some() {
            // The control that opened the dialog may be gone; leave the focus nowhere odd.
            ui.window.blur(ui.cx);
        }
        div()
            .id("rustapi")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(colour(p.canvas))
            .text_color(colour(p.ink))
            .text_size(px(13.))
            .font_family(ui.cx.theme().font_family.clone())
            .child(top)
            .children(messages)
            .child(
                row().items_stretch().flex_1().min_h_0().child(rail).child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(page)
                        .children(dock),
                ),
            )
            .child(status)
            .children(modal)
    }
}

fn top_bar(ui: &mut Ui) -> AnyElement {
    let p = ui.palette();
    let workspace = storage::get_app_data_dir();
    let name = workspace.file_name().map_or_else(
        || workspace.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let shown = workspace.clone();
    let workspace_menu = ui.menu(
        Button::new("workspace")
            .label(name.clone())
            .accessibility_label(format!("Workspace: {name}"))
            .icon(IconName::Folder)
            .ghost()
            .small()
            .dropdown_caret(true),
        vec![
            MenuItem::Heading(format!("Workspace folder: {}", workspace.display())),
            MenuItem::new("Open or create workspace", |app, window, cx| {
                super::files::folder("Open or create workspace").then(
                    app,
                    window,
                    cx,
                    |app, path, window, cx| {
                        app.open_workspace(&path);
                        apply_theme(app.theme, window.appearance(), cx);
                    },
                );
            }),
            MenuItem::new("Show in file manager", move |_, _, _| {
                reveal_in_file_manager(&shown);
            }),
        ],
    );
    let mut environments = vec![(None, "No environment".to_owned())];
    environments.extend(
        ui.app
            .environments
            .iter()
            .map(|e| (Some(e.id.clone()), e.name.clone())),
    );
    let environment = ui.select("Environment", environments, lens!(active_environment_id));
    let theme = ui.app.theme;
    let theme_menu = ui.menu(
        Button::new("theme")
            .icon(IconName::Palette)
            .accessibility_label("Theme")
            .ghost()
            .small(),
        [
            (ThemeChoice::System, "Follow system"),
            (ThemeChoice::Dark, "Dark"),
            (ThemeChoice::Light, "Light"),
        ]
        .into_iter()
        .map(|(choice, label)| {
            MenuItem::new(label, move |app, window, cx| {
                app.theme = choice;
                apply_theme(choice, window.appearance(), cx);
                let saved = storage::save_app_state(&app.app_state());
                app.result(saved);
            })
            .checked(theme == choice)
        })
        .collect(),
    );
    row()
        .flex_none()
        .h(px(44.))
        .px_3()
        .gap_2()
        .bg(colour(p.panel))
        .border_b_1()
        .border_color(colour(p.line))
        .child(
            Icon::new(IconName::Zap)
                .size(px(18.))
                .text_color(colour(p.ember)),
        )
        .child(
            Label::new("RustAPI")
                .text_size(px(15.))
                .font_weight(FontWeight::BOLD),
        )
        .child(workspace_menu)
        .child(div().flex_1())
        .child(environment)
        .child(
            ui.button("Import", |app, _, _| app.open_import())
                .icon(IconName::Download),
        )
        .child(theme_menu)
        .into_any_element()
}

fn messages(ui: &Ui) -> Vec<AnyElement> {
    let p = ui.palette();
    let banner = |icon, tint, background, text: String, buttons: Vec<Button>| {
        row()
            .flex_none()
            .px_3()
            .py_2()
            .gap_2()
            .bg(colour(background))
            .border_b_1()
            .border_color(colour(p.line))
            .child(Icon::new(icon).size(px(16.)).text_color(colour(tint)))
            .child(
                div()
                    .id(SharedString::from(format!("message/{text}")))
                    .flex_1()
                    .min_w_0()
                    .max_h(px(96.))
                    .overflow_y_scroll()
                    .child(Label::new(text)),
            )
            .children(buttons)
            .into_any_element()
    };
    let mut messages = vec![];
    if let Some(error) = &ui.app.error {
        let mut buttons = vec![];
        if let Some(file) = quoted_path(error) {
            buttons.push(ui.button("Show file", move |_, _, _| reveal_in_file_manager(&file)));
        }
        buttons.push(ui.button("Dismiss", |app, _, _| app.error = None));
        messages.push(banner(
            IconName::TriangleAlert,
            p.danger,
            p.danger_surface,
            error.clone(),
            buttons,
        ));
    }
    if !ui.app.notice.is_empty() {
        messages.push(banner(
            IconName::Info,
            p.info,
            p.raised,
            ui.app.notice.clone(),
            vec![ui.button("Dismiss notice", |app, _, _| app.notice.clear())],
        ));
    }
    messages
}

fn rail(ui: &Ui) -> AnyElement {
    let p = ui.palette();
    col()
        .id("pages")
        .role(Role::Navigation)
        .flex_none()
        .w(px(78.))
        .py_2()
        .px_1()
        .gap_0p5()
        .overflow_y_scroll()
        .bg(colour(p.panel))
        .border_r_1()
        .border_color(colour(p.line))
        .children(Page::ALL.into_iter().map(|(page, label, icon)| {
            let current = ui.app.page == page;
            let ink = colour(if current { p.ink } else { p.dim });
            pressable(
                SharedString::from(format!("page/{label}")),
                label,
                Role::Button,
            )
            .aria_selected(current)
            .on_click(ui.on(move |app, _, _| app.show_page(page)))
            .relative()
            .flex_none()
            .flex_col()
            .justify_center()
            .h(px(48.))
            .gap_1()
            .when(current, |item| {
                item.bg(colour(p.selected)).child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(12.))
                        .w(px(3.))
                        .h(px(24.))
                        .rounded(px(2.))
                        .bg(colour(p.ember)),
                )
            })
            .child(Icon::new(icon).size(px(17.)).text_color(ink))
            .child(Label::new(label).text_size(px(11.)).text_color(ink))
            .test_support()
        }))
        .into_any_element()
}

fn requests_page(ui: &mut Ui) -> AnyElement {
    let sidebar = ui.scoped("sidebar", super::sidebar::view);
    let workbench = workbench(ui);
    let group: ResizablePanelGroup = h_resizable("requests")
        .child(
            resizable_panel()
                .size(px(280.))
                .size_range(px(200.)..px(520.))
                .child(sidebar),
        )
        .child(resizable_panel().child(workbench));
    div().flex_1().min_h_0().child(group).into_any_element()
}

fn tab_strip(ui: &Ui) -> AnyElement {
    let p = ui.palette();
    let manager = &ui.app.tab_manager;
    let tabs = manager.tabs.iter().enumerate().map(|(index, tab)| {
        let active = manager.active_tab_idx == Some(index);
        let (id, middle) = (tab.id.clone(), tab.id.clone());
        let close = Button::new(SharedString::from(format!("close/{id}")))
            .icon(IconName::Close)
            .ghost()
            .xsmall()
            .compact()
            .accessibility_label(format!("Close {}", tab.request.name))
            .on_click(ui.on(move |app, _, _| app.request_close(id.clone())));
        let name = if tab.request.name.is_empty() {
            "Untitled request"
        } else {
            &tab.request.name
        };
        pressable(
            SharedString::from(format!("tab/{}", tab.id)),
            tab.title(),
            Role::Tab,
        )
        .aria_selected(active)
        .on_click(ui.on(move |app, _, _| app.tab_manager.active_tab_idx = Some(index)))
        .on_mouse_down(
            MouseButton::Middle,
            ui.cx.listener(move |app, _, _, cx| {
                app.request_close(middle.clone());
                cx.notify();
            }),
        )
        .flex_none()
        .rounded_none()
        .h_full()
        .max_w(px(220.))
        .pl_3()
        .pr_1()
        .gap_1p5()
        .border_r_1()
        .border_color(colour(p.line))
        .border_t_2()
        .when(active, |t| t.bg(colour(p.canvas)))
        .child(
            ui.mono(method_tag(&tab.request.method))
                .text_size(px(10.5))
                .font_weight(FontWeight::BOLD)
                .text_color(colour(p.method(&tab.request.method))),
        )
        .child(
            Label::new(name.to_owned())
                .truncate()
                .text_color(colour(if active { p.ink } else { p.dim })),
        )
        .when(tab.is_modified, |t| {
            t.child(
                div()
                    .flex_none()
                    .size(px(7.))
                    .rounded_full()
                    .bg(colour(p.warn)),
            )
        })
        .child(close)
        .test_support()
        .into_any_element()
    });
    row()
        .flex_none()
        .h(px(36.))
        .bg(colour(p.panel))
        .border_b_1()
        .border_color(colour(p.line))
        .child(
            row()
                .id("tabs")
                .role(Role::TabList)
                .h_full()
                .min_w_0()
                .overflow_x_scroll()
                .children(tabs),
        )
        .child(div().px_1().flex_none().child(ui.icon_button(
            IconName::Plus,
            "New request",
            |app, _, _| app.new_request(),
        )))
        .into_any_element()
}

fn workbench(ui: &mut Ui) -> AnyElement {
    let strip = ui.scoped("strip", |ui| tab_strip(ui));
    let Some(tab) = ui.app.tab_manager.active_tab() else {
        let actions = row()
            .gap_2()
            .child(ui.primary("New request", |app, _, _| app.new_request()))
            .child(ui.scoped("start", |ui| {
                ui.button("Import a collection", |app, _, _| app.open_import())
            }))
            .into_any_element();
        return col()
            .size_full()
            .child(strip)
            .child(ui.empty(
                "Nothing open",
                "Pick a request on the left, start a new one, or import a collection you already have.",
                Some(actions),
            ))
            .into_any_element();
    };
    let (id, insecure) = (tab.id.clone(), !tab.request.settings.verify_tls);
    let p = ui.palette();
    let active = active_request();
    let name = ui
        .input("Request name", "Untitled request", lens!(active, name))
        .appearance(false)
        .text_size(px(16.));
    let save_id = id.clone();
    let title = row()
        .px_3()
        .pt_2()
        .gap_2()
        .child(div().flex_1().min_w_0().child(name))
        .child(ui.button("Save", move |app, _, _| {
            app.save_tab(&save_id, None);
        }))
        .child(
            ui.icon_button(IconName::SquareTerminal, "Generate code", |app, _, _| {
                app.show_code = true;
            }),
        );
    let url = super::request_editor::url_bar(ui);
    let editor = ui.scoped(format!("request/{id}"), super::request_editor::view);
    let response = ui.scoped(format!("response/{id}"), super::response_viewer::view);
    let pane = |name: &'static str, content: AnyElement| -> Div {
        div()
            .size_full()
            .child(div().size_full().child(content))
            .debug_selector(move || name.into())
    };
    let split: ResizablePanelGroup = v_resizable(SharedString::from("workbench"))
        .child(
            resizable_panel()
                .size(px(330.))
                .size_range(px(120.)..px(2000.))
                .child(pane("request", editor)),
        )
        .child(
            resizable_panel()
                .size_range(px(100.)..px(2000.))
                .child(pane("response", response)),
        );
    col()
        .size_full()
        .child(strip)
        .child(title)
        .children(insecure.then(|| {
            row()
                .mx_3()
                .mt_1()
                .px_2()
                .py_1()
                .gap_2()
                .rounded(px(5.))
                .bg(colour(p.raised))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(14.))
                        .text_color(colour(p.warn)),
                )
                .child(
                    Label::new("TLS certificate checks are off for this request")
                        .text_color(colour(p.warn)),
                )
        }))
        .child(url)
        .child(div().flex_1().min_h_0().child(split))
        .into_any_element()
}
/// The request in the active tab.
pub(super) fn active_request() -> Lens<ApiRequest> {
    Lens::new(|app| app.tab_manager.active_tab_mut().map(|tab| &mut tab.request))
}
