//! Markdown notes kept beside the collections.
use super::kit::*;
use crate::{app::RustApiApp, storage};
use gpui_kit::{
    assets::IconName,
    component::{button::ButtonVariants, label::Label, Selectable},
    div,
    prelude::*,
    px, AnyElement,
};

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct DocumentEditor {
    #[serde(default)]
    pub open: bool,
    pub name: String,
    pub text: String,
    saved: String,
    loaded_name: String,
    #[serde(skip)]
    pub error: String,
    #[serde(skip)]
    fingerprint: u64,
}
impl DocumentEditor {
    pub fn recover() -> Self {
        let root = storage::get_app_data_dir();
        let result = (|| -> anyhow::Result<Self> {
            let path = storage::owned_path(&root, &[".local", "document-draft.json"])?;
            if !path.exists() {
                return Ok(Self::default());
            }
            anyhow::ensure!(
                std::fs::metadata(&path)?.len() <= 4 * 1024 * 1024,
                "Document draft exceeds 4 MiB"
            );
            Ok(serde_json::from_slice(&std::fs::read(path)?)?)
        })();
        match result {
            Ok(mut draft) => {
                draft.fingerprint = draft.hash();
                draft
            }
            Err(error) => Self {
                error: format!("Document draft recovery failed: {error}"),
                ..Default::default()
            },
        }
    }
    fn hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (&self.name, &self.text, &self.saved, &self.loaded_name).hash(&mut hasher);
        hasher.finish()
    }
    /// Keeps an unsaved document safe from a crash.
    pub fn checkpoint(&mut self) {
        let hash = self.hash();
        if hash == self.fingerprint {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let bytes = serde_json::to_vec(self)?;
            anyhow::ensure!(
                bytes.len() <= 4 * 1024 * 1024,
                "Document draft exceeds 4 MiB"
            );
            let path = storage::owned_path(
                &storage::get_app_data_dir(),
                &[".local", "document-draft.json"],
            )?;
            rustapi::workspace::atomic_write(&path, &bytes)
        })();
        match result {
            Ok(()) => self.fingerprint = hash,
            Err(error) => self.error = format!("Document draft save failed: {error}"),
        }
    }
    fn dirty(&self) -> bool {
        self.text != self.saved || self.name != self.loaded_name
    }
    fn load(&mut self, name: String) {
        match storage::read_document(&storage::get_app_data_dir(), &name) {
            Ok(text) => {
                self.saved.clone_from(&text);
                self.text = text;
                self.name.clone_from(&name);
                self.loaded_name = name;
                self.error.clear();
            }
            Err(error) => self.error = error.to_string(),
        }
    }
    fn save(&mut self) {
        let root = storage::get_app_data_dir();
        // A new name makes a new document; it must not replace another one.
        let taken = storage::list_documents(&root).map_or(true, |names| names.contains(&self.name));
        if self.name != self.loaded_name && taken {
            self.error = "A document with this name already exists. Open it before editing.".into();
            return;
        }
        match storage::write_document(&root, &self.name, &self.text) {
            Ok(()) => {
                self.saved.clone_from(&self.text);
                self.loaded_name.clone_from(&self.name);
                self.error.clear();
            }
            Err(error) => self.error = error.to_string(),
        }
    }
}

pub fn page(ui: &mut Ui) -> AnyElement {
    let dirty = ui.app.documents.dirty();
    let mut list = col()
        .flex_none()
        .w(px(230.))
        .p_3()
        .gap_1()
        .border_r_1()
        .border_color(super::theme::colour(ui.palette().line))
        .child(
            row()
                .justify_between()
                .child(ui.heading("Documents"))
                .child(enabled(
                    ui.icon_button(IconName::Plus, "New document", |app, _, _| {
                        let editor = &mut app.documents;
                        editor.name = "WORKSPACE-README.md".into();
                        editor.loaded_name.clear();
                        editor.text.clear();
                        editor.saved.clear();
                    }),
                    !dirty,
                )),
        );
    match storage::list_documents(&storage::get_app_data_dir()) {
        Ok(names) if names.is_empty() => {
            list = list.child(ui.hint("None yet. Use + to start one."));
        }
        Ok(names) => {
            for name in names {
                let current = ui.app.documents.loaded_name == name;
                let open = name.clone();
                list = list.child(enabled(
                    ui.button(&name, move |app: &mut RustApiApp, _, _| {
                        app.documents.load(open.clone());
                    })
                    .ghost()
                    .justify_start()
                    .selected(current),
                    !dirty,
                ));
            }
        }
        Err(error) => list = list.child(ui.error(error.to_string())),
    }
    if dirty {
        list = list.child(ui.hint("Save or discard your changes to open another document."));
    }
    let name = ui.input("File name", "NOTES.md", lens!(documents.name));
    let text = ui
        .code("Document text", "markdown", 100., lens!(documents.text))
        .h(gpui_kit::relative(1.));
    let error = ui.app.documents.error.clone();
    let editor = col()
        .flex_1()
        .min_w_0()
        .p_3()
        .gap_2()
        .child(
            row()
                .gap_2()
                .child(div().w(px(300.)).child(name))
                .children(dirty.then(|| Label::new("Not saved")))
                .child(div().flex_1())
                .child(enabled(
                    ui.button("Discard changes", |app, _, _| {
                        let editor = &mut app.documents;
                        editor.text.clone_from(&editor.saved);
                        editor.name.clone_from(&editor.loaded_name);
                        editor.error.clear();
                    }),
                    dirty,
                ))
                .child(enabled(
                    ui.primary("Save document", |app, _, _| app.documents.save()),
                    dirty,
                )),
        )
        .children((!error.is_empty()).then(|| ui.error(error)))
        .child(div().flex_1().min_h_0().child(text))
        .child(ui.hint(
            "Markdown files in the workspace's documents folder. Unsaved text survives a restart; a new file name saves a copy.",
        ));
    row()
        .items_stretch()
        .flex_1()
        .min_h_0()
        .child(list)
        .child(editor)
        .into_any_element()
}
