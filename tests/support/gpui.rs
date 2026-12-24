//! Drives the real window in tests: finds controls by the name a screen reader would
//! announce, and works them with pointer and keyboard events.
use crate::app::RustApiApp;
use gpui_kit::{
    base::{
        test_support::{snapshots, texts, ElementSnapshot},
        Root,
    },
    point,
    prelude::*,
    px, size,
    test::{TestEventExt, TestWindowExt},
    AnyWindowHandle, App, Bounds, Entity, InputEvent as _, MouseButton, Pixels, Point, Role,
    TestAppContext, Window,
};
use std::{
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

static PROFILE_LOCK: Mutex<()> = Mutex::new(());

/// A workspace of its own for one test. Only one exists at a time, as the location is
/// kept in the process environment.
pub struct Profile {
    pub directory: tempfile::TempDir,
    _lock: MutexGuard<'static, ()>,
}
impl Profile {
    pub fn new() -> Self {
        let lock = PROFILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let directory = tempfile::tempdir().unwrap();
        std::env::set_var("RUSTAPI_DATA_DIR", directory.path());
        rustapi::storage::init_storage().unwrap();
        Self {
            directory,
            _lock: lock,
        }
    }
    pub fn path(&self) -> &std::path::Path {
        self.directory.path()
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        std::env::remove_var("RUSTAPI_DATA_DIR");
    }
}

pub struct Harness {
    pub cx: TestAppContext,
    pub window: AnyWindowHandle,
    pub app: Entity<RustApiApp>,
}
impl Harness {
    pub fn new(cx: &TestAppContext, app: RustApiApp) -> Self {
        Self::sized(cx, app, 1600., 1400.)
    }
    pub fn sized(cx: &TestAppContext, app: RustApiApp, width: f32, height: f32) -> Self {
        let mut cx = cx.clone();
        cx.update(gpui_kit::init);
        let mut entity = None;
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            let view = cx.new(|cx| {
                let mut app = app;
                app.attach(window, cx);
                app
            });
            entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let mut harness = Self {
            cx,
            window: window.into(),
            app: entity.unwrap(),
        };
        // Focus only comes and goes in the window in front.
        harness.on_window(|window, _| window.activate_window());
        harness.refresh();
        harness
    }
    pub fn on_window<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self
            .cx
            .update_window(self.window, |_, window, cx| act(window, cx))
            .expect("the window is open");
        self.cx.run_until_parked();
        result
    }
    /// Draws until what the last event changed has settled.
    pub fn refresh(&mut self) {
        for _ in 0..3 {
            self.on_window(|window, cx| {
                window.refresh();
                window.render_frame(cx);
            });
        }
    }
    /// Reads from the app.
    pub fn read<R>(&self, read: impl FnOnce(&RustApiApp) -> R) -> R {
        self.cx.read(|cx| read(self.app.read(cx)))
    }
    /// Changes the app behind the interface's back, then draws the result.
    pub fn update<R>(&mut self, change: impl FnOnce(&mut RustApiApp) -> R) -> R {
        let app = self.app.clone();
        let result = self.cx.update(|cx| {
            app.update(cx, |app, cx| {
                cx.notify();
                change(app)
            })
        });
        self.refresh();
        result
    }
    /// The active tab's request.
    pub fn request(&self) -> rustapi::models::ApiRequest {
        self.read(|app| app.tab_manager.active_tab().unwrap().request.clone())
    }
    pub fn modified(&self) -> bool {
        self.read(|app| app.tab_manager.active_tab().unwrap().is_modified)
    }

    // ---- Looking --------------------------------------------------------------------
    /// The controls called `name`, top to bottom. An open menu or dialog hides the rest.
    pub fn named(&mut self, name: &str) -> Vec<ElementSnapshot> {
        let mut found = self.on_window(|window, _| {
            let all = snapshots(window);
            let dialog = all
                .iter()
                .find(|e| e.role() == Some(Role::Dialog) && e.visible())
                .map(|e| e.path().to_vec());
            let mut found: Vec<_> = all
                .into_iter()
                .filter(|e| e.label() == Some(name) && e.bounds().size.width > px(0.))
                .filter(|e| e.role() != Some(Role::Dialog))
                .collect();
            if found.iter().any(is_menu_item) {
                found.retain(is_menu_item);
            } else if let Some(dialog) = dialog {
                found.retain(|e| e.path().starts_with(&dialog));
            }
            found
        });
        found.sort_by_cached_key(|e| (e.bounds().origin.y, e.bounds().origin.x, e.path().len()));
        // Composite controls may report the same place twice, once per layer.
        found.dedup_by(|a, b| a.bounds() == b.bounds());
        found
    }
    pub fn find(&mut self, name: &str) -> ElementSnapshot {
        self.find_n(name, 0)
    }
    pub fn find_n(&mut self, name: &str, index: usize) -> ElementSnapshot {
        if let Some(found) = self.named(name).into_iter().nth(index) {
            return found;
        }
        let known: Vec<_> = self.on_window(|window, _| {
            snapshots(window)
                .iter()
                .filter_map(|e| e.label().map(String::from))
                .collect()
        });
        panic!(
            "No control {name:?} #{index}. Controls: {known:?}. Text: {:?}. Messages: {:?}",
            self.text(),
            self.read(|app| (app.error.clone(), app.notice.clone()))
        );
    }
    /// Every piece of text on screen.
    pub fn text(&mut self) -> Vec<String> {
        self.on_window(|window, _| {
            texts(window)
                .iter()
                .filter(|t| t.visible())
                .map(|t| t.text().to_owned())
                .collect()
        })
    }
    /// Whether some text, or the name or value of a control, contains `text`.
    pub fn sees(&mut self, text: &str) -> bool {
        self.text().iter().any(|t| t.contains(text))
            || self.on_window(|window, _| {
                snapshots(window).iter().any(|e| {
                    e.visible()
                        && (e.label().is_some_and(|l| l.contains(text))
                            || e.value().is_some_and(|v| v.contains(text)))
                })
            })
    }
    pub fn has(&mut self, name: &str) -> bool {
        !self.named(name).is_empty()
    }

    // ---- Doing ----------------------------------------------------------------------
    /// Scrolls a control into view and returns the middle of it.
    fn reveal(&mut self, name: &str, index: usize) -> Point<Pixels> {
        for _ in 0..80 {
            let found = self.find_n(name, index);
            let middle = found.bounds().center();
            let shown = self.surroundings(&found);
            if is_menu_item(&found) || (found.visible() && shown.contains(&middle)) {
                return middle;
            }
            // Along the left edge, where no nested editor takes the wheel for itself.
            let at = point(shown.origin.x + px(6.), shown.center().y);
            self.scroll(at, if middle.y > at.y { -80. } else { 80. });
        }
        let found = self.find_n(name, index);
        panic!(
            "Could not scroll to {name:?} #{index} at {:?}, shown within {:?}",
            found.bounds(),
            self.surroundings(&found)
        );
    }
    /// The part of the window in which nothing clips a control.
    fn surroundings(&mut self, found: &ElementSnapshot) -> Bounds<Pixels> {
        let path = found.path();
        self.on_window(|window, _| {
            let whole = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
            let mut around = snapshots(window);
            around.retain(|e| e.path().len() < path.len() && path.starts_with(e.path()));
            around.sort_by_key(|e| e.path().len());
            around
                .iter()
                .map(|e| e.bounds())
                .filter(|b| b.size.height > px(0.))
                // What wraps the control alone scrolls along with it.
                .fold(whole, |shown, b| match shown.intersect(&b) {
                    part if part.size.height > px(40.) => part,
                    _ => shown,
                })
        })
    }
    pub fn scroll(&mut self, at: Point<Pixels>, amount: f32) {
        self.on_window(|window, cx| {
            window.pointer_move(at, None, cx);
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: at,
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(amount))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
    }
    pub fn click(&mut self, name: &str) {
        self.click_n(name, 0);
    }
    pub fn click_n(&mut self, name: &str, index: usize) {
        let spot = self.reveal(name, index);
        self.press(spot, MouseButton::Left);
    }
    pub fn right_click(&mut self, name: &str) {
        let spot = self.reveal(name, 0);
        self.press(spot, MouseButton::Right);
    }
    pub fn press(&mut self, spot: Point<Pixels>, button: MouseButton) {
        self.on_window(|window, cx| {
            window.pointer_move(spot, None, cx);
            window.pointer_down(spot, button, cx);
            window.pointer_up(spot, button, cx);
        });
        self.refresh();
    }
    /// Opens the menu or list called `menu` and picks `item`.
    pub fn pick(&mut self, menu: &str, item: &str) {
        self.click(menu);
        self.click(item);
    }
    pub fn key(&mut self, key: &str) {
        self.on_window(|window, cx| window.press(key, cx));
        self.refresh();
    }
    /// Ctrl, or Command on a Mac, with `key`.
    pub fn shortcut(&mut self, key: &str) {
        self.key(&format!("secondary-{key}"));
    }
    /// Types into whatever has the focus.
    pub fn type_text(&mut self, text: &str) {
        self.on_window(|window, cx| window.input(text, cx));
        self.refresh();
    }
    /// A click that makes the window go away.
    pub fn click_and_leave(&mut self, name: &str) {
        let spot = self.reveal(name, 0);
        let _ = self.cx.update_window(self.window, |_, window, cx| {
            window.pointer_down(spot, MouseButton::Left, cx);
            window.pointer_up(spot, MouseButton::Left, cx);
        });
        self.cx.run_until_parked();
    }
    /// Replaces the text of the control called `name` by typing.
    pub fn fill(&mut self, name: &str, text: &str) {
        self.fill_n(name, 0, text);
    }
    pub fn fill_n(&mut self, name: &str, index: usize, text: &str) {
        self.click_n(name, index);
        self.shortcut("a");
        if text.is_empty() {
            self.key("backspace");
        } else {
            self.type_text(text);
        }
    }
    /// Picks `name` up and moves it to `to` in steps, as a hand would, without letting go.
    pub fn drag_hold(&mut self, name: &str, to: Point<Pixels>) {
        let start = self.find(name).bounds().center();
        self.on_window(|window, cx| {
            window.pointer_move(start, None, cx);
            window.pointer_down(start, MouseButton::Left, cx);
            // A drag starts with the first few pixels, and is measured from there.
            let nudge = start + point(px(3.), px(0.));
            window.pointer_move(nudge, Some(MouseButton::Left), cx);
            for step in 1..=8 {
                let part = step as f32 / 8.;
                let spot = start + point((to.x - start.x) * part, (to.y - start.y) * part);
                window.pointer_move(spot, Some(MouseButton::Left), cx);
            }
        });
        self.refresh();
    }
    pub fn drop_at(&mut self, spot: Point<Pixels>) {
        self.on_window(|window, cx| window.pointer_up(spot, MouseButton::Left, cx));
        self.refresh();
    }
    pub fn drag(&mut self, name: &str, to: Point<Pixels>) {
        self.drag_hold(name, to);
        self.drop_at(to);
    }
    /// Text on the clipboard.
    pub fn copied(&self) -> String {
        self.cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    }
    /// Takes in background work until `done`, for at most ten seconds.
    pub fn wait(&mut self, done: impl Fn(&RustApiApp) -> bool) {
        let limit = Instant::now() + Duration::from_secs(10);
        while !self.read(&done) {
            assert!(
                Instant::now() < limit,
                "Background work did not finish. Text: {:?}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(10));
            let app = self.app.clone();
            self.cx.update(|cx| app.update(cx, |app, _| app.poll()));
        }
        self.refresh();
    }
}
fn is_menu_item(element: &ElementSnapshot) -> bool {
    matches!(
        element.role(),
        Some(Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio)
    )
}
/// Just inside the top edge of a row, where a drop goes above it.
pub fn above(row: Bounds<Pixels>) -> Point<Pixels> {
    point(row.center().x, row.top() + px(3.))
}
pub fn below(row: Bounds<Pixels>) -> Point<Pixels> {
    point(row.center().x, row.bottom() - px(3.))
}
