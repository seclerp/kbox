//! kbox's GPUI views. The desktop shell calls [`init`] and opens a [`Workspace`] window.

mod app_state;
mod args_editor;
mod assets;
mod commands;
mod compiler_args;
mod file_view;
mod log_panel;
mod model;
mod outputs_panel;
mod run_panel;
mod runner;
mod source_editor;
mod status_line;
mod str_util;
mod target_selector;
#[cfg(test)]
mod test_support;
mod version_selector;

mod theme;
mod workspace;

pub use app_state::AppState;
pub use assets::Assets;
pub use workspace::Workspace;

/// Initializes GPUI Kit, the kbox theme and key bindings. Call once, before opening a window.
pub fn init(cx: &mut gpui_kit::App) {
    commands::CommandDispatcher::init(cx);
    gpui_kit::init(cx);
    theme::init(cx);
    workspace::bind_keys(cx);
}
