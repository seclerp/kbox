use gpui_kit::base::input::CompletionProvider;
use gpui_kit::component::{Rope, RopeExt};
use gpui_kit::{App, Entity, Task, Window};
use kbox_core::compiler_args::CompilerArg;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Documentation, InsertReplaceEdit,
};

use crate::model::compiler::CompilerModel;

/// [`CompletionProvider`] backed by the shared [`CompilerModel`] entity.
pub struct ArgsCompletionProvider {
    compiler: Entity<CompilerModel>,
}

impl ArgsCompletionProvider {
    pub fn new(compiler: Entity<CompilerModel>) -> Self {
        Self { compiler }
    }
}

impl CompletionProvider for ArgsCompletionProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let query = token_prefix_at(text, offset);
        if !query.is_empty() && !query.starts_with('-') {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }

        let start = offset.saturating_sub(query.len());
        let start_pos = text.offset_to_position(start);
        let end_pos = text.offset_to_position(offset);
        let range = lsp_types::Range::new(start_pos, end_pos);
        let query_lower = query.to_ascii_lowercase();
        let items = self
            .compiler
            .read(cx)
            .args()
            .iter()
            .filter(|arg| {
                query_lower.is_empty() || arg.name.to_ascii_lowercase().starts_with(&query_lower)
            })
            .map(|arg| compiler_arg_to_completion_item(arg, &query, &range))
            .collect();

        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, cx: &mut App) -> bool {
        !self.compiler.read(cx).args().is_empty()
            && !new_text.is_empty()
            && new_text
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
    }
}

fn token_prefix_at(text: &Rope, offset: usize) -> String {
    let clamped = offset.min(text.len());
    let prefix_len: usize = text
        .chars_at(clamped)
        .reversed()
        .take_while(|ch| !ch.is_whitespace())
        .map(char::len_utf8)
        .sum();
    let start = clamped - prefix_len;
    text.slice(start..clamped).to_string()
}

fn compiler_arg_to_completion_item(
    arg: &CompilerArg,
    query: &str,
    replace_range: &lsp_types::Range,
) -> CompletionItem {
    CompletionItem {
        label: arg.name.clone(),
        filter_text: Some(query.to_owned()),
        kind: Some(CompletionItemKind::PROPERTY),
        text_edit: Some(CompletionTextEdit::InsertAndReplace(InsertReplaceEdit {
            new_text: arg.name.clone(),
            insert: *replace_range,
            replace: *replace_range,
        })),
        documentation: (!arg.description.is_empty())
            .then(|| Documentation::String(arg.description.clone())),
        deprecated: arg.is_obsolete.then_some(true),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};

    #[gpui_kit::test]
    fn provider_sees_args_populated_after_construction(cx: &mut TestAppContext) {
        let compiler = cx.update(|cx| cx.new(|cx| CompilerModel::new(None, cx)));
        let provider = ArgsCompletionProvider::new(compiler.clone());

        cx.update(|cx| {
            assert!(!provider.is_completion_trigger(0, "-", cx));
        });

        compiler.update(cx, |compiler, cx| {
            compiler.set_args_for_test(
                vec![
                    CompilerArg {
                        name: "-nowarn".to_string(),
                        description: "Generate no warnings".to_string(),
                        is_obsolete: false,
                    },
                    CompilerArg {
                        name: "-Xstrict".to_string(),
                        description: String::new(),
                        is_obsolete: true,
                    },
                ],
                cx,
            );
        });

        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| gpui_kit::Empty)
            })
        });
        cx.run_until_parked();
        let (window, _) = crate::test_support::ready(opening).expect("open test window");

        cx.update(|cx| {
            assert!(provider.is_completion_trigger(0, "-", cx));
            assert!(!provider.is_completion_trigger(0, " ", cx));
        });

        let rope = Rope::from_str("-x");
        let task = cx
            .update_window(window, |_, window, cx| {
                provider.completions(
                    &rope,
                    2,
                    CompletionContext {
                        trigger_kind: lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER,
                        trigger_character: Some("-x".to_string()),
                    },
                    window,
                    cx,
                )
            })
            .expect("window update");

        let response = futures::executor::block_on(task).expect("completions should succeed");
        let CompletionResponse::Array(items) = response else {
            panic!("expected completion array");
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "-Xstrict");
        assert_eq!(items[0].deprecated, Some(true));

        let plain_rope = Rope::from_str("plain");
        let empty_task = cx
            .update_window(window, |_, window, cx| {
                provider.completions(
                    &plain_rope,
                    5,
                    CompletionContext {
                        trigger_kind: lsp_types::CompletionTriggerKind::INVOKED,
                        trigger_character: None,
                    },
                    window,
                    cx,
                )
            })
            .expect("window update");

        let empty_response =
            futures::executor::block_on(empty_task).expect("completions should succeed");
        assert_eq!(empty_response, CompletionResponse::Array(Vec::new()));
    }
}
