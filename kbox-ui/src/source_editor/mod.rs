mod diagnostics;

use diagnostics::to_editor_position;
pub use diagnostics::{Diagnostics, editor_diagnostics};
use gpui_kit::base::{dock::Panel as BasePanel, dock::PanelEvent, h_flex};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Rope, RopeExt as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    dock::Panel,
    highlighter::{Diagnostic, DiagnosticSeverity, Language},
    input::{
        Editor, EditorState, GutterDecoration, GutterDecorationCollection, InputEvent, Position,
        TabSize,
    },
};
use gpui_kit::*;

use crate::theme;

/// Fixed-tab marker (§5.2): `◆` in `acc`, 9 px at the default 16 px base size.
/// The 6 px gap before the label is `gap_1p5`.
const FIXED_TAB_GLYPH_SIZE: Rems = Rems(9. / 16.);

const TEMPLATE: &str = "fun main() {\n  println(\"Hello, world!\")\n}";

/// The fixed SOURCE panel: the Kotlin snippet being compiled.
pub struct SourceEditorPanel {
    pub(crate) editor: Entity<EditorState>,
    diagnostics: Entity<Diagnostics>,
    /// A bar next to the line number of every diagnostic.
    diagnostic_marks: GutterDecorationCollection,
    title: SharedString,
    active: bool,
    _subscriptions: Vec<Subscription>,
}

impl SourceEditorPanel {
    pub fn new(initial_code: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(Language::Kotlin.name().to_string())
                .line_number(true)
                .indent_guides(true)
                .tab_size(TabSize {
                    tab_size: 4,
                    hard_tabs: false,
                })
                .soft_wrap(false)
                .default_value(initial_code.unwrap_or(String::from(TEMPLATE)))
                .placeholder("Enter your code here…")
        });

        // Focus the editor on startup so that actions (e.g. Open) can bubble
        // up through this view's element tree and reach their handlers.
        let focus_handle = editor.focus_handle(cx);
        window.defer(cx, move |window, cx| {
            focus_handle.focus(window, cx);
        });

        let diagnostics = cx.new(|_| Diagnostics::default());
        let diagnostic_marks = editor.update(cx, |state, cx| {
            state.create_gutter_decorations_collection(Vec::new(), cx)
        });
        let _subscriptions = vec![
            cx.observe(&diagnostics, |this, _, cx| this.show_diagnostics(cx)),
            // Their ranges don't fit the edited text.
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.diagnostics
                        .update(cx, |diagnostics, cx| diagnostics.clear(cx));
                }
            }),
        ];

        Self {
            editor,
            diagnostics,
            diagnostic_marks,
            title: "Source".into(),
            active: false,
            _subscriptions,
        }
    }

    /// Current contents of the source buffer.
    pub fn code(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    pub fn reset_to_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.replace_all(TEMPLATE, window, cx));
        self.editor.focus_handle(cx).focus(window, cx);
    }

    /// Focuses the editor with the caret at `position`, scrolled into view.
    ///
    /// The column counts UTF-16 units. A position outside the current text moves to the nearest
    /// one inside.
    pub fn go_to(&mut self, position: Position, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let position = to_editor_position(editor.text(), position);
            editor.set_cursor_position(position, window, cx);
        });
    }

    /// Tab-title button that resets the source to the template while the
    /// Source tab is displayed; on a background tab it is dimmed and acts as
    /// plain tab title.
    fn reset_button(&self, cx: &mut Context<Self>) -> Button {
        // Not `disabled`: a disabled button swallows the press, so the tab
        // under it would never activate.
        let button = Button::new("reset-source")
            // Not a default icon: `crate::Assets` must keep bundling it.
            .icon(Icon::new(gpui_kit::assets::IconName::RotateCcw))
            .medium()
            .ghost()
            .tab_stop(false)
            .on_click(cx.listener(|this, _, window, cx| this.on_reset_click(window, cx)));
        if self.active {
            button.tooltip("Reset to template")
        } else {
            button.opacity(0.5)
        }
    }

    /// Resets on the displayed tab; on a background tab it leaves the click to
    /// the tab, which then activates.
    fn on_reset_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        // The tab around the button must not handle the click too.
        cx.stop_propagation();
        self.reset_to_template(window, cx);
    }

    /// The diagnostics shown in the editor. A compile fills them; an edit clears them.
    pub fn diagnostics(&self) -> &Entity<Diagnostics> {
        &self.diagnostics
    }

    /// Copies the diagnostics into the editor, or none when they were reported for another text,
    /// e.g. one edited while it compiled.
    fn show_diagnostics(&self, cx: &mut Context<Self>) {
        let diagnostics = self.diagnostics.read(cx);
        let items = if diagnostics.code() == self.code(cx) {
            diagnostics.items().to_vec()
        } else {
            Vec::new()
        };
        let marks = diagnostic_marks(self.editor.read(cx).text(), &items, cx);
        self.editor.update(cx, |state, cx| {
            if let Some(set) = state.diagnostics_mut() {
                set.clear();
                set.extend(items);
            }
            // An open hover message may belong to a diagnostic that is gone.
            state.clear_diagnostic_popover(cx);
            cx.notify();
        });
        self.diagnostic_marks.set(marks, cx);
    }
}

/// A gutter mark on the first line of every diagnostic, in its underline's colour.
fn diagnostic_marks(text: &Rope, items: &[Diagnostic], cx: &App) -> Vec<GutterDecoration> {
    let mut items: Vec<&Diagnostic> = items.iter().collect();
    // Later marks cover earlier ones, so the worst problem of a line comes last.
    items.sort_by_key(|item| match item.severity {
        DiagnosticSeverity::Hint => 0,
        DiagnosticSeverity::Info => 1,
        DiagnosticSeverity::Warning => 2,
        DiagnosticSeverity::Error => 3,
    });
    let colors = &cx.theme().highlight_theme.style.status;
    items
        .into_iter()
        .map(|item| {
            let line_start = text.line_start_offset(item.range.start.line as usize);
            let color = match item.severity {
                DiagnosticSeverity::Hint => colors.hint(cx),
                DiagnosticSeverity::Info => colors.info(cx),
                DiagnosticSeverity::Warning => colors.warning(cx),
                DiagnosticSeverity::Error => colors.error(cx),
            };
            GutterDecoration::new(line_start..line_start + 1).with_color(color)
        })
        .collect()
}

impl EventEmitter<PanelEvent> for SourceEditorPanel {}

impl Focusable for SourceEditorPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl BasePanel for SourceEditorPanel {
    fn panel_name(&self) -> &'static str {
        "SourceEditor"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.active = active;
        // Redraws the tab title, which reads this panel.
        cx.notify();
    }
}

impl Panel for SourceEditorPanel {
    fn title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle(cx).contains_focused(window, cx);
        h_flex()
            .gap_1p5()
            .text_color(theme::panel_title_color(focused, cx))
            .child(self.reset_button(cx))
            .child(
                div()
                    .text_size(FIXED_TAB_GLYPH_SIZE)
                    .text_color(cx.theme().primary)
                    .child("◆"),
            )
            .child(self.title.clone())
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for SourceEditorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = Editor::new(&self.editor).bordered(false).p_0().h_full();
        theme::code_text(editor, cx)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui_kit::base::dock::Panel as BasePanel;
    use gpui_kit::component::{
        ActiveTheme as _, Rope,
        highlighter::{Diagnostic, DiagnosticSeverity},
        input::{Position, Undo},
    };
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Entity, Focusable as _, TestAppContext, WindowOptions};

    use super::{SourceEditorPanel, TEMPLATE, diagnostic_marks};

    #[gpui_kit::test]
    fn reset_restores_template(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    SourceEditorPanel::new(Some("fun custom() = 1".to_string()), window, cx)
                })
            })
        });
        cx.run_until_parked();
        let (window, source) = crate::test_support::ready(opening).expect("open test window");

        cx.update_window(window, |_, window, cx| {
            source.update(cx, |source, cx| source.reset_to_template(window, cx));
        })
        .expect("update test window");
        cx.run_until_parked();

        let code = cx.read(|cx| source.read(cx).code(cx));
        assert_eq!(code, TEMPLATE);
    }

    #[gpui_kit::test]
    fn go_to_focuses_the_compiler_position(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let code = "fun main() {\n  /* 😀 */ oops()\n}";
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SourceEditorPanel::new(Some(code.to_string()), window, cx))
            })
        });
        cx.run_until_parked();
        let (window, source) = crate::test_support::ready(opening).expect("open test window");

        for ((line, column), expected) in [
            ((0, 4), (0, 4)),
            // The emoji is two UTF-16 units but one editor column.
            ((1, 11), (1, 10)),
            ((1, 99), (1, 16)),
            ((99, 0), (2, 0)),
        ] {
            cx.update_window(window, |_, window, cx| {
                window.blur(cx);
                source.update(cx, |source, cx| {
                    source.go_to(Position::new(line, column), window, cx)
                });
                assert!(source.focus_handle(cx).is_focused(window));
            })
            .expect("update test window");
            let position = cx.read(|cx| source.read(cx).editor.read(cx).cursor_position());
            assert_eq!(
                (position.line, position.character),
                expected,
                "{line}:{column}"
            );
        }
    }

    #[gpui_kit::test]
    fn reset_is_undoable(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let custom = "fun custom() = 1";
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SourceEditorPanel::new(Some(custom.to_string()), window, cx))
            })
        });
        cx.run_until_parked();
        let (window, source) = crate::test_support::ready(opening).expect("open test window");

        cx.update_window(window, |_, window, cx| {
            source.update(cx, |source, cx| source.reset_to_template(window, cx));
            window.render_frame(cx);
            window.dispatch_action(Box::new(Undo), cx);
        })
        .expect("update test window");
        cx.run_until_parked();

        let code = cx.read(|cx| source.read(cx).code(cx));
        assert_eq!(code, custom);
    }

    #[gpui_kit::test]
    fn reset_button_follows_tab_activity(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SourceEditorPanel::new(None, window, cx))
            })
        });
        cx.run_until_parked();
        let (window, source) = crate::test_support::ready(opening).expect("open test window");

        assert!(
            !cx.read(|cx| source.read(cx).active),
            "inactive until displayed"
        );

        for active in [true, false] {
            cx.update_window(window, |_, window, cx| {
                source.update(cx, |source, cx| {
                    BasePanel::set_active(source, active, window, cx)
                });
            })
            .expect("update test window");
            assert_eq!(cx.read(|cx| source.read(cx).active), active);
        }
    }

    #[gpui_kit::test]
    fn reset_click_only_resets_displayed_tab(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let custom = "fun custom() = 1";
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SourceEditorPanel::new(Some(custom.to_string()), window, cx))
            })
        });
        cx.run_until_parked();
        let (window, source) = crate::test_support::ready(opening).expect("open test window");

        for (active, expected) in [(false, custom), (true, TEMPLATE)] {
            cx.update_window(window, |_, window, cx| {
                source.update(cx, |source, cx| {
                    BasePanel::set_active(source, active, window, cx);
                    source.on_reset_click(window, cx);
                });
            })
            .expect("update test window");
            cx.run_until_parked();
            assert_eq!(cx.read(|cx| source.read(cx).code(cx)), expected);
        }
    }

    #[gpui_kit::test]
    fn diagnostics_reach_the_editor_once(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SourceEditorPanel::new(None, window, cx))
            })
        });
        cx.run_until_parked();
        let (window, source) = crate::test_support::ready(opening).expect("open test window");

        let editor = cx.read(|cx| source.read(cx).editor.clone());
        let notifications = Rc::new(Cell::new(0));
        let _observer = cx.update(|cx| {
            let notifications = notifications.clone();
            cx.observe(&editor, move |_, _| {
                notifications.set(notifications.get() + 1)
            })
        });

        let diagnostics = cx.read(|cx| source.read(cx).diagnostics().clone());
        diagnostics.update(cx, |diagnostics, cx| {
            diagnostics.set(
                TEMPLATE.to_string(),
                vec![Diagnostic::new(
                    Position::new(0, 0)..Position::new(0, 3),
                    "unresolved reference",
                )],
                cx,
            )
        });
        cx.run_until_parked();

        let count = cx.read(|cx| editor.read(cx).diagnostics().map(|set| set.len()));
        assert_eq!(count, Some(1));
        assert_eq!(notifications.get(), 1);

        // Rendering must not touch the editor state again.
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("render frame");
        cx.run_until_parked();
        assert_eq!(notifications.get(), 1);
    }

    /// The number of underlines and gutter marks in the editor.
    fn shown(source: &Entity<SourceEditorPanel>, cx: &mut TestAppContext) -> (usize, usize) {
        cx.read(|cx| {
            let source = source.read(cx);
            let set = source.editor.read(cx).diagnostics().expect("code editor");
            (set.len(), source.diagnostic_marks.get_ranges(cx).len())
        })
    }

    fn report(source: &Entity<SourceEditorPanel>, code: &str, cx: &mut TestAppContext) {
        let diagnostics = cx.read(|cx| source.read(cx).diagnostics().clone());
        let error = Diagnostic::new(Position::new(0, 0)..Position::new(0, 3), "error");
        diagnostics.update(cx, |diagnostics, cx| {
            diagnostics.set(code.to_string(), vec![error], cx)
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn edits_clear_diagnostics(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SourceEditorPanel::new(None, window, cx))
            })
        });
        cx.run_until_parked();
        let (window, source) = crate::test_support::ready(opening).expect("open test window");

        report(&source, TEMPLATE, cx);
        assert_eq!(shown(&source, cx), (1, 1));

        let editor = cx.read(|cx| source.read(cx).editor.clone());
        editor.update(cx, |editor, cx| {
            let hovered = editor.diagnostics().and_then(|set| set.for_offset(0));
            let hovered = hovered.expect("reported at the start").clone();
            editor.present_diagnostic(hovered, cx);
        });

        cx.update_window(window, |_, window, cx| {
            let editor = source.read(cx).editor.clone();
            editor.update(cx, |editor, cx| editor.insert(" ", window, cx));
        })
        .expect("update test window");
        cx.run_until_parked();
        assert_eq!(shown(&source, cx), (0, 0), "typing");
        assert!(
            cx.read(|cx| editor.read(cx).diagnostic_popover().is_none()),
            "the hover message closes with its diagnostic"
        );

        let code = cx.read(|cx| source.read(cx).code(cx));
        report(&source, &code, cx);
        assert_eq!(shown(&source, cx), (1, 1));

        cx.update_window(window, |_, window, cx| {
            source.update(cx, |source, cx| source.reset_to_template(window, cx));
        })
        .expect("update test window");
        cx.run_until_parked();
        assert_eq!(shown(&source, cx), (0, 0), "reset to template");
    }

    #[gpui_kit::test]
    fn diagnostics_of_another_text_are_not_shown(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SourceEditorPanel::new(None, window, cx))
            })
        });
        cx.run_until_parked();
        let (_, source) = crate::test_support::ready(opening).expect("open test window");

        report(&source, "fun old() {}", cx);

        assert_eq!(shown(&source, cx), (0, 0));
    }

    #[gpui_kit::test]
    fn the_worst_problem_of_a_line_marks_the_gutter(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let at = |line, column, severity| {
            Diagnostic::new(
                Position::new(line, column)..Position::new(line, column + 1),
                "problem",
            )
            .with_severity(severity)
        };
        let items = [
            at(1, 0, DiagnosticSeverity::Error),
            at(1, 2, DiagnosticSeverity::Warning),
        ];

        cx.read(|cx| {
            let marks = diagnostic_marks(&Rope::from("ab\ncde"), &items, cx);
            let last = marks.last().expect("two marks");
            let error = cx.theme().highlight_theme.style.status.error(cx);
            assert_eq!((last.range().clone(), last.color()), (3..4, Some(error)));
        });
    }
}
