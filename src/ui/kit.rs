//! What every view is built from: two-way bindings to the app's state, and the small set
//! of controls that give them one look, one keyboard behaviour and one accessible name.
use super::theme::{colour, palette, Palette};
use crate::app::RustApiApp;
use gpui_kit::{
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Editor, EditorState, Input, InputEvent, InputState, Textarea, TextareaState},
        label::Label,
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
        scroll::ScrollableElement,
        ActiveTheme, Disableable, Icon, Sizable,
    },
    div,
    prelude::*,
    px, AnyElement, App, BoxShadow, ClickEvent, Context, Div, ElementId, Entity, FocusHandle,
    FontWeight, Hsla, KeyDownEvent, Role, SharedString, Stateful, Subscription, TestSupportExt,
    Window,
};
use std::{collections::HashMap, rc::Rc, str::FromStr};

type ReadText = dyn Fn(&mut RustApiApp) -> Option<String>;
type WriteText = dyn Fn(&mut RustApiApp, &str);
type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type Project<T> = dyn for<'a> Fn(&'a mut RustApiApp) -> Option<&'a mut T>;

/// A path to one value in the app's state, or nothing once that value is gone.
pub struct Lens<T: ?Sized + 'static>(Rc<Project<T>>);
impl<T: ?Sized> Clone for Lens<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T: ?Sized + 'static> Lens<T> {
    pub fn new(path: impl for<'a> Fn(&'a mut RustApiApp) -> Option<&'a mut T> + 'static) -> Self {
        Self(Rc::new(path))
    }
    pub fn get<'a>(&self, app: &'a mut RustApiApp) -> Option<&'a mut T> {
        (self.0)(app)
    }
    pub fn map<U: ?Sized + 'static>(
        &self,
        path: impl for<'a> Fn(&'a mut T) -> &'a mut U + 'static,
    ) -> Lens<U> {
        let outer = self.clone();
        Lens::new(move |app| outer.get(app).map(&path))
    }
    pub fn and_then<U: ?Sized + 'static>(
        &self,
        path: impl for<'a> Fn(&'a mut T) -> Option<&'a mut U> + 'static,
    ) -> Lens<U> {
        let outer = self.clone();
        Lens::new(move |app| outer.get(app).and_then(&path))
    }
}
impl<T: 'static> Lens<Vec<T>> {
    pub fn at(&self, index: usize) -> Lens<T> {
        self.and_then(move |items| items.get_mut(index))
    }
}
/// `lens!(field.path)` on the app, or `lens!(base, field.path)` below another lens.
macro_rules! lens {
    ($($field:ident).+) => {
        $crate::ui::kit::Lens::new(|app| Some(&mut app.$($field).+))
    };
    ($base:expr, $($field:ident).+) => {
        $base.map(|value| &mut value.$($field).+)
    };
}
pub(crate) use lens;

/// How a text control reads and writes its value.
#[derive(Clone)]
pub struct Bind {
    read: Rc<ReadText>,
    write: Rc<WriteText>,
}
impl Bind {
    pub fn new(
        read: impl Fn(&mut RustApiApp) -> Option<String> + 'static,
        write: impl Fn(&mut RustApiApp, &str) + 'static,
    ) -> Self {
        Self {
            read: Rc::new(read),
            write: Rc::new(write),
        }
    }
}
impl From<Lens<String>> for Bind {
    fn from(lens: Lens<String>) -> Self {
        let write = lens.clone();
        Self::new(
            move |app| lens.get(app).cloned(),
            move |app, text| {
                if let Some(value) = write.get(app) {
                    *value = text.into();
                }
            },
        )
    }
}

enum Control {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
    Code(Entity<EditorState>),
}
type Submit = Rc<dyn Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>)>;
/// A live text control. It keeps its cursor and undo history between frames, and is
/// dropped as soon as a frame no longer shows it.
struct Field {
    control: Control,
    bind: Bind,
    submit: Option<Submit>,
    /// The value both sides last agreed on.
    model: String,
    frame: u64,
    _events: Subscription,
}
/// View state that is worth remembering but is no part of the workspace.
#[derive(Default)]
pub struct ViewState {
    fields: HashMap<String, Field>,
    frame: u64,
    /// Sections and tree rows whose open state differs from their default.
    pub toggled: HashMap<String, bool>,
    /// Text drafts that belong to one view, such as the bulk row editor.
    pub drafts: HashMap<String, String>,
    /// The text control to focus once it is on screen.
    pub focus: Option<String>,
    /// Whether a control on this frame took the focus it had been promised.
    focused_field: bool,
    pub modal: Option<(String, FocusHandle)>,
    pub drop: Option<super::sidebar::DropSpot>,
    pub image: Option<super::response_detail::ImagePreview>,
    pub presets: super::rows::PresetEditor,
    pub catalog: Option<(String, Result<Vec<String>, String>)>,
    pub example_error: Option<(String, String)>,
    #[cfg(test)]
    names: std::cell::RefCell<std::collections::HashSet<String>>,
}
impl ViewState {
    /// Starts a frame, letting go of controls the previous one did not show.
    pub fn begin_frame(&mut self) {
        let last = self.frame;
        self.fields.retain(|_, field| field.frame == last);
        #[cfg(test)]
        self.names.get_mut().clear();
        self.frame += 1;
        self.focused_field = false;
    }
}
impl RustApiApp {
    /// Applies a change made in the interface: marks the active request as modified when it
    /// was the thing that changed, and keeps its URL and query parameters in step.
    pub(crate) fn edit<R>(&mut self, change: impl FnOnce(&mut Self) -> R) -> R {
        let json = |value: &crate::models::ApiRequest| {
            (
                serde_json::to_vec(value).unwrap_or_default(),
                value.url.clone(),
                serde_json::to_vec(&value.query_params).unwrap_or_default(),
            )
        };
        let before = self
            .tab_manager
            .active_tab()
            .map(|tab| (tab.id.clone(), json(&tab.request)));
        let result = change(self);
        if let (Some((id, old)), Some(tab)) = (before, self.tab_manager.active_tab_mut()) {
            let new = json(&tab.request);
            if tab.id == id && new.0 != old.0 {
                tab.is_modified = true;
                if new.1 != old.1 {
                    crate::http::sync_url_to_query_params(
                        &tab.request.url,
                        &mut tab.request.query_params,
                    );
                } else if new.2 != old.2 {
                    crate::http::sync_query_params_to_url(
                        &mut tab.request.url,
                        &tab.request.query_params,
                    );
                }
            }
        }
        result
    }
    fn field_event(
        &mut self,
        id: &str,
        text: SharedString,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.view.fields.get(id) else {
            return;
        };
        let (bind, submit) = (field.bind.clone(), field.submit.clone());
        match event {
            InputEvent::Change => {
                self.edit(|app| (bind.write)(app, &text));
                let model = (bind.read)(self).unwrap_or_default();
                if let Some(field) = self.view.fields.get_mut(id) {
                    field.model = model;
                }
            }
            InputEvent::PressEnter {
                secondary: true, ..
            } if !self.has_modal() => self.send_request(),
            InputEvent::PressEnter { .. } => {
                if let Some(submit) = submit {
                    submit(self, window, cx);
                }
            }
            // Text a number field could not take goes back to the value in use.
            InputEvent::Blur => {
                if let Some(Field {
                    control: Control::Line(state),
                    model,
                    ..
                }) = self.view.fields.get(id)
                {
                    if *model != text.as_ref() {
                        let (state, model) = (state.clone(), model.clone());
                        state.update(cx, |state, cx| state.set_value(model, window, cx));
                    }
                }
            }
            _ => return,
        }
        cx.notify();
    }
}

/// One entry of a dropdown or context menu.
#[derive(Clone)]
pub enum MenuItem {
    Pick {
        label: String,
        checked: bool,
        danger: bool,
        run: Submit,
    },
    Heading(String),
    Separator,
}
impl MenuItem {
    pub fn new(
        label: impl Into<String>,
        run: impl Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>) + 'static,
    ) -> Self {
        Self::Pick {
            label: label.into(),
            checked: false,
            danger: false,
            run: Rc::new(run),
        }
    }
    pub fn checked(mut self, on: bool) -> Self {
        if let Self::Pick { checked, .. } = &mut self {
            *checked = on;
        }
        self
    }
    pub fn danger(mut self) -> Self {
        if let Self::Pick { danger, .. } = &mut self {
            *danger = true;
        }
        self
    }
}
fn fill_menu(mut menu: PopupMenu, items: &[MenuItem], app: &Entity<RustApiApp>) -> PopupMenu {
    for item in items {
        menu = match item {
            MenuItem::Separator => menu.separator(),
            MenuItem::Heading(text) => menu.label(text.clone()),
            MenuItem::Pick {
                label,
                checked,
                danger,
                run,
            } => {
                let (app, run) = (app.clone(), run.clone());
                let entry = PopupMenuItem::new(label.clone())
                    .checked(*checked)
                    .on_click(move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            run(app, window, cx);
                            cx.notify();
                        });
                    });
                menu.item(if *danger { entry.danger() } else { entry })
            }
        };
    }
    menu.scrollable(items.len() > 12).max_h(px(420.))
}

/// The state a view reads and the context it draws in.
pub struct Ui<'a, 'b> {
    pub app: &'a mut RustApiApp,
    pub window: &'a mut Window,
    pub cx: &'a mut Context<'b, RustApiApp>,
    scope: String,
}
impl<'a, 'b> Ui<'a, 'b> {
    pub fn new(
        app: &'a mut RustApiApp,
        window: &'a mut Window,
        cx: &'a mut Context<'b, RustApiApp>,
    ) -> Self {
        Self {
            app,
            window,
            cx,
            scope: String::new(),
        }
    }
    pub fn palette(&self) -> &'static Palette {
        palette(self.cx)
    }
    /// Runs `view` with every control name below `name`, so names stay unique.
    pub fn scoped<R>(&mut self, name: impl AsRef<str>, view: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.scope.len();
        self.scope.push_str(name.as_ref());
        self.scope.push('/');
        let result = view(self);
        self.scope.truncate(outer);
        result
    }
    pub fn id(&self, name: impl AsRef<str>) -> String {
        format!("{}{}", self.scope, name.as_ref())
    }
    /// The identity of a control. Two alike in one frame would share their pressed state,
    /// so that neither could be clicked.
    pub fn element_id(&self, name: impl AsRef<str>) -> ElementId {
        #[cfg(test)]
        assert!(
            self.app.view.names.borrow_mut().insert(self.id(&name)),
            "Two controls are called {:?}",
            self.id(&name)
        );
        SharedString::from(self.id(name)).into()
    }
    /// A click handler. Whatever it changes in the active request counts as an edit.
    pub fn on(
        &self,
        run: impl Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>) + 'static,
    ) -> OnClick {
        Box::new(self.cx.listener(move |app, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            app.edit(|app| run(app, window, cx));
            cx.notify();
        }))
    }

    // ---- Text -----------------------------------------------------------------------
    pub fn dim(&self) -> Hsla {
        colour(self.palette().dim)
    }
    pub fn hint(&self, text: impl Into<SharedString>) -> Label {
        Label::new(text).text_color(self.dim()).text_size(px(12.))
    }
    pub fn error(&self, text: impl Into<SharedString>) -> Label {
        Label::new(text).text_color(colour(self.palette().danger))
    }
    pub fn mono(&self, text: impl Into<SharedString>) -> Label {
        Label::new(text)
            .font_family(self.cx.theme().mono_font_family.clone())
            .text_size(px(12.5))
    }

    // ---- Buttons and menus ----------------------------------------------------------
    pub fn button(
        &self,
        label: &str,
        run: impl Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>) + 'static,
    ) -> Button {
        self.plain_button(label).on_click(self.on(run))
    }
    fn plain_button(&self, label: &str) -> Button {
        Button::new(self.element_id(label))
            .label(label.to_owned())
            .outline()
            .small()
    }
    /// The one action a view is for.
    pub fn primary(
        &self,
        label: &str,
        run: impl Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>) + 'static,
    ) -> Button {
        Button::new(self.element_id(label))
            .label(label.to_owned())
            .primary()
            .small()
            .on_click(self.on(run))
    }
    /// An icon alone; `label` is its tooltip and accessible name.
    pub fn icon_button(
        &self,
        icon: IconName,
        label: &str,
        run: impl Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>) + 'static,
    ) -> Button {
        Button::new(self.element_id(label))
            .icon(icon)
            .ghost()
            .small()
            .compact()
            .tooltip(label.to_owned())
            .accessibility_label(label.to_owned())
            .on_click(self.on(run))
    }
    pub fn menu(&self, trigger: Button, items: Vec<MenuItem>) -> AnyElement {
        let app = self.cx.entity();
        trigger
            .dropdown_menu(move |menu, _, _| fill_menu(menu, &items, &app))
            .into_any_element()
    }
    pub fn with_context_menu(&self, row: Stateful<Div>, items: Vec<MenuItem>) -> AnyElement {
        let app = self.cx.entity();
        row.test_support()
            .context_menu(move |menu, _, _| fill_menu(menu, &items, &app))
            .into_any_element()
    }
    /// A choice from a short list. `name` is the accessible name; the button shows the value.
    pub fn choose<T: Clone + PartialEq + 'static>(
        &self,
        name: &str,
        current: &T,
        options: Vec<(T, String)>,
        set: impl Fn(&mut RustApiApp, T) + 'static,
    ) -> AnyElement {
        let shown = options
            .iter()
            .find(|(value, _)| value == current)
            .map_or_else(
                || format!("Choose {}", name.to_lowercase()),
                |o| o.1.clone(),
            );
        let set = Rc::new(set);
        let items = options
            .into_iter()
            .map(|(value, label)| {
                let on = value == *current;
                let set = set.clone();
                MenuItem::new(label, move |app, _, _| {
                    app.edit(|app| set(app, value.clone()));
                })
                .checked(on)
            })
            .collect();
        let trigger = Button::new(self.element_id(name))
            .label(shown.clone())
            .accessibility_label(format!("{name}: {shown}"))
            .outline()
            .small()
            .dropdown_caret(true);
        self.menu(trigger, items)
    }
    /// [`Self::choose`] bound to a value.
    pub fn select<T: Clone + PartialEq + 'static>(
        &mut self,
        name: &str,
        options: Vec<(T, String)>,
        lens: Lens<T>,
    ) -> AnyElement {
        let Some(current) = lens.get(self.app).cloned() else {
            return div().into_any_element();
        };
        self.choose(name, &current, options, move |app, value| {
            if let Some(target) = lens.get(app) {
                *target = value;
            }
        })
    }
    pub fn check(&mut self, label: &str, lens: Lens<bool>) -> Checkbox {
        let on = lens.get(self.app).is_some_and(|value| *value);
        self.check_with(label, on, move |app, on| {
            if let Some(value) = lens.get(app) {
                *value = on;
            }
        })
    }
    pub fn check_with(
        &self,
        label: &str,
        on: bool,
        set: impl Fn(&mut RustApiApp, bool) + 'static,
    ) -> Checkbox {
        Checkbox::new(self.element_id(label))
            .label(label.to_owned())
            .checked(on)
            .on_click(self.cx.listener(move |app, on: &bool, _, cx| {
                app.edit(|app| set(app, *on));
                cx.notify();
            }))
    }

    // ---- Text controls --------------------------------------------------------------
    fn field(
        &mut self,
        id: &str,
        bind: Bind,
        submit: Option<Submit>,
        create: impl FnOnce(&str, &mut Window, &mut Context<RustApiApp>) -> (Control, Subscription),
    ) {
        let value = (bind.read)(self.app).unwrap_or_default();
        let frame = self.app.view.frame;
        if !self.app.view.fields.contains_key(id) {
            let (control, events) = create(&value, self.window, self.cx);
            self.app.view.fields.insert(
                id.into(),
                Field {
                    control,
                    bind: bind.clone(),
                    submit: None,
                    model: value.clone(),
                    frame,
                    _events: events,
                },
            );
        }
        let focus = self.app.view.focus.as_deref() == Some(id);
        if focus {
            self.app.view.focus = None;
            self.app.view.focused_field = true;
        }
        let field = self.app.view.fields.get_mut(id).expect("just inserted");
        field.bind = bind;
        field.submit = submit;
        field.frame = frame;
        let changed = field.model != value;
        let (window, cx) = (&mut *self.window, &mut *self.cx);
        macro_rules! update {
            ($state:expr) => {{
                $state.update(cx, |state, cx| {
                    if changed {
                        state.set_value(value.clone(), window, cx);
                    }
                    if focus {
                        state.focus(window, cx);
                    }
                });
            }};
        }
        if changed || focus {
            match &field.control {
                Control::Line(state) => update!(state),
                Control::Area(state) => update!(state),
                Control::Code(state) => update!(state),
            }
        }
        if changed {
            field.model = value;
        }
    }
    fn line(
        &mut self,
        label: &str,
        hint: &str,
        secret: bool,
        bind: Bind,
        submit: Option<Submit>,
    ) -> Input {
        let id = self.id(label);
        let (key, hint) = (id.clone(), hint.to_owned());
        self.field(&id, bind, submit, move |value, window, cx| {
            let state = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .masked(secret)
                    .default_value(value.to_owned())
            });
            let events = cx.subscribe_in(&state, window, move |app, state, event, window, cx| {
                let text = state.read(cx).value();
                app.field_event(&key, text, event, window, cx);
            });
            (Control::Line(state), events)
        });
        let Control::Line(state) = &self.app.view.fields[&id].control else {
            unreachable!("{id} names two kinds of control")
        };
        let input = Input::new(state)
            .id(SharedString::from(id))
            .aria_label(label.to_owned())
            .small();
        if secret {
            input.mask_toggle()
        } else {
            input
        }
    }
    /// A one-line text control. `label` is its accessible name.
    pub fn input(&mut self, label: &str, hint: &str, bind: impl Into<Bind>) -> Input {
        self.line(label, hint, false, bind.into(), None)
    }
    /// [`Self::input`] that runs `submit` on Enter.
    pub fn input_then(
        &mut self,
        label: &str,
        hint: &str,
        bind: impl Into<Bind>,
        submit: impl Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>) + 'static,
    ) -> Input {
        self.line(label, hint, false, bind.into(), Some(Rc::new(submit)))
    }
    /// A one-line control that hides what is typed.
    pub fn secret(&mut self, label: &str, hint: &str, bind: impl Into<Bind>) -> Input {
        self.line(label, hint, true, bind.into(), None)
    }
    pub fn secret_then(
        &mut self,
        label: &str,
        hint: &str,
        bind: impl Into<Bind>,
        submit: impl Fn(&mut RustApiApp, &mut Window, &mut Context<RustApiApp>) + 'static,
    ) -> Input {
        self.line(label, hint, true, bind.into(), Some(Rc::new(submit)))
    }
    /// A number kept inside `range`; anything else is dropped when the control loses focus.
    pub fn number<T>(
        &mut self,
        label: &str,
        range: std::ops::RangeInclusive<T>,
        lens: Lens<T>,
    ) -> Input
    where
        T: Copy + PartialOrd + FromStr + ToString + 'static,
    {
        let write = lens.clone();
        let bind = Bind::new(
            move |app| lens.get(app).map(|value| value.to_string()),
            move |app, text| {
                if let (Ok(value), Some(target)) = (text.trim().parse(), write.get(app)) {
                    if range.contains(&value) {
                        *target = value;
                    }
                }
            },
        );
        self.line(label, "", false, bind, None).w(px(130.))
    }
    pub fn area(
        &mut self,
        label: &str,
        hint: &str,
        rows: usize,
        bind: impl Into<Bind>,
    ) -> Textarea {
        let id = self.id(label);
        let (key, hint) = (id.clone(), hint.to_owned());
        self.field(&id, bind.into(), None, move |value, window, cx| {
            let state = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(rows, rows.max(12))
                    .placeholder(hint)
                    .default_value(value.to_owned())
            });
            let events = cx.subscribe_in(&state, window, move |app, state, event, window, cx| {
                let text = state.read(cx).value();
                app.field_event(&key, text, event, window, cx);
            });
            (Control::Area(state), events)
        });
        let Control::Area(state) = &self.app.view.fields[&id].control else {
            unreachable!("{id} names two kinds of control")
        };
        Textarea::new(state)
            .accessibility_id(id)
            .aria_label(label.to_owned())
    }
    /// A code editor with line numbers. `language` colours it; `text` leaves it plain.
    pub fn code(
        &mut self,
        label: &str,
        language: &'static str,
        height: f32,
        bind: impl Into<Bind>,
    ) -> Editor {
        let id = self.id(format!("{label}:{language}"));
        let key = id.clone();
        self.field(&id, bind.into(), None, move |value, window, cx| {
            let state = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language(language)
                    .line_number(true)
                    .folding(false)
                    .soft_wrap(true)
                    .default_value(value.to_owned())
            });
            let events = cx.subscribe_in(&state, window, move |app, state, event, window, cx| {
                let text = state.read(cx).value();
                app.field_event(&key, text, event, window, cx);
            });
            (Control::Code(state), events)
        });
        let Control::Code(state) = &self.app.view.fields[&id].control else {
            unreachable!("{id} names two kinds of control")
        };
        Editor::new(state)
            .accessibility_id(id)
            .aria_label(label.to_owned())
            .h(px(height))
    }
    /// Read-only code that can be selected and searched.
    pub fn viewer(
        &mut self,
        label: &str,
        language: &'static str,
        height: f32,
        text: String,
    ) -> Editor {
        self.code(
            label,
            language,
            height,
            Bind::new(move |_| Some(text.clone()), |_, _| {}),
        )
        .readonly(true)
    }

    // ---- Layout ---------------------------------------------------------------------
    /// A visible label above its control.
    pub fn labelled(&self, label: &str, control: impl IntoElement) -> Div {
        col()
            .gap_1()
            .child(self.hint(label.to_owned()))
            .child(control)
    }
    /// [`Self::input`] below its visible label.
    pub fn text_field(&mut self, label: &str, hint: &str, bind: impl Into<Bind>) -> Div {
        let input = self.input(label, hint, bind);
        self.labelled(label, input)
    }
    pub fn secret_field(&mut self, label: &str, hint: &str, bind: impl Into<Bind>) -> Div {
        let input = self.secret(label, hint, bind);
        self.labelled(label, input)
    }
    pub fn heading(&self, text: impl Into<SharedString>) -> Label {
        Label::new(text).font_weight(FontWeight::SEMIBOLD)
    }
    pub fn is_open(&self, name: &str, default: bool) -> bool {
        self.app
            .view
            .toggled
            .get(&self.id(name))
            .copied()
            .unwrap_or(default)
    }
    pub fn toggle(&self, name: &str, open: bool) -> OnClick {
        let id = self.id(name);
        self.on(move |app, _, _| {
            app.view.toggled.insert(id.clone(), !open);
        })
    }
    /// A part of a view that opens and closes. `name` must stay the same while `title` may
    /// carry a count.
    pub fn section(
        &mut self,
        name: &str,
        title: impl Into<SharedString>,
        default_open: bool,
        body: impl FnOnce(&mut Self) -> AnyElement,
    ) -> Div {
        let open = self.is_open(name, default_open);
        let title = title.into();
        let header = pressable(self.element_id(name), title.clone(), Role::Button)
            .aria_expanded(open)
            .on_click(self.toggle(name, open))
            .h(px(28.))
            .gap_1()
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(px(14.))
                .text_color(self.dim()),
            )
            .child(self.heading(title))
            .test_support();
        let mut section = col().gap_1().child(header);
        if open {
            let body = self.scoped(name, body);
            section = section.child(div().pl_4().pb_2().child(body));
        }
        section
    }
    /// Tabs with an underline below the current one, and an optional count.
    pub fn tabs<T: Copy + PartialEq + 'static>(
        &self,
        name: &str,
        tabs: &[(T, &'static str, usize)],
        current: T,
        set: impl Fn(&mut RustApiApp, T) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        let set = Rc::new(set);
        row()
            .id(self.element_id(name))
            .role(Role::TabList)
            .flex_wrap()
            .children(tabs.iter().map(|&(tab, label, count)| {
                let set = set.clone();
                let selected = tab == current;
                pressable(self.element_id(label), label, Role::Tab)
                    .aria_selected(selected)
                    .on_click(self.on(move |app, _, _| set(app, tab)))
                    .h(px(30.))
                    .px_2p5()
                    .gap_1p5()
                    .rounded_none()
                    .border_b_2()
                    .border_color(if selected {
                        colour(p.ember)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .child(Label::new(label).text_color(colour(if selected {
                        p.ink
                    } else {
                        p.dim
                    })))
                    .when(count > 0, |tab| {
                        tab.child(
                            Label::new(count.to_string())
                                .text_size(px(11.))
                                .px_1()
                                .rounded(px(4.))
                                .bg(colour(p.selected)),
                        )
                    })
                    .test_support()
            }))
            .into_any_element()
    }
    /// What an empty area is for and how to fill it.
    pub fn empty(&self, title: &str, hint: &str, action: Option<AnyElement>) -> Div {
        col()
            .flex_1()
            .p_6()
            .items_center()
            .justify_center()
            .gap_2()
            .child(self.heading(title.to_owned()).text_size(px(14.)))
            .child(self.hint(hint.to_owned()).text_center().max_w(px(380.)))
            .children(action.map(|action| div().pt_2().child(action)))
    }
    /// A padded, scrolling page body.
    pub fn page(&self, name: &str, content: Div) -> AnyElement {
        scroller(self.element_id(name), content.p_4().gap_3())
    }
    /// A quiet box that groups one item of a list.
    pub fn card(&self) -> Div {
        col()
            .p_3()
            .gap_2()
            .rounded(px(6.))
            .border_1()
            .border_color(colour(self.palette().line))
            .bg(colour(self.palette().panel))
    }
    /// A dialog over the whole window. Escape, the × and its own buttons close it.
    pub fn modal(
        &mut self,
        title: &str,
        width: f32,
        body: Div,
        footer: Vec<AnyElement>,
    ) -> AnyElement {
        let p = self.palette();
        let handle = match &self.app.view.modal {
            Some((open, handle)) if open == title => handle.clone(),
            _ => {
                // A new dialog takes the focus, unless one of its fields asked for it.
                let handle = self.cx.focus_handle();
                if !self.app.view.focused_field && !handle.contains_focused(self.window, self.cx) {
                    self.window.focus(&handle, self.cx);
                }
                self.app.view.modal = Some((title.into(), handle.clone()));
                handle
            }
        };
        let limit = self.window.viewport_size().height - px(80.);
        let close = self.icon_button(IconName::Close, "Close dialog", |app, _, cx| {
            app.dismiss(cx)
        });
        let dialog = col()
            .id(SharedString::from(format!("dialog/{title}")))
            .role(Role::Dialog)
            .aria_label(title.to_owned())
            .w(px(width))
            .max_w_full()
            .max_h(limit)
            .rounded(px(10.))
            .border_1()
            .border_color(colour(p.line))
            .bg(colour(p.panel))
            .shadow_lg()
            .occlude()
            .child(
                row()
                    .p_3()
                    .pl_4()
                    .justify_between()
                    .border_b_1()
                    .border_color(colour(p.line))
                    .child(self.heading(title.to_owned()).text_size(px(14.)))
                    .child(close),
            )
            .child(
                body.p_4()
                    .gap_3()
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scrollbar()
                    .id(SharedString::from(format!("dialog-body/{title}"))),
            )
            .child(
                row()
                    .p_3()
                    .gap_2()
                    .justify_end()
                    .border_t_1()
                    .border_color(colour(p.line))
                    .children(footer),
            )
            .test_support();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(self.cx.theme().overlay)
            .occlude()
            .on_key_down(self.cx.listener(|app, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    app.dismiss(cx);
                    cx.notify();
                }
            }))
            .child(gpui_kit::base::FocusTrapElement::focus_trap(
                div().child(dialog),
                SharedString::from(format!("trap/{title}")),
                &handle,
            ))
            .into_any_element()
    }
}

pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col()
}
/// Content that scrolls within the space it is given.
pub fn scroller(id: impl Into<ElementId>, content: Div) -> AnyElement {
    div()
        .id(id)
        .size_full()
        .min_h_0()
        .child(content.size_full().overflow_y_scrollbar().id("content"))
        .test_support()
        .into_any_element()
}
/// Something of our own that behaves like a button: named, reachable by keyboard, with
/// a hover layer and a visible focus ring.
pub fn pressable(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    role: Role,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(role)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .rounded(px(5.))
        .hover(|style| style.bg(gpui_kit::hsla(0., 0., 0.5, 0.14)))
        .focus_visible(|style| {
            style.shadow(vec![BoxShadow::new(
                px(0.),
                px(0.),
                gpui_kit::hsla(0.08, 0.9, 0.55, 0.9),
            )
            .inset()
            .spread_radius(px(1.5))])
        })
}
/// Turns an iterator of values into the options of a [`Ui::select`].
pub fn options<T: Clone>(values: &[T], label: impl Fn(&T) -> String) -> Vec<(T, String)> {
    values
        .iter()
        .map(|value| (value.clone(), label(value)))
        .collect()
}
/// Keeps a button from being pressed.
pub fn enabled(button: Button, on: bool) -> Button {
    button.disabled(!on)
}
