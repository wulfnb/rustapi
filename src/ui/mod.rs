//! The desktop interface. Each file draws one place in the window from the state in
//! `crate::app`; `kit` holds the controls they share and `theme` the colours.

pub mod autocomplete;
pub mod files;
pub mod kit;
pub mod theme;

mod api_tools;
mod auth_editor;
mod automation_tools;
mod cookies;
mod dialogs;
mod dock;
mod documents;
mod examples;
mod flow_editor;
mod history;
mod platform_tools;
mod protocol_console;
mod request_editor;
pub mod response_detail;
mod response_viewer;
pub mod rows;
mod runner;
mod shell;
pub mod sidebar;
mod tabs;
mod variables;

pub use api_tools::ApiTools;
pub use dock::Dock;
pub use documents::DocumentEditor;
pub use flow_editor::FlowEditor;
pub use kit::ViewState;
pub use platform_tools::PlatformTools;
pub use protocol_console::ProtocolConsole;
pub use request_editor::RequestTab;
pub use response_viewer::ResponseTab;
pub use shell::Page;
pub use tabs::*;
pub use variables::VariablesTab;

#[cfg(test)]
#[path = "../../tests/unit/ui.rs"]
mod tests;
