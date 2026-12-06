use std::rc::Rc;

use crate::compiler_args::{parse_args, stage_label};
use crate::log_panel::LogPanel;
use crate::outputs_panel::OutputsPanel;
use crate::source_editor::SourceEditorPanel;
use crate::status_line::StatusLine;
use crate::{AppState, CommandDispatcher, CompileCommand};
use gpui_kit::base::v_flex;
use gpui_kit::component::Size;
use gpui_kit::component::{
    Icon, IconName, Sizable, TitleBar,
    button::{Button, ButtonVariants},
    dock::{ClosePanel, DockArea, DockLayout, DockPlacement, DockSkin, ToggleZoom, panel_handle},
    input::{Textarea, TextareaState},
    popover::Popover,
};
use gpui_kit::*;
use kbox_core::snippet::{load_last_snippet, save_last_snippet};
use kbox_core::{Compiler, js_pipeline};
use std::collections::BTreeMap;

/// Key context of the dock region; dock actions are bound only inside it.
const DOCK_CONTEXT: &str = "Dock";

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
    source: Entity<SourceEditorPanel>,
    /// Per-stage compiler args editors, keyed by pipeline stage. The editor
    /// text is the session's args: it survives popup reopen, discarded on exit.
    args_editors: BTreeMap<Compiler, Entity<TextareaState>>,
    status_line: Entity<StatusLine>,
    /// The dock skin draws tab close buttons only while this handle lives and
    /// [`DockSkin::set_close_button_visible`] was called on it.
    _skin: Rc<DockSkin>,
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

        let args_editors = js_pipeline()
            .iter()
            .map(|stage| {
                (
                    *stage,
                    cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .auto_grow(2, 6)
                            .placeholder("One compiler argument per line")
                    }),
                )
            })
            .collect();

        let log = panel_handle(cx.new(|cx| LogPanel::new(window, cx)));
        let center_layout =
            DockLayout::h_split().child(DockLayout::tabs().panel_view(source_panel, cx), None);
        let outputs = panel_handle(cx.new(|cx| OutputsPanel::new(window, cx)));

        dock_area.update(cx, |area, cx| {
            area.set_center(center_layout, window, cx);
            area.add_panel_view(outputs, DockPlacement::Left, Some(px(256.)), window, cx);
            area.add_panel_view(log, DockPlacement::Bottom, Some(px(256.)), window, cx);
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
            source,
            args_editors,
            status_line,
            _skin: skin,
        }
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
        TitleBar::new()
            .child(div().flex_1().flex().justify_start().child("kbox"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.compile_button())
                    .child(self.compiler_args_button(cx)),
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
        let args_editors = self.args_editors.clone();
        self.toolbar_button("compile", "Compile")
            .on_click(move |_, _, cx| {
                let code = source.read(cx).code(cx);
                let args = args_editors
                    .iter()
                    .map(|(stage, editor)| {
                        let text = editor.read(cx).text().to_string();
                        (*stage, parse_args(&text))
                    })
                    .collect();
                CommandDispatcher::dispatch(CompileCommand { code, args }, cx);
            })
            .success()
            .icon(Icon::new(IconName::Play).text_color(white()))
    }

    /// Gear toggle next to compile: opens the per-stage args editors.
    fn compiler_args_button(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let first_stage = js_pipeline().first().expect("pipeline has stages");
        let focus_handle = self.args_editors[first_stage]
            .read(cx)
            .focus_handle(cx)
            .clone();
        Popover::new("compiler-args")
            .trigger(
                self.toolbar_button("compiler-args", "Compiler arguments")
                    .icon(Icon::new(IconName::Settings)),
            )
            .track_focus(&focus_handle)
            .child(self.compiler_args_popup())
    }

    /// The popover content: one args editor section per pipeline stage.
    fn compiler_args_popup(&self) -> impl IntoElement {
        v_flex().gap_2().w(px(340.)).children(
            js_pipeline()
                .iter()
                .map(|stage| self.stage_args_editor(stage)),
        )
    }

    /// One labeled textarea editing a stage's args.
    fn stage_args_editor(&self, stage: &Compiler) -> impl IntoElement {
        v_flex()
            .gap_1()
            .child(stage_label(*stage))
            .child(Textarea::new(&self.args_editors[stage]).with_size(Size::Large))
    }

    fn toolbar_button(
        &mut self,
        id: impl Into<ElementId>,
        tooltip: impl Into<SharedString>,
    ) -> Button {
        Button::new(id)
            .rounded(px(6.))
            .size(px(28.))
            .tooltip(tooltip)
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Self::workspace(self, cx)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
    use kbox_daemon_client::service::DaemonService;

    use super::Workspace;

    #[gpui_kit::test]
    fn workspace_window_opens(cx: &mut TestAppContext) {
        // crate::init installs the process-global Dispatchers; serialize
        // with the dispatchers tests while this test installs and resets it.
        let _guard = crate::dispatchers::TEST_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cx.update(|cx| {
            crate::init(cx);
            crate::AppState::init(DaemonService::offline("test daemon unavailable"), None, cx);
        });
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
    fn workspace_loads_last_snippet(cx: &mut TestAppContext) {
        let _guard = crate::dispatchers::TEST_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().expect("tempdir");
        let snippet_path = dir.path().join("snippet");
        let custom_code = "fun main() {\n    println(\"from file!\")\n}";
        std::fs::write(&snippet_path, custom_code).expect("write snippet");
        unsafe {
            std::env::set_var(kbox_core::env::KBOX_SNIPPET_FILE, &snippet_path);
        }

        cx.update(|cx| {
            crate::init(cx);
            crate::AppState::init(DaemonService::offline("test daemon unavailable"), None, cx);
        });
        let (_, workspace) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("open test window")
        });
        cx.run_until_parked();

        let code = cx.read(|cx| workspace.read(cx).source.read(cx).code(cx));
        assert_eq!(code, custom_code);

        unsafe {
            std::env::remove_var(kbox_core::env::KBOX_SNIPPET_FILE);
        }
        crate::dispatchers::Dispatchers::reset();
    }

    #[gpui_kit::test]
    fn workspace_saves_snippet_on_window_close(cx: &mut TestAppContext) {
        let _guard = crate::dispatchers::TEST_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().expect("tempdir");
        let snippet_path = dir.path().join("saved_on_close_snippet");
        unsafe {
            std::env::set_var(kbox_core::env::KBOX_SNIPPET_FILE, &snippet_path);
        }

        cx.update(|cx| {
            crate::init(cx);
            crate::AppState::init(DaemonService::offline("test daemon unavailable"), None, cx);
        });
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("open test window")
        });
        cx.run_until_parked();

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
        crate::dispatchers::Dispatchers::reset();
    }
}
