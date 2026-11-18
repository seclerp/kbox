use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::component::dock::{DockArea, DockPlacement, PanelId, panel_handle};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Context, Entity, WeakEntity, Window};

use crate::file_view::{Content, FileView};

/// The set of output files currently open as central tabs, and the handles an
/// [`crate::commands::OpenFileCommand`](crate::OpenFileCommand) needs to
/// place tabs: the dock area owns the tab UI, this model owns the
/// file-to-tab mapping.
///
/// One tab per path. Entries are [`WeakEntity`] handles on purpose: the dock
/// holds the only strong reference to a panel, so a closed tab drops the
/// entity and the weak handle dies — the map self-cleans without a close
/// event, and [`Self::view`] filters the corpses either way.
pub struct OpenDocumentsModel {
    dock_area: Option<Entity<DockArea>>,
    window: Option<AnyWindowHandle>,
    open_files: HashMap<PathBuf, WeakEntity<FileView>>,
}

impl Default for OpenDocumentsModel {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenDocumentsModel {
    pub fn new() -> Self {
        Self {
            dock_area: None,
            window: None,
            open_files: HashMap::new(),
        }
    }

    /// Records the dock and window [`crate::Workspace`] was built with, so
    /// commands can add tabs without a GPUI event reaching the workspace.
    /// Called once, from `Workspace::new`.
    pub fn attach(
        &mut self,
        dock_area: Entity<DockArea>,
        window: AnyWindowHandle,
        _cx: &mut Context<Self>,
    ) {
        self.dock_area = Some(dock_area);
        self.window = Some(window);
    }

    /// The window tabs are placed in; `None` until the workspace attached.
    pub fn window(&self) -> Option<AnyWindowHandle> {
        self.window
    }

    /// The dock the tabs live in; `None` until the workspace attached.
    pub fn dock_area(&self) -> Option<&Entity<DockArea>> {
        self.dock_area.as_ref()
    }

    /// Records a tab the layout restore built, so a later open of the same
    /// path focuses it instead of adding a duplicate tab.
    pub fn track(&mut self, path: PathBuf, view: WeakEntity<FileView>) {
        self.open_files.insert(path, view);
    }

    /// The open file view for `path`, if its tab is still in the dock.
    ///
    /// A live weak handle is not enough on its own — between a tab close and
    /// the next entity release the handle can still upgrade — so the dock's
    /// own registry has the final say.
    pub fn view(&self, path: &Path, cx: &App) -> Option<Entity<FileView>> {
        let view = self.open_files.get(path)?.upgrade()?;
        let id = PanelId::from(view.entity_id());
        self.dock_area.as_ref()?.read(cx).panel(id)?;
        Some(view)
    }

    /// Opens `path` as a central tab for `content`, or focuses the tab that
    /// already shows it. The dock activates whatever it adds, so a new tab
    /// comes up front; a re-open only selects the existing tab.
    pub fn open(
        &mut self,
        path: PathBuf,
        content: Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dock_area) = self.dock_area.clone() else {
            return;
        };

        if let Some(view) = self.view(&path, cx) {
            let id = PanelId::from(view.entity_id());
            dock_area.update(cx, |area, cx| area.select_panel(id, window, cx));
            return;
        }

        // Stale entry (tab closed) or first open: either way it is overwritten.
        let view = cx.new(|cx| FileView::new(path.clone(), content, window, cx));
        self.open_files.insert(path, view.downgrade());
        // Added through the presentation handle, not base's `add_panel`:
        // the bare entity docks but the tab strip cannot find a `title` on
        // it and falls back to `panel_name` ("FileView").
        dock_area.update(cx, |area, cx| {
            area.add_panel_view(panel_handle(view), DockPlacement::Center, None, window, cx)
        });
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*` here: the tests below deliberately keep every import
    // explicit (see the note in `log_panel.rs` about the glob-imported
    // `test` macro shadowing the built-in one).
    use std::path::PathBuf;

    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
    use kbox_daemon_client::service::DaemonService;
    use tempfile::tempdir;

    use crate::commands::{CommandDispatcher, OpenFileCommand};

    /// Dispatches an `OpenFileCommand` and lets it run to completion.
    fn open(cx: &mut TestAppContext, path: PathBuf) {
        cx.update(|cx| CommandDispatcher::dispatch(OpenFileCommand { path }, cx));
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn one_tab_per_file_across_close_and_reopen(cx: &mut TestAppContext) {
        // `crate::init` installs the process-global Dispatchers; serialize
        // with the dispatchers tests while this test installs and resets it.
        let _guard = crate::dispatchers::TEST_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cx.update(|cx| {
            crate::init(cx);
            crate::AppState::init(DaemonService::offline("test daemon unavailable"), None, cx);
        });
        let (window, docs) = cx.update(|cx| {
            let (window, _) = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| crate::Workspace::new(window, cx))
            })
            .expect("open test window");
            (
                window,
                cx.global::<crate::AppState>().open_documents.clone(),
            )
        });

        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("main.mjs");
        std::fs::write(&path, "console.log(42);\n").expect("write main.mjs");

        // First open creates the tab.
        open(cx, path.clone());
        let first = cx
            .update(|cx| docs.read(cx).view(&path, cx))
            .expect("tab is open");
        // Second open focuses it instead of creating another one.
        open(cx, path.clone());
        let second = cx
            .update(|cx| docs.read(cx).view(&path, cx))
            .expect("tab is still open");
        assert_eq!(first.entity_id(), second.entity_id());

        // Closing the tab unregisters the panel; the map entry dies with it.
        cx.update_window(window, |_, window, cx| {
            let view = docs
                .read(cx)
                .view(&path, cx)
                .expect("tab is open before close");
            let dock_area = docs.read(cx).dock_area().cloned().expect("dock attached");
            dock_area.update(cx, |area, cx| area.remove_panel(view, window, cx));
        })
        .expect("update test window");
        cx.run_until_parked();
        let closed = cx.update(|cx| docs.read(cx).view(&path, cx));
        assert!(closed.is_none(), "closed tab must not resolve as open");

        // Re-opening after the close builds a fresh tab.
        open(cx, path.clone());
        let third = cx
            .update(|cx| docs.read(cx).view(&path, cx))
            .expect("reopened");
        assert_ne!(first.entity_id(), third.entity_id());

        crate::dispatchers::Dispatchers::reset();
    }
}
