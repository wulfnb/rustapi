//! The operating system's file dialogs, in one place so tests can answer them.
use crate::app::RustApiApp;
use gpui_kit::{Context, Window};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Open,
    /// Like `Open`, for one or more files.
    Files,
    Save,
    Folder,
}
/// A dialog to show; [`Dialog::then`] shows it.
pub struct Dialog {
    kind: Kind,
    title: &'static str,
    filter: Option<(&'static str, &'static [&'static str])>,
    file_name: Option<String>,
}
fn dialog(kind: Kind, title: &'static str) -> Dialog {
    Dialog {
        kind,
        title,
        filter: None,
        file_name: None,
    }
}
pub fn open(title: &'static str) -> Dialog {
    dialog(Kind::Open, title)
}
pub fn files(title: &'static str) -> Dialog {
    dialog(Kind::Files, title)
}
pub fn save(title: &'static str) -> Dialog {
    dialog(Kind::Save, title)
}
pub fn folder(title: &'static str) -> Dialog {
    dialog(Kind::Folder, title)
}
impl Dialog {
    pub fn filter(mut self, name: &'static str, extensions: &'static [&'static str]) -> Self {
        self.filter = Some((name, extensions));
        self
    }
    /// Suggests a name for a saved file.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.file_name = Some(name.into());
        self
    }
    /// Suggests `<stem>.json` for a saved file.
    pub fn json(self, stem: &str) -> Self {
        self.filter("JSON", &["json"]).named(format!("{stem}.json"))
    }
    /// Shows the dialog without blocking the window; `then` runs only if a path was chosen.
    pub fn then(
        self,
        app: &mut RustApiApp,
        window: &mut Window,
        cx: &mut Context<RustApiApp>,
        then: impl FnOnce(&mut RustApiApp, PathBuf, &mut Window, &mut Context<RustApiApp>) + 'static,
    ) {
        self.then_all(app, window, cx, |app, paths, window, cx| {
            if let Some(path) = paths.into_iter().next() {
                then(app, path, window, cx);
            }
        });
    }
    /// [`Self::then`] with every chosen path.
    pub fn then_all(
        self,
        app: &mut RustApiApp,
        window: &mut Window,
        cx: &mut Context<RustApiApp>,
        then: impl FnOnce(&mut RustApiApp, Vec<PathBuf>, &mut Window, &mut Context<RustApiApp>)
            + 'static,
    ) {
        #[cfg(test)]
        if let Some(paths) = selection::next(self.kind) {
            if !paths.is_empty() {
                then(app, paths, window, cx);
            }
            return;
        }
        let _ = app;
        let mut native = rfd::AsyncFileDialog::new().set_title(self.title);
        if let Some((name, extensions)) = self.filter {
            native = native.add_filter(name, extensions);
        }
        if let Some(name) = self.file_name {
            native = native.set_file_name(name);
        }
        let kind = self.kind;
        cx.spawn_in(window, async move |app, cx| {
            let chosen = match kind {
                Kind::Open => native.pick_file().await.map(|file| vec![file]),
                Kind::Files => native.pick_files().await,
                Kind::Save => native.save_file().await.map(|file| vec![file]),
                Kind::Folder => native.pick_folder().await.map(|folder| vec![folder]),
            };
            let Some(chosen) = chosen else { return };
            let paths: Vec<_> = chosen.iter().map(|file| file.path().to_owned()).collect();
            let _ = app.update_in(cx, |app, window, cx| {
                then(app, paths, window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
pub use selection::Selections;
#[cfg(test)]
mod selection {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque};
    type Queue = VecDeque<(Kind, Vec<PathBuf>)>;
    thread_local! {
        static SELECTIONS: RefCell<Option<Queue>> = const { RefCell::new(None) };
    }
    /// Answers every dialog on this thread, in order, until dropped.
    pub struct Selections;
    impl Selections {
        pub fn new(values: Vec<(Kind, Vec<PathBuf>)>) -> Self {
            SELECTIONS.with_borrow_mut(|state| {
                assert!(state.is_none());
                *state = Some(values.into());
            });
            Self
        }
    }
    impl Drop for Selections {
        fn drop(&mut self) {
            let remaining = SELECTIONS.with_borrow_mut(Option::take);
            if !std::thread::panicking() {
                assert!(remaining.unwrap().is_empty(), "Unused file dialog answers");
            }
        }
    }
    pub(super) fn next(kind: Kind) -> Option<Vec<PathBuf>> {
        SELECTIONS.with_borrow_mut(|state| {
            state.as_mut().map(|queue| {
                let (expected, value) = queue.pop_front().expect("Unexpected file dialog");
                assert_eq!(expected, kind);
                value
            })
        })
    }
}
