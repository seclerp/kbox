mod diagnostics;

pub use diagnostics::Diagnostics;
use gpui_kit::base::{dock::Panel as BasePanel, dock::PanelEvent, h_flex};
use gpui_kit::component::{
    ActiveTheme as _, Icon, RopeExt as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    dock::Panel,
    highlighter::Language,
    input::{Editor, EditorState, Position, TabSize},
};
use gpui_kit::*;

use crate::str_util::utf16_to_char_offset;
use crate::theme;

/// Fixed-tab marker (§5.2): `◆` in `acc`, 9 px at the default 16 px base size.
/// The 6 px gap before the label is `gap_1p5`.
const FIXED_TAB_GLYPH_SIZE: Rems = Rems(9. / 16.);

const TEMPLATE: &str = "fun main() {\n  println(\"Hello, world!\")\n}";

/// The fixed SOURCE panel: the Kotlin snippet being compiled.
pub struct SourceEditorPanel {
    pub(crate) editor: Entity<EditorState>,
    diagnostics: Entity<Diagnostics>,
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
        let _subscriptions = vec![cx.observe(&diagnostics, |this, diagnostics, cx| {
            let items = diagnostics.read(cx).items().to_vec();
            this.editor.update(cx, |state, cx| {
                if let Some(set) = state.diagnostics_mut() {
                    set.clear();
                    set.extend(items);
                }
                cx.notify();
            });
        })];

        Self {
            editor,
            diagnostics,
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
            let text = editor.text();
            let row = (position.line as usize).min(text.lines_len().saturating_sub(1));
            let character =
                utf16_to_char_offset(text.slice_line(row).chars(), position.character as usize);
            let position = Position::new(
                u32::try_from(row).unwrap_or(u32::MAX),
                u32::try_from(character).unwrap_or(u32::MAX),
            );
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

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "compile diagnostics are not wired into the editor yet; only tests feed it"
        )
    )]
    pub fn diagnostics(&self) -> &Entity<Diagnostics> {
        &self.diagnostics
    }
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
        highlighter::Diagnostic,
        input::{Position, Undo},
    };
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Focusable as _, TestAppContext, WindowOptions};

    use super::{SourceEditorPanel, TEMPLATE};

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
}
