//! Single-buffer console: only the pending input after the transcript can be edited.

use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::{
    ActiveTheme as _,
    dock::Panel,
    input::{Editor, EditorState, InputEvent, TextDecoration, TextDecorationCollection},
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div,
};

use crate::log_panel::scroll_to_end;
use crate::model::session::{
    ConsoleStream, SessionEvent, SessionModel, SessionStage, SessionState,
};
use crate::{AppState, theme};

pub struct RunPanel {
    editor: Entity<EditorState>,
    protected: String,
    pending_input: String,
    running: bool,
    decorations: TextDecorationCollection,
    styles: Vec<TextDecoration>,
    _session_events: Subscription,
    _editor_events: Subscription,
}

impl RunPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .line_number(false)
                .indent_guides(false)
                .soft_wrap(true)
                .submit_on_enter(true)
                .placeholder("Press Compile & Run to start the program…");
            editor.set_readonly(true, cx);
            editor
        });
        let decorations = editor.update(cx, |state, cx| {
            state.create_decorations_collection(Vec::new(), cx)
        });
        let session = AppState::global(cx).session.clone();
        let session_events = cx.subscribe_in(&session, window, Self::on_session_event);
        let editor_events = cx.subscribe_in(&editor, window, Self::on_editor_event);

        Self {
            editor,
            protected: String::new(),
            pending_input: String::new(),
            running: false,
            decorations,
            styles: Vec::new(),
            _session_events: session_events,
            _editor_events: editor_events,
        }
    }

    fn on_session_event(
        &mut self,
        _: &Entity<SessionModel>,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SessionEvent::StateChanged(state) => self.set_running(
                matches!(
                    state,
                    SessionState::Active {
                        stage: SessionStage::Running,
                        ..
                    }
                ),
                window,
                cx,
            ),
            SessionEvent::ConsoleCleared => self.clear(window, cx),
            SessionEvent::ConsoleOutput { stream, text } => {
                self.append_output(*stream, text, window, cx)
            }
            SessionEvent::RunFailed { .. } => return,
        }
        cx.notify();
    }

    fn on_editor_event(
        &mut self,
        _: &Entity<EditorState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.running {
            return;
        }
        match event {
            InputEvent::Change => self.remember_pending_input(window, cx),
            InputEvent::PressEnter { .. } => {
                self.remember_pending_input(window, cx);
                self.submit(window, cx);
            }
            _ => {}
        }
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.protected.clear();
        self.pending_input.clear();
        self.styles.clear();
        self.editor
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.decorations.clear(cx);
    }

    fn set_running(&mut self, running: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.running = running;
        self.editor.update(cx, |state, cx| {
            state.set_readonly(!running, cx);
            if !running && state.text().len() > self.protected.len() {
                // Unsent input is not part of the transcript; leave the exit line last.
                state.set_selected_range(self.protected.len()..state.text().len(), cx);
                state.replace("", window, cx);
            }
        });
        if !running {
            self.pending_input.clear();
        }
    }

    fn remember_pending_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).value();
        if let Some(pending_input) = console_input(&self.protected, text.as_ref()) {
            self.pending_input.clear();
            self.pending_input.push_str(pending_input);
        } else {
            let restored = format!("{}{}", self.protected, self.pending_input);
            self.editor.update(cx, |state, cx| {
                let end = restored.len();
                state.set_value(restored, window, cx);
                state.set_selected_range(end..end, cx);
                scroll_to_end(state, cx);
            });
            self.decorations.set(self.styles.clone(), cx);
        }
    }

    fn append_output(
        &mut self,
        stream: ConsoleStream,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = self.protected.len();
        let (text, color) = match stream {
            ConsoleStream::Stdout => (text.to_owned(), None),
            ConsoleStream::Stderr => (text.to_owned(), Some(cx.theme().danger)),
            ConsoleStream::System => {
                let separator = if start == 0 || self.protected.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                (
                    format!("{separator}{text}\n"),
                    Some(cx.theme().muted_foreground),
                )
            }
        };
        let len = text.len();
        self.protected.push_str(&text);
        self.editor.update(cx, |state, cx| {
            let selection = state.selected_range();
            let reversed = state.cursor() == selection.start;
            let shift = |offset| {
                if offset >= start {
                    offset + len
                } else {
                    offset
                }
            };
            state.set_selected_range(start..start, cx);
            state.insert(text, window, cx);
            if self.running {
                state.set_selected_range_with_direction(
                    shift(selection.start)..shift(selection.end),
                    reversed,
                    cx,
                );
            }
            scroll_to_end(state, cx);
        });
        if let Some(color) = color {
            let decoration = TextDecoration::new(
                start..start + len,
                HighlightStyle {
                    color: Some(color),
                    ..Default::default()
                },
            );
            self.styles.push(decoration.clone());
            self.decorations.append(vec![decoration], cx);
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let line = format!("{}\n", std::mem::take(&mut self.pending_input));
        self.protected.push_str(&line);
        self.editor.update(cx, |state, cx| {
            let end = state.text().len();
            state.set_selected_range(end..end, cx);
            state.insert("\n", window, cx);
            scroll_to_end(state, cx);
        });
        AppState::global(cx)
            .session
            .clone()
            .update(cx, |session, cx| session.send_input(&line, cx));
    }
}

fn console_input<'a>(protected: &str, text: &'a str) -> Option<&'a str> {
    text.strip_prefix(protected)
}

impl EventEmitter<PanelEvent> for RunPanel {}

impl Focusable for RunPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl BasePanel for RunPanel {
    fn panel_name(&self) -> &'static str {
        "RunPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for RunPanel {
    fn title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle(cx).contains_focused(window, cx);
        div()
            .text_color(theme::panel_title_color(focused, cx))
            .child("Run")
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for RunPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::code_text(
            Editor::new(&self.editor)
                .readonly(!self.running)
                .bordered(false)
                .p_0()
                .h_full(),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, WindowOptions};

    use super::*;

    #[test]
    fn console_input_accepts_only_edits_after_the_transcript() {
        assert_eq!(console_input("Nom ? ➜ ", "Nom ? ➜ Zoé"), Some("Zoé"));
        assert_eq!(console_input("Nom ? ➜ ", "Nom ? ➜ "), Some(""));
        assert_eq!(console_input("Nom ? ➜ ", "Nom ? Zoé"), None);
        assert_eq!(console_input("Nom ? ➜ ", "Prénom ? ➜ Zoé"), None);
        assert_eq!(console_input("", "first"), Some("first"));
    }

    #[gpui_kit::test]
    fn console_keeps_pending_input_after_output_and_freezes_submitted_text(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            crate::init(cx);
            crate::test_support::init_app_state(None, cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| RunPanel::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, panel) = crate::test_support::ready(opening).expect("open console");
        cx.update_window(window, |_, window, cx| {
            panel.update(cx, |panel, cx| {
                panel.set_running(true, window, cx);
                panel.append_output(ConsoleStream::Stdout, "Nom ? ", window, cx);
                let editor = panel.editor.clone();
                assert!(editor.read(cx).is_editable());
                editor.update(cx, |state, cx| state.insert("Zoé", window, cx));
                panel.remember_pending_input(window, cx);
                panel.append_output(ConsoleStream::Stderr, "➜ ", window, cx);
                assert_eq!(editor.read(cx).value().as_ref(), "Nom ? ➜ Zoé");
                editor.update(cx, |state, cx| {
                    state.set_selected_range(0..3, cx);
                    state.replace("bad", window, cx);
                });
                panel.remember_pending_input(window, cx);
                assert_eq!(editor.read(cx).value().as_ref(), "Nom ? ➜ Zoé");

                panel.submit(window, cx);
                assert_eq!(panel.protected, "Nom ? ➜ Zoé\n");
                editor.update(cx, |state, cx| state.insert("unsent", window, cx));
                panel.append_output(
                    ConsoleStream::System,
                    "node main.mjs finished with exit code 0",
                    window,
                    cx,
                );
                panel.set_running(false, window, cx);
                assert_eq!(
                    editor.read(cx).value().as_ref(),
                    "Nom ? ➜ Zoé\nnode main.mjs finished with exit code 0\n"
                );
                assert!(!editor.read(cx).is_editable());
            });
        })
        .expect("update console");
    }
}
