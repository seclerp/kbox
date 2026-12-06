use crate::model::lsp::ArgsCompletionProvider;
use crate::{AppState, theme};
use gpui_kit::base::input::{EditorState, TabSize};
use gpui_kit::component::highlighter::Language;
use gpui_kit::component::input::Editor;
use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, IntoElement, Pixels, Render, Styled,
    Window,
};
use std::rc::Rc;

pub struct ArgsEditor {
    pub(crate) editor: Entity<EditorState>,
}

impl ArgsEditor {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> ArgsEditor {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(Language::Kotlin.name().to_string())
                .line_number(false)
                .indent_guides(false)
                .folding(false)
                .gutter_decorations_width(Pixels::ZERO)
                .scroll_beyond_last_line(Some(0))
                .tab_size(TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                })
                .soft_wrap(false)
                .placeholder("Enter custom CLI arguments")
        });

        let lsp_store = AppState::global(cx).kotlinc_args_lsp.clone();

        editor.update(cx, |state, cx| {
            state.lsp_mut().completion_provider =
                Some(Rc::new(ArgsCompletionProvider::new(lsp_store)));
            cx.notify();
        });

        Self { editor }
    }

    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }
}

impl Focusable for ArgsEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl Render for ArgsEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = Editor::new(&self.editor).bordered(false).p_0().h_full();
        theme::code_text(editor, cx)
    }
}
