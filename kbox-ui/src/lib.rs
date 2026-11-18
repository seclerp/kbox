//! kbox's GPUI views. The desktop shell calls [`init`] and opens a [`Workspace`] window.

mod app_state;
pub mod commands;
pub mod dispatchers;
pub mod gpui;
mod log_panel;
mod model;
mod outputs_panel;
mod source_editor;
mod status_line;
mod str_util;
pub mod theme;
mod workspace;

pub use app_state::AppState;
pub use commands::{Command, CommandDispatcher, CompileCommand};
pub use dispatchers::{DispatchError, Dispatchers, Handle};
pub use log_panel::LogPanel;
pub use model::DaemonModel;
pub use outputs_panel::OutputsPanel;
pub use source_editor::{Diagnostics, SourceEditor};
pub use status_line::StatusLine;
pub use workspace::Workspace;

/// Initializes GPUI Kit, Tokio runtime, the kbox theme and key bindings. Call once, before opening a window.
pub fn init(cx: &mut gpui_kit::App) {
    gpui::gpui_tokio::init(cx);
    dispatchers::Dispatchers::install(cx);
    commands::CommandDispatcher::init(cx);
    gpui_kit::init(cx);
    theme::init(cx);
    workspace::bind_keys(cx);
}
