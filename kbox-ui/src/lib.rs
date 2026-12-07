//! kbox's GPUI views. The desktop shell calls [`init`] and opens a [`Workspace`] window.

mod app_state;
mod args_editor;
mod commands;
mod compiler_args;
mod file_view;
mod gpui;
mod log_panel;
mod model;
mod outputs_panel;
mod source_editor;
mod status_line;
mod str_util;
mod theme;
mod workspace;

pub use app_state::AppState;
pub use workspace::Workspace;

/// Initializes GPUI Kit, Tokio runtime, the kbox theme and key bindings. Call once, before opening a window.
pub fn init(cx: &mut gpui_kit::App) {
    gpui::gpui_tokio::init(cx);
    commands::CommandDispatcher::init(cx);
    gpui_kit::init(cx);
    theme::init(cx);
    workspace::bind_keys(cx);
}
