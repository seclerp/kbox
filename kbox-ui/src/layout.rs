//! Dock layout persistence: where the layout file lives, how panels are
//! rebuilt from it, and how the state is (de)serialized.
//!
//! Explicit imports, not `use gpui_kit::*`: with the test-support feature
//! the glob includes GPUI's `test` macro, which shadows Rust's built-in
//! `#[test]` (see `log_panel.rs` for the trap).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui_kit::component::dock::{
    DockAreaState, PanelBuildContext, PanelInfo, panel_handle, register_panel,
};
use gpui_kit::{App, AppContext as _, Entity, Global, Window};

use crate::file_view::{Content, FileView, classify};
use crate::{AppState, LogPanel, OutputsPanel, SourceEditor};

/// Version of kbox's persisted dock layout. A file written with a different
/// version is discarded in favor of the default layout.
pub(crate) const LAYOUT_VERSION: usize = 1;

/// Panel names as persisted in the layout file and resolved by the panel
/// registry on load. Renaming a panel requires bumping [`LAYOUT_VERSION`],
/// because an unknown name loads as a placeholder, not the renamed panel.
pub(crate) const SOURCE_PANEL_NAME: &str = "SourceEditor";
pub(crate) const LOG_PANEL_NAME: &str = "LogPanel";
pub(crate) const OUTPUTS_PANEL_NAME: &str = "OutputsPanel";
pub(crate) const FILE_PANEL_NAME: &str = "FileView";

/// The `SourceEditor` most recently built by a panel registry builder.
///
/// A restored layout's panels are built by the registry inside
/// `DockArea::load`, not by `Workspace`, and there is no public
/// name-to-panel lookup, so the builder hands the live entity to `Workspace`
/// through this stash.
#[derive(Default)]
pub(crate) struct BuiltPanels {
    pub(crate) source: Option<Entity<SourceEditor>>,
}

impl Global for BuiltPanels {}

/// Registers builders so a persisted layout can rebuild kbox's panels.
/// `Workspace` builds the default layout through the same `build_*`
/// helpers, so both paths construct identically.
pub(crate) fn register_panels(cx: &mut App) {
    register_panel(cx, SOURCE_PANEL_NAME, |_, window, cx| {
        let source = build_source_editor(window, cx);
        cx.default_global::<BuiltPanels>().source = Some(source.clone());
        panel_handle(source)
    });
    register_panel(cx, LOG_PANEL_NAME, |_, window, cx| {
        panel_handle(build_log_panel(window, cx))
    });
    register_panel(cx, OUTPUTS_PANEL_NAME, |_, window, cx| {
        panel_handle(build_outputs_panel(window, cx))
    });
    register_panel(cx, FILE_PANEL_NAME, |context, window, cx| {
        panel_handle(build_file_view(context, window, cx))
    });
}

pub(crate) fn build_source_editor(window: &mut Window, cx: &mut App) -> Entity<SourceEditor> {
    cx.new(|cx| SourceEditor::new("main.kt", window, cx))
}

pub(crate) fn build_log_panel(window: &mut Window, cx: &mut App) -> Entity<LogPanel> {
    cx.new(|cx| LogPanel::new(window, cx))
}

pub(crate) fn build_outputs_panel(window: &mut Window, cx: &mut App) -> Entity<OutputsPanel> {
    cx.new(|cx| OutputsPanel::new(window, cx))
}

/// Rebuilds a persisted file tab. The path comes from the panel payload; the
/// contents are re-read from disk, so a file that no longer exists restores
/// as a tab with a "cannot read" message, exactly like a first open of it.
pub(crate) fn build_file_view(
    context: PanelBuildContext,
    window: &mut Window,
    cx: &mut App,
) -> Entity<FileView> {
    let path = match context.info() {
        PanelInfo::Panel(value) => value
            .get("path")
            .and_then(|path| path.as_str())
            .map(PathBuf::from),
        _ => None,
    };

    let view = cx.new(|cx| {
        let content = match &path {
            Some(path) => std::fs::read(path)
                .map_or_else(|err| Content::Unreadable(err.to_string()), classify),
            None => Content::Unreadable("the persisted tab has no path".into()),
        };
        FileView::new(path.clone().unwrap_or_default(), content, window, cx)
    });

    // Register the restored tab with the open-documents model, or the next
    // open of the same file would add a duplicate tab.
    if let Some(path) = path {
        AppState::global(cx)
            .open_documents
            .clone()
            .update(cx, |documents, _| {
                documents.track(path, view.downgrade());
            });
    }

    view
}

/// Takes the `SourceEditor` stashed by a registry builder during a
/// `DockArea::load` call.
pub(crate) fn take_built_source(cx: &mut App) -> Option<Entity<SourceEditor>> {
    cx.default_global::<BuiltPanels>().source.take()
}

/// Reads and parses the persisted layout. An `Err` for any reason (missing
/// file, invalid JSON, schema drift) means "use the default layout".
pub(crate) fn read_layout(path: &Path) -> Result<DockAreaState> {
    let json = std::fs::read_to_string(path).context("read the layout file")?;
    serde_json::from_str(&json).context("parse the layout file")
}

/// Writes the layout, creating the data directory on first run.
pub(crate) fn write_layout(path: &Path, state: &DockAreaState) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).context("create the layout directory")?;
    }
    let json = serde_json::to_string_pretty(state).context("serialize the layout")?;
    std::fs::write(path, json).context("write the layout file")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::dock::{DockPlacement, DockState, PanelState};
    use gpui_kit::px;

    #[test]
    fn layout_state_round_trips_through_the_file() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("layout.json");

        let state = sample_state();
        write_layout(&path, &state).expect("write the layout");
        let read = read_layout(&path).expect("read the layout back");
        assert_eq!(state, read);
    }

    #[test]
    fn garbage_layout_file_fails_to_parse() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("layout.json");
        std::fs::write(&path, "not json at all").expect("write garbage");
        assert!(read_layout(&path).is_err());
    }

    #[test]
    fn layout_file_parent_is_created() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("deep/nested/dir/layout.json");

        write_layout(&path, &sample_state()).expect("write the layout");
        read_layout(&path).expect("read the layout back");
    }

    fn sample_state() -> DockAreaState {
        DockAreaState {
            version: Some(LAYOUT_VERSION),
            center: PanelState::new(SOURCE_PANEL_NAME),
            left_dock: Some(DockState::new(
                PanelState::new(OUTPUTS_PANEL_NAME),
                DockPlacement::Left,
                px(256.),
                true,
            )),
            bottom_dock: Some(DockState::new(
                PanelState::new(LOG_PANEL_NAME),
                DockPlacement::Bottom,
                px(256.),
                true,
            )),
            ..Default::default()
        }
    }
}
