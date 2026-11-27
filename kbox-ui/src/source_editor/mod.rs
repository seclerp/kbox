mod diagnostics;

use gpui_kit::base::{dock::Panel as BasePanel, dock::PanelEvent, h_flex};
use gpui_kit::component::{
    ActiveTheme as _,
    dock::Panel,
    highlighter::Language,
    input::{Editor, EditorState, TabSize},
};
use gpui_kit::*;

pub use diagnostics::Diagnostics;

use crate::theme;

/// Fixed-tab marker (§5.4, §7): `◆` in `acc`, 9 px at the default 16 px base size.
/// The 6 px gap before the label is `gap_1p5`.
const FIXED_TAB_GLYPH_SIZE: Rems = Rems(9. / 16.);

const TEMPLATE: &str = "fun main() {\n  println(\"Hello, world!\")\n}";

/// The fixed SOURCE panel: the Kotlin snippet being compiled.
pub struct SourceEditor {
    pub(crate) editor: Entity<EditorState>,
    diagnostics: Entity<Diagnostics>,
    title: SharedString,
    _subscriptions: Vec<Subscription>,
}

impl SourceEditor {
    pub fn new(
        file_name: impl Into<SharedString>,
        initial_code: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            title: format!("SOURCE · {}", file_name.into()).into(),
            _subscriptions,
        }
    }

    /// Current contents of the source buffer.
    pub fn code(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    pub fn diagnostics(&self) -> &Entity<Diagnostics> {
        &self.diagnostics
    }
}

impl EventEmitter<PanelEvent> for SourceEditor {}

impl Focusable for SourceEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl BasePanel for SourceEditor {
    fn panel_name(&self) -> &'static str {
        "SourceEditor"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for SourceEditor {
    fn title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle(cx).contains_focused(window, cx);
        h_flex()
            .gap_1p5()
            .text_color(theme::panel_title_color(focused, cx))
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

impl Render for SourceEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = Editor::new(&self.editor).bordered(false).p_0().h_full();
        theme::code_text(editor, cx)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui_kit::component::{highlighter::Diagnostic, input::Position};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};

    use super::SourceEditor;

    #[gpui_kit::test]
    fn diagnostics_reach_the_editor_once(cx: &mut TestAppContext) {
        // crate::init installs the process-global Dispatchers; serialize
        // with the dispatchers tests and clean up on this thread (below).
        let _guard = crate::dispatchers::TEST_MUTEX
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cx.update(crate::init);
        let (window, source) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SourceEditor::new("main.kt", None, window, cx))
            })
            .expect("open test window")
        });
        cx.run_until_parked();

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

        // `crate::init` installs the process-global Dispatchers for this
        // test's app; clear it on this thread so the next test's install
        // does not drop it (and its app-bound task) cross-thread.
        crate::dispatchers::Dispatchers::reset();
    }
}
