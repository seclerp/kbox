use std::rc::Rc;
use std::time::Duration;

use crate::layout;
use crate::source_editor::SourceEditor;
use crate::status_line::StatusLine;
use crate::{AppState, CommandDispatcher, CompileCommand};
use gpui_kit::base::v_flex;
use gpui_kit::component::{
    Icon, IconName, TitleBar,
    button::{Button, ButtonVariants},
    dock::{
        ClosePanel, DockArea, DockAreaState, DockEvent, DockLayout, DockPlacement, DockSkin,
        ToggleZoom, panel_handle,
    },
};
use gpui_kit::*;
use kbox_core::paths::layout_file_path;

/// Key context of the dock region; dock actions are bound only inside it.
const DOCK_CONTEXT: &str = "Dock";

/// Initial share of the window width given to the log panel. The splitter is user-resizable.
const LOG_WIDTH_FRACTION: f32 = 0.2;

/// Quiet period after the last layout change before the file is rewritten.
const SAVE_DEBOUNCE: Duration = Duration::from_secs(1);

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("shift-escape", ToggleZoom, Some(DOCK_CONTEXT)),
        // §5.4: ⌘W closes the active closable tab; the fixed panels refuse.
        KeyBinding::new("cmd-w", ClosePanel, Some(DOCK_CONTEXT)),
    ]);
}

/// The main window content: title bar above the dock with the OUTPUTS,
/// SOURCE and log panels.
pub struct Workspace {
    dock_area: Entity<DockArea>,
    source: Entity<SourceEditor>,
    status_line: Entity<StatusLine>,
    /// The dock skin draws tab close buttons only while this handle lives and
    /// [`DockSkin::set_close_button_visible`] was called on it.
    _skin: Rc<DockSkin>,
    /// The last layout written to disk; skips no-op writes.
    last_layout_state: Option<DockAreaState>,
    /// Pending debounced save; replacing it cancels the previous one.
    _save_layout_task: Option<Task<()>>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dock_area, skin) =
            DockSkin::dock_area("main-dock", Some(layout::LAYOUT_VERSION), window, cx);
        // File tabs are closable; the fixed panels still refuse via `closable()`.
        skin.set_close_button_visible(true, cx);
        let status_line = cx.new(StatusLine::new);

        // The persisted layout if one exists and parses; the default
        // workbench otherwise.
        let source = match Self::restore_layout(&dock_area, window, cx) {
            Some(source) => source,
            None => Self::default_layout(&dock_area, window, cx),
        };

        // Persist layout edits: debounced while running, once more at quit.
        // Attached after the initial layout is established because
        // `set_center`, `add_panel_view` and `load` all emit
        // `LayoutChanged`, and startup must not schedule a save.
        cx.subscribe_in(
            &dock_area,
            window,
            |this, dock_area, ev: &DockEvent, window, cx| {
                if let DockEvent::LayoutChanged = ev {
                    this.save_layout_later(dock_area, window, cx);
                }
            },
        )
        .detach();
        cx.on_app_quit(|this, cx| {
            // Written synchronously: only this returned future is awaited
            // during GPUI's shutdown budget, so a spawned write could be
            // cut off mid-flight.
            let state = this.dock_area.read(cx).dump(cx);
            if let Err(err) = layout::write_layout(&layout_file_path(), &state) {
                log::warn!("failed to save the dock layout on quit: {err:#}");
            }
            async {}
        })
        .detach();

        // Commands place file tabs through this model; give it the dock and
        // the window they must place into. There is no close event to miss —
        // the model tracks panels by weak handle.
        AppState::global(cx)
            .open_documents
            .clone()
            .update(cx, |documents, cx| {
                documents.attach(dock_area.clone(), window.window_handle(), cx)
            });

        Self {
            dock_area,
            source,
            status_line,
            _skin: skin,
            last_layout_state: None,
            _save_layout_task: None,
        }
    }

    /// Loads the persisted layout, returning the live `SourceEditor` it
    /// rebuilt. `None` means "no usable file": the caller falls back to the
    /// default layout.
    fn restore_layout(
        dock_area: &Entity<DockArea>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SourceEditor>> {
        let path = layout_file_path();
        let state = match layout::read_layout(&path) {
            Ok(state) => state,
            Err(err) => {
                log::info!("no persisted dock layout at {}: {err:#}", path.display());
                return None;
            }
        };

        if state.version != Some(layout::LAYOUT_VERSION) {
            log::warn!(
                "persisted dock layout version {:?} != {}: using the default layout",
                state.version,
                layout::LAYOUT_VERSION
            );
            return None;
        }

        if let Err(err) = dock_area.update(cx, |area, cx| area.load(state, window, cx)) {
            log::warn!("failed to load the persisted dock layout: {err:#}");
            return None;
        }

        match layout::take_built_source(cx) {
            source @ Some(_) => source,
            None => {
                log::warn!("persisted dock layout has no source panel: using the default layout");
                None
            }
        }
    }

    /// The stock workbench: SOURCE in the center, OUTPUTS left, log bottom.
    /// Writes the file immediately so an absent or corrupt file never
    /// survives a launch.
    fn default_layout(
        dock_area: &Entity<DockArea>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SourceEditor> {
        let source = layout::build_source_editor(window, cx);
        let log = panel_handle(layout::build_log_panel(window, cx));
        let outputs = panel_handle(layout::build_outputs_panel(window, cx));
        let center_layout = DockLayout::h_split().child(
            DockLayout::tabs().panel_view(panel_handle(source.clone()), cx),
            None,
        );

        dock_area.update(cx, |area, cx| {
            area.set_center(center_layout, window, cx);
            area.add_panel_view(outputs, DockPlacement::Left, Some(px(256.)), window, cx);
            area.add_panel_view(log, DockPlacement::Bottom, Some(px(256.)), window, cx);
        });

        let state = dock_area.read(cx).dump(cx);
        if let Err(err) = layout::write_layout(&layout_file_path(), &state) {
            log::warn!("failed to save the default dock layout: {err:#}");
        }
        source
    }

    /// Rewrites the layout file after a quiet period. Replacing
    /// `_save_layout_task` cancels the previous pending save, so a burst of
    /// edits results in one write.
    fn save_layout_later(
        &mut self,
        dock_area: &Entity<DockArea>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dock_area = dock_area.clone();
        let path = layout_file_path();
        self._save_layout_task = Some(cx.spawn_in(window, async move |this, window| {
            window.background_executor().timer(SAVE_DEBOUNCE).await;

            _ = this.update_in(window, move |this, _, cx| {
                let state = dock_area.read(cx).dump(cx);

                let last_layout_state = this.last_layout_state.clone();
                if Some(&state) == last_layout_state.as_ref() {
                    return;
                }

                if let Err(err) = layout::write_layout(&path, &state) {
                    log::warn!("failed to save the dock layout: {err:#}");
                    return;
                }
                this.last_layout_state = Some(state);
            });
        }));
    }

    fn workspace(&mut self) -> impl IntoElement {
        v_flex()
            .id("workspace")
            .size_full()
            .child(self.title_bar())
            .child(self.dock_area())
            .child(self.status_line.clone())
    }

    fn title_bar(&mut self) -> impl IntoElement {
        TitleBar::new()
            .child(div().flex_1().flex().justify_start().child("kbox"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.compile_button()),
            )
            .child(div().flex_1())
    }

    fn dock_area(&mut self) -> impl IntoElement {
        div()
            .key_context(DOCK_CONTEXT)
            .flex_1()
            .min_h_0()
            .child(self.dock_area.clone())
    }

    fn compile_button(&mut self) -> impl IntoElement {
        let source = self.source.clone();
        self.toolbar_button("compile", "Compile")
            .on_click(move |_, _, cx| {
                let code = source.read(cx).code(cx);
                CommandDispatcher::dispatch(CompileCommand { code, args: vec![] }, cx);
            })
            .success()
            .icon(Icon::new(IconName::Play).text_color(white()))
    }

    fn toolbar_button(
        &mut self,
        id: impl Into<ElementId>,
        tooltip: impl Into<SharedString>,
    ) -> Button {
        Button::new(id)
            .rounded(px(6.))
            .size(px(28.))
            .m(px(8.))
            .tooltip(tooltip)
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Self::workspace(self)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::dock::{DockAreaState, DockPlacement, DockState, PanelState};
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
    use kbox_daemon_client::service::DaemonService;

    use super::Workspace;

    /// Points `KBOX_LAYOUT_FILE` at `path` until dropped, restoring the
    /// previous value. Env is process-global, so a test holds
    /// `crate::dispatchers::TEST_MUTEX` for the guard's whole lifetime.
    struct LayoutFileOverride {
        previous: Option<String>,
    }

    impl LayoutFileOverride {
        fn new(path: &std::path::Path) -> Self {
            let previous = std::env::var(kbox_core::env::KBOX_LAYOUT_FILE).ok();
            // SAFETY: test-only environment mutation, serialized with the
            // other workspace tests by TEST_MUTEX.
            unsafe { std::env::set_var(kbox_core::env::KBOX_LAYOUT_FILE, path) };
            Self { previous }
        }
    }

    impl Drop for LayoutFileOverride {
        fn drop(&mut self) {
            match self.previous.clone() {
                Some(previous) => unsafe {
                    std::env::set_var(kbox_core::env::KBOX_LAYOUT_FILE, previous)
                },
                None => unsafe { std::env::remove_var(kbox_core::env::KBOX_LAYOUT_FILE) },
            }
        }
    }

    fn init_app_state(cx: &mut gpui_kit::App) {
        crate::init(cx);
        crate::AppState::init(DaemonService::offline("test daemon unavailable"), None, cx);
    }

    #[gpui_kit::test]
    fn workspace_window_opens(cx: &mut TestAppContext) {
        // crate::init installs the process-global Dispatchers; serialize
        // with the dispatchers tests while this test installs and resets it.
        let _guard = crate::dispatchers::TEST_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Keep the test off the developer's real layout file.
        let dir = tempfile::tempdir().expect("create temp dir");
        let _env = LayoutFileOverride::new(&dir.path().join("layout.json"));

        cx.update(init_app_state);
        let (window, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("open test window")
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, _| window.refresh())
            .expect("window is still open");
        crate::dispatchers::Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn persisted_layout_round_trips(cx: &mut TestAppContext) {
        let _guard = crate::dispatchers::TEST_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().expect("create temp dir");
        let _env = LayoutFileOverride::new(&dir.path().join("layout.json"));

        // No file yet: the first window writes the default layout out.
        cx.update(init_app_state);
        let (window, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("open test window")
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, _| window.refresh())
            .expect("window is still open");

        let path = kbox_core::paths::layout_file_path();
        let state = crate::layout::read_layout(&path).expect("default layout written at startup");
        assert_eq!(state.version, Some(crate::layout::LAYOUT_VERSION));
        assert_panel_names(&state, &["SourceEditor", "LogPanel", "OutputsPanel"]);

        // Simulate a relaunch with a different persisted layout: the left
        // dock (the outputs panel) moves to the right side.
        let mut variant = state;
        variant.right_dock = variant
            .left_dock
            .take()
            .map(|d| DockState::new(d.panel().clone(), DockPlacement::Right, d.size(), d.open()));
        crate::layout::write_layout(&path, &variant).expect("write the variant layout");

        let (window, workspace) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("open test window")
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, _| window.refresh())
            .expect("window is still open");

        let restored = cx.update(|cx| workspace.read(cx).dock_area.read(cx).dump(cx));
        assert_eq!(restored.left_dock, None, "the variant had no left dock");
        let right = restored.right_dock.expect("right dock restored");
        assert_eq!(right.placement(), DockPlacement::Right);
        let mut names = Vec::new();
        collect_panel_names(right.panel(), &mut names);
        assert_eq!(names, ["OutputsPanel"], "the outputs panel moved docks");

        crate::dispatchers::Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn corrupt_layout_file_falls_back_to_default(cx: &mut TestAppContext) {
        let _guard = crate::dispatchers::TEST_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().expect("create temp dir");
        let layout = dir.path().join("layout.json");
        std::fs::write(&layout, "not json at all").expect("write the corrupt file");
        let _env = LayoutFileOverride::new(&layout);

        cx.update(init_app_state);
        let (window, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("open test window")
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, _| window.refresh())
            .expect("window is still open");

        // The default-layout path repairs the file in place.
        crate::layout::read_layout(&layout).expect("corrupt layout file was repaired");

        crate::dispatchers::Dispatchers::reset();
    }

    /// Collects the persisted leaf panel names of the whole area and asserts
    /// they are exactly `expected`. A registration whose name drifted from
    /// `panel_name()` shows up here as an unknown panel.
    fn assert_panel_names(state: &DockAreaState, expected: &[&str]) {
        let mut names = Vec::new();
        collect_panel_names(&state.center, &mut names);
        for dock in [&state.left_dock, &state.right_dock, &state.bottom_dock]
            .into_iter()
            .flatten()
        {
            collect_panel_names(dock.panel(), &mut names);
        }
        names.sort();
        let mut expected = expected.to_vec();
        expected.sort();
        assert_eq!(names, expected, "persisted panels differ");
    }

    fn collect_panel_names(panel: &PanelState, names: &mut Vec<String>) {
        if panel.children.is_empty() {
            names.push(panel.panel_name.clone());
        }
        for child in &panel.children {
            collect_panel_names(child, names);
        }
    }
}
