use std::rc::Rc;

use crate::AppState;
use crate::args_editor::ArgsEditor;
use crate::commands::{CommandDispatcher, CompileAndRunCommand, CompileCommand};
use crate::compiler_args::{all_stages, parse_args, stage_label, target_stages};
use crate::log_panel::{LogPanel, LogPanelEvent};
use crate::model::compiler_catalog::CompilerCatalogEvent;
use crate::model::session::{SessionEvent, SessionKind, SessionStage, SessionState};
use crate::outputs_panel::OutputsPanel;
use crate::run_panel::RunPanel;
use crate::source_editor::SourceEditorPanel;
use crate::status_line::StatusLine;
use crate::target_selector::TargetSelector;
use crate::version_selector::CompilerSelector;
use gpui_kit::assets::IconName as CatalogIcon;
use gpui_kit::base::{Disableable as _, v_flex};
use gpui_kit::component::{
    Icon, IconName, Sizable as _, TitleBar, WindowExt as _,
    button::{Button, ButtonVariants},
    dock::{
        ClosePanel, DockArea, DockLayout, DockPlacement, DockSkin, PanelId, ToggleZoom,
        panel_handle,
    },
    input::Position,
    notification::Notification,
    popover::Popover,
};
use gpui_kit::*;
use kbox_core::snippet::{load_last_snippet, save_last_snippet};
use kbox_core::{CompilerPhase, js_pipeline};
use std::collections::BTreeMap;

/// Key context of the dock region; dock actions are bound only inside it.
const DOCK_CONTEXT: &str = "Dock";

/// Serializes tests that build a [`Workspace`]: it loads and saves the snippet
/// through the process-global `KBOX_SNIPPET_FILE`, which some tests repoint.
#[cfg(test)]
pub(crate) static SNIPPET_FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("shift-escape", ToggleZoom, Some(DOCK_CONTEXT)),
        // §4: ⌘W closes the active closable tab; the fixed panels refuse.
        KeyBinding::new("cmd-w", ClosePanel, Some(DOCK_CONTEXT)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BottomPanel {
    Log,
    Run,
}

fn panel_for_state(state: SessionState) -> Option<BottomPanel> {
    match state {
        SessionState::Active {
            stage: SessionStage::Compiling,
            ..
        } => Some(BottomPanel::Log),
        SessionState::Active {
            stage: SessionStage::Running,
            ..
        } => Some(BottomPanel::Run),
        SessionState::Idle => None,
    }
}

/// The main window content: title bar above the dock with the OUTPUTS,
/// SOURCE, Log and Run panels.
pub struct Workspace {
    dock_area: Entity<DockArea>,
    log_panel: PanelId,
    run_panel: PanelId,
    source: Entity<SourceEditorPanel>,
    /// Per-stage compiler args editors, keyed by pipeline stage. The editor
    /// text is the session's args: it survives popup reopen, discarded on exit.
    args_editors: BTreeMap<CompilerPhase, Entity<ArgsEditor>>,
    compiler_selector: Entity<CompilerSelector>,
    target_selector: Entity<TargetSelector>,
    status_line: Entity<StatusLine>,
    /// The dock skin draws tab close buttons only while this handle lives and
    /// [`DockSkin::set_close_button_visible`] was called on it.
    _skin: Rc<DockSkin>,
    _catalog_errors: Subscription,
    _log_events: Subscription,
    _session_events: Subscription,
    _session_state: Subscription,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dock_area, skin) = DockSkin::dock_area("main-dock", None, window, cx);
        // File tabs are closable; the fixed panels still refuse via `closable()`.
        skin.set_close_button_visible(true, cx);
        let status_line = cx.new(StatusLine::new);

        let initial_snippet = load_last_snippet().unwrap_or_else(|error| {
            log::error!("failed to load the last snippet on start: {error:#}");
            None
        });
        let source = cx.new(|cx| SourceEditorPanel::new(initial_snippet, window, cx));
        let source_panel = panel_handle(source.clone());

        let args_editors = all_stages()
            .map(|stage| (stage, cx.new(|cx| ArgsEditor::new(window, cx))))
            .collect();
        let compiler_selector = cx.new(|cx| CompilerSelector::new(window, cx));
        let target_selector = cx.new(TargetSelector::new);

        // The catalog has no window; this view owns one and shows its errors as toasts.
        let catalog = AppState::global(cx).catalog.clone();
        let catalog_errors = cx.subscribe_in(
            &catalog,
            window,
            |_, _, event: &CompilerCatalogEvent, window, cx| {
                if let CompilerCatalogEvent::Error { title, message } = event {
                    window.push_notification(
                        Notification::error(message.clone()).title(title.clone()),
                        cx,
                    );
                }
            },
        );

        let log = cx.new(|cx| LogPanel::new(window, cx));
        let log_events = cx.subscribe_in(
            &log,
            window,
            |this, _, LogPanelEvent::OpenSnippet(position), window, cx| {
                this.show_in_source(*position, window, cx);
            },
        );
        let log = panel_handle(log);
        let run = panel_handle(cx.new(|cx| RunPanel::new(window, cx)));
        let log_panel = log.panel_id(cx);
        let run_panel = run.panel_id(cx);
        let center_layout =
            DockLayout::h_split().child(DockLayout::tabs().panel_view(source_panel, cx), None);
        let outputs = panel_handle(cx.new(|cx| OutputsPanel::new(window, cx)));

        dock_area.update(cx, |area, cx| {
            area.set_center(center_layout, window, cx);
            // Closing the last file tab empties the center instead of pinning it.
            area.set_center_emptiable(true, window, cx);
            area.add_panel_view(outputs, DockPlacement::Left, Some(px(256.)), window, cx);
            area.add_panel_view(log, DockPlacement::Bottom, Some(px(256.)), window, cx);
            area.add_panel_view(run, DockPlacement::Bottom, None, window, cx);
            area.select_panel(log_panel, window, cx);
        });

        let session = AppState::global(cx).session.clone();
        let session_state = cx.observe(&session, |_, _, cx| cx.notify());
        let session_events =
            cx.subscribe_in(&session, window, |this, _, event, window, cx| match event {
                SessionEvent::StateChanged(state) => {
                    if let Some(panel) = panel_for_state(*state) {
                        this.reveal_bottom_panel(panel, window, cx);
                    }
                }
                SessionEvent::RunFailed { title, message } => {
                    window.push_notification(
                        Notification::error(message.clone()).title(title.clone()),
                        cx,
                    );
                }
                _ => {}
            });

        cx.on_release(|this, cx| {
            let current_snippet = this.source.read(cx).code(cx);
            if let Err(error) = save_last_snippet(current_snippet.as_str()) {
                log::error!("failed to save the last snippet on release: {error:#}");
            }
        })
        .detach();

        cx.on_app_quit(|this, cx| {
            let current_snippet = this.source.read(cx).code(cx);
            if let Err(error) = save_last_snippet(current_snippet.as_str()) {
                log::error!("failed to save the last snippet on quit: {error:#}");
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
            log_panel,
            run_panel,
            source,
            args_editors,
            compiler_selector,
            target_selector,
            status_line,
            _skin: skin,
            _catalog_errors: catalog_errors,
            _log_events: log_events,
            _session_events: session_events,
            _session_state: session_state,
        }
    }

    fn reveal_bottom_panel(&self, panel: BottomPanel, window: &mut Window, cx: &mut Context<Self>) {
        let panel = match panel {
            BottomPanel::Log => self.log_panel,
            BottomPanel::Run => self.run_panel,
        };
        self.dock_area.update(cx, |area, cx| {
            if !area.is_dock_open(DockPlacement::Bottom) {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            }
            area.select_panel(panel, window, cx);
        });
    }

    /// Brings the Source tab up front with the caret at `position`.
    fn show_in_source(&self, position: Position, window: &mut Window, cx: &mut Context<Self>) {
        let source = PanelId::from(self.source.entity_id());
        self.dock_area.update(cx, |area, cx| {
            // A zoomed Log covers the Source panel.
            if area.is_zoomed() {
                area.set_zoomed_out(window, cx);
            }
            area.select_panel(source, window, cx);
        });
        self.source
            .update(cx, |source, cx| source.go_to(position, window, cx));
    }

    fn workspace(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("workspace")
            .size_full()
            .child(self.title_bar(cx))
            .child(self.dock_area())
            .child(self.status_line.clone())
    }

    fn title_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::global(cx).session.read(cx).state();
        TitleBar::new()
            .child(div().flex_1().flex().justify_start().child("kbox"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.compiler_selector.clone())
                    .child(self.target_selector.clone())
                    .child(self.compile_button(state, cx))
                    .child(self.compile_and_run_button(state, cx))
                    .child(self.compiler_args_button(state != SessionState::Idle, cx)),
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

    fn compile_button(&self, state: SessionState, cx: &Context<Self>) -> Button {
        self.session_button(
            "compile",
            "Compile",
            CatalogIcon::Hammer,
            SessionKind::Compile,
            state,
            cx,
        )
    }

    fn compile_and_run_button(&self, state: SessionState, cx: &Context<Self>) -> Button {
        self.session_button(
            "compile-and-run",
            "Compile & Run",
            CatalogIcon::Play,
            SessionKind::CompileAndRun,
            state,
            cx,
        )
    }

    fn session_button(
        &self,
        id: &'static str,
        label: &'static str,
        icon: CatalogIcon,
        kind: SessionKind,
        state: SessionState,
        cx: &Context<Self>,
    ) -> Button {
        if matches!(state, SessionState::Active { kind: active, .. } if active == kind) {
            return self.stop_button(id);
        }
        self.session_toolbar_button(id, label)
            .accessibility_label(label)
            .success()
            .icon(Icon::new(icon))
            .disabled(state != SessionState::Idle)
            .on_click(cx.listener(move |this, _, _, cx| this.dispatch_compile(kind, cx)))
    }

    fn stop_button(&self, id: &'static str) -> Button {
        self.session_toolbar_button(id, "Stop")
            .accessibility_label("Stop")
            .danger()
            .icon(Icon::new(CatalogIcon::Square))
            .on_click(|_, _, cx| {
                AppState::global(cx)
                    .session
                    .clone()
                    .update(cx, |session, cx| session.stop(cx));
            })
    }

    fn dispatch_compile(&self, kind: SessionKind, cx: &App) {
        if AppState::global(cx).session.read(cx).state() != SessionState::Idle {
            return;
        }
        let source = self.source.read(cx);
        let code = source.code(cx);
        let diagnostics = source.diagnostics().clone();
        let args = self
            .args_editors
            .iter()
            .map(|(stage, editor)| {
                let text = editor.read(cx).text(cx).to_string();
                (*stage, parse_args(&text))
            })
            .collect();
        match kind {
            SessionKind::Compile => CommandDispatcher::dispatch(
                CompileCommand {
                    code,
                    args,
                    diagnostics,
                },
                cx,
            ),
            SessionKind::CompileAndRun => CommandDispatcher::dispatch(
                CompileAndRunCommand {
                    code,
                    args,
                    diagnostics,
                },
                cx,
            ),
        }
    }

    /// Gear toggle next to compile: opens the per-stage args editors.
    fn compiler_args_button(&self, busy: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let trigger = self
            .toolbar_button("compiler-args", "Compiler arguments")
            .ghost()
            .icon(Icon::new(IconName::Settings))
            .disabled(busy);
        if busy {
            return trigger.into_any_element();
        }
        let stages = target_stages(
            AppState::global(cx)
                .compiler
                .read(cx)
                .selected_target()
                .copied(),
        );
        let first_stage = stages
            .first()
            .or_else(|| js_pipeline().first())
            .expect("pipeline has stages");
        let focus_handle = self.args_editors[first_stage]
            .read(cx)
            .focus_handle(cx)
            .clone();
        Popover::new("compiler-args")
            .trigger(trigger)
            .track_focus(&focus_handle)
            .child(self.compiler_args_popup(stages))
            .into_any_element()
    }

    /// The popover content: one args editor section per stage of the selected target's pipeline.
    fn compiler_args_popup(&self, stages: &[CompilerPhase]) -> impl IntoElement {
        v_flex()
            .gap_2()
            .w(px(340.))
            .children(stages.iter().map(|stage| self.stage_args_editor(stage)))
    }

    /// One labeled textarea editing a stage's args.
    fn stage_args_editor(&self, stage: &CompilerPhase) -> impl IntoElement {
        v_flex()
            .gap_1()
            .child(stage_label(*stage))
            .child(self.args_editors[stage].clone())
    }

    fn toolbar_button(&self, id: impl Into<ElementId>, tooltip: impl Into<SharedString>) -> Button {
        Button::new(id).rounded(px(6.)).tooltip(tooltip)
    }

    fn session_toolbar_button(
        &self,
        id: impl Into<ElementId>,
        tooltip: impl Into<SharedString>,
    ) -> Button {
        // On Windows the title bar is a native caption drag area. A press on a bare
        // button there starts the OS move loop, which swallows the release, so the
        // click never fires. Occluding hides the drag area under the button so the
        // press stays an in-window click.
        self.toolbar_button(id, tooltip).medium().occlude()
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Self::workspace(self, cx)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::dock::{DockPlacement, PaneRef, PanelId};
    use gpui_kit::component::input::Position;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Focusable as _, TestAppContext, WindowOptions};

    use super::{BottomPanel, SNIPPET_FILE_LOCK, Workspace, panel_for_state};
    use crate::AppState;
    use crate::commands::{CommandDispatcher, OpenFileCommand};
    use crate::model::session::{SessionKind, SessionStage, SessionState};

    #[test]
    fn bottom_panel_follows_session_stage() {
        for kind in [SessionKind::Compile, SessionKind::CompileAndRun] {
            assert_eq!(
                panel_for_state(SessionState::Active {
                    kind,
                    stage: SessionStage::Compiling
                }),
                Some(BottomPanel::Log)
            );
        }
        assert_eq!(
            panel_for_state(SessionState::Active {
                kind: SessionKind::CompileAndRun,
                stage: SessionStage::Running
            }),
            Some(BottomPanel::Run)
        );
        assert_eq!(panel_for_state(SessionState::Idle), None);
    }

    #[gpui_kit::test]
    fn workspace_window_opens_with_log_and_run_in_one_group(cx: &mut TestAppContext) {
        let _guard = SNIPPET_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        cx.update(|cx| {
            crate::init(cx);
            crate::test_support::init_app_state(None, cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, workspace) = crate::test_support::ready(opening).expect("open test window");
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                let panel_state = |cx: &gpui_kit::App| {
                    let dock = workspace.dock_area.read(cx);
                    let bottom = dock.layout(DockPlacement::Bottom).expect("bottom dock");
                    let PaneRef::Tabs { panels, active_ix } = bottom.root().kind() else {
                        panic!("Log and Run must share a tab group");
                    };
                    assert_eq!(panels, [workspace.log_panel, workspace.run_panel]);
                    (dock.is_dock_open(DockPlacement::Bottom), panels[active_ix])
                };
                assert_eq!(panel_state(cx), (true, workspace.log_panel));
                workspace.reveal_bottom_panel(BottomPanel::Run, window, cx);
                assert_eq!(panel_state(cx), (true, workspace.run_panel));
                workspace.dock_area.update(cx, |area, cx| {
                    area.toggle_dock(DockPlacement::Bottom, window, cx)
                });
                assert_eq!(panel_state(cx), (false, workspace.run_panel));
                workspace.reveal_bottom_panel(BottomPanel::Log, window, cx);
                assert_eq!(panel_state(cx), (true, workspace.log_panel));
            });
        })
        .expect("window is still open");
    }

    #[gpui_kit::test]
    fn snippet_link_focuses_source_from_a_file_tab_and_a_zoomed_log(cx: &mut TestAppContext) {
        let _guard = SNIPPET_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        cx.update(|cx| {
            crate::init(cx);
            crate::test_support::init_app_state(None, cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, workspace) = crate::test_support::ready(opening).expect("open test window");

        // A file tab covers Source.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("main.mjs");
        std::fs::write(&path, "console.log(42);\n").expect("write main.mjs");
        cx.update(|cx| CommandDispatcher::dispatch(OpenFileCommand { path }, cx));
        cx.run_until_parked();

        let source_shown = |cx: &gpui_kit::App| {
            let workspace = workspace.read(cx);
            let source = PanelId::from(workspace.source.entity_id());
            let dock = workspace.dock_area.read(cx);
            let center = dock.layout(DockPlacement::Center).expect("center");
            let node = center.find_panel_node(source).expect("Source is docked");
            let PaneRef::Tabs { panels, active_ix } =
                center.find_node(node).expect("Source's group").kind()
            else {
                panic!("Source sits in a tab group");
            };
            panels[active_ix] == source
        };
        assert!(!cx.read(source_shown), "the file tab is in front");

        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.source.update(cx, |source, cx| {
                    source.editor.update(cx, |editor, cx| {
                        editor.replace_all("fun main() {\n  oops()\n}", window, cx)
                    })
                });
                let log_panel = workspace.log_panel;
                workspace.dock_area.update(cx, |area, cx| {
                    let log = area
                        .layout(DockPlacement::Bottom)
                        .and_then(|tree| tree.find_panel_node(log_panel))
                        .expect("Log is docked");
                    area.set_zoomed_in(log, window, cx);
                });
            });
        })
        .expect("window is still open");
        cx.run_until_parked();
        assert!(cx.read(|cx| workspace.read(cx).dock_area.read(cx).is_zoomed()));

        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.show_in_source(Position::new(1, 2), window, cx);
            });
            window.render_frame(cx);
        })
        .expect("window is still open");
        cx.run_until_parked();

        assert!(cx.read(source_shown), "Source is in front");
        cx.update_window(window, |_, window, cx| {
            let workspace = workspace.read(cx);
            assert!(!workspace.dock_area.read(cx).is_zoomed());
            assert!(workspace.source.focus_handle(cx).is_focused(window));
            let caret = workspace.source.read(cx).editor.read(cx).cursor_position();
            assert_eq!((caret.line, caret.character), (1, 2));
        })
        .expect("window is still open");
    }

    #[gpui_kit::test]
    fn session_owner_is_the_only_enabled_toolbar_control(cx: &mut TestAppContext) {
        let _guard = SNIPPET_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        cx.update(|cx| {
            crate::init(cx);
            crate::test_support::init_app_state(None, cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, _workspace) = crate::test_support::ready(opening).expect("open test window");
        let session = cx.read(|cx| AppState::global(cx).session.clone());
        let controls = [
            "compile",
            "compile-and-run",
            "compiler-selector-trigger",
            "target-selector-trigger",
            "compiler-args",
        ];

        for (kind, owner) in [
            (SessionKind::Compile, "compile"),
            (SessionKind::CompileAndRun, "compile-and-run"),
        ] {
            let cancel = cx
                .update(|cx| session.update(cx, |session, cx| session.begin(kind, cx)))
                .expect("begin session");
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                for id in controls {
                    assert_eq!(
                        window.find(id).disabled() == Some(true),
                        id != owner,
                        "{id}"
                    );
                }
                assert_eq!(window.find(owner).label(), Some("Stop"));
                window.click(owner, cx);
            })
            .expect("window is still open");
            assert!(cancel.is_cancelled(), "Stop cancels compilation");
            cx.update(|cx| session.update(cx, |session, cx| session.finish(cx)));

            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                for id in controls {
                    assert_ne!(window.find(id).disabled(), Some(true), "{id}");
                }
                assert_eq!(window.find("compile").label(), Some("Compile"));
                assert_eq!(
                    window.find("compile-and-run").label(),
                    Some("Compile & Run")
                );
            })
            .expect("window is still open");
        }
    }

    #[gpui_kit::test]
    fn workspace_loads_last_snippet(cx: &mut TestAppContext) {
        let _guard = SNIPPET_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().expect("tempdir");
        let snippet_path = dir.path().join("snippet");
        let custom_code = "fun main() {\n    println(\"from file!\")\n}";
        std::fs::write(&snippet_path, custom_code).expect("write snippet");
        unsafe {
            std::env::set_var(kbox_core::env::KBOX_SNIPPET_FILE, &snippet_path);
        }

        cx.update(|cx| {
            crate::init(cx);
            crate::test_support::init_app_state(None, cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (_, workspace) = crate::test_support::ready(opening).expect("open test window");

        let code = cx.read(|cx| workspace.read(cx).source.read(cx).code(cx));
        assert_eq!(code, custom_code);

        unsafe {
            std::env::remove_var(kbox_core::env::KBOX_SNIPPET_FILE);
        }
    }

    #[gpui_kit::test]
    fn workspace_saves_snippet_on_window_close(cx: &mut TestAppContext) {
        let _guard = SNIPPET_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().expect("tempdir");
        let snippet_path = dir.path().join("saved_on_close_snippet");
        unsafe {
            std::env::set_var(kbox_core::env::KBOX_SNIPPET_FILE, &snippet_path);
        }

        cx.update(|cx| {
            crate::init(cx);
            crate::test_support::init_app_state(None, cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, workspace) = crate::test_support::ready(opening).expect("open test window");

        let new_code = "fun savedOnExit() = 123";
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.source.update(cx, |source, cx| {
                    source.editor.update(cx, |editor, cx| {
                        editor.replace_all(new_code, window, cx);
                    });
                });
            });
        })
        .expect("update test window");
        cx.run_until_parked();

        assert!(
            !snippet_path.exists(),
            "snippet must not be saved immediately during editing"
        );

        drop(workspace);
        cx.update_window(window, |_, window, _| {
            window.remove_window();
        })
        .ok();
        cx.run_until_parked();

        let saved = std::fs::read_to_string(&snippet_path).expect("snippet file saved on close");
        assert_eq!(saved, new_code);

        unsafe {
            std::env::remove_var(kbox_core::env::KBOX_SNIPPET_FILE);
        }
    }
}
