use gpui_kit::base::input::CompletionProvider;
use gpui_kit::component::{Rope, RopeExt};
use gpui_kit::{App, AsyncApp, Context, Entity, Task, WeakEntity, Window};
use kbox_core::CompilerTarget;
use kbox_core::compiler_args::{CompilerArg, CompilerArgsProvider as _, CompilerArgsRequest};
use kbox_core::compiler_env::CompilerEnvironment;
use kbox_daemon_client::service::{DaemonService, DaemonStatus};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Documentation, InsertReplaceEdit,
};
use std::path::PathBuf;

/// Stores Kotlin compiler CLI flags fetched from the daemon for editor completions.
pub struct ArgsLspStore {
    args: Vec<CompilerArg>,
    _init_task: Task<()>,
}

impl ArgsLspStore {
    pub fn new(
        mut service: DaemonService,
        kotlinc_sources: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let Some(kotlinc_path) = kotlinc_sources else {
            return Self {
                args: Vec::new(),
                _init_task: Task::ready(()),
            };
        };

        let init_task = cx.spawn(async move |entity: WeakEntity<Self>, cx: &mut AsyncApp| {
            let client = loop {
                match service.status() {
                    DaemonStatus::Ready(client) => break client,
                    DaemonStatus::Starting => {
                        if service.changed().await.is_none() {
                            return;
                        }
                    }
                    DaemonStatus::Failed(_) | DaemonStatus::Stopped => return,
                }
            };

            let env = match CompilerEnvironment::from_sources(kotlinc_path) {
                Ok(env) => env,
                Err(error) => {
                    log::warn!("failed to resolve compiler environment for args LSP: {error:#}");
                    return;
                }
            };

            let cwd = std::env::current_dir()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".to_string());

            let request = CompilerArgsRequest {
                compiler_target: CompilerTarget::Js,
                compiler_jar_files: env
                    .jar_files()
                    .iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect(),
                args: Vec::new(),
                cwd,
                output_dir: String::new(),
            };

            let response = match client.arguments(request).await {
                Ok(response) => response,
                Err(error) => {
                    log::warn!("failed to fetch compiler args for LSP: {error:#}");
                    return;
                }
            };

            let _ = entity.update(cx, |store, cx| {
                store.args = response.args;
                cx.notify();
            });
        });

        Self {
            args: Vec::new(),
            _init_task: init_task,
        }
    }

    pub fn args(&self) -> &[CompilerArg] {
        &self.args
    }

    #[cfg(test)]
    pub(crate) fn set_args_for_test(&mut self, args: Vec<CompilerArg>, cx: &mut Context<Self>) {
        self.args = args;
        cx.notify();
    }
}

/// [`CompletionProvider`] backed by the shared [`ArgsLspStore`] entity.
pub struct ArgsCompletionProvider {
    store: Entity<ArgsLspStore>,
}

impl ArgsCompletionProvider {
    pub fn new(store: Entity<ArgsLspStore>) -> Self {
        Self { store }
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
            .store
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
        !self.store.read(cx).args().is_empty()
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
        let store = cx.update(|cx| {
            cx.new(|cx| {
                ArgsLspStore::new(DaemonService::offline("test daemon unavailable"), None, cx)
            })
        });
        let provider = ArgsCompletionProvider::new(store.clone());

        cx.update(|cx| {
            assert!(!provider.is_completion_trigger(0, "-", cx));
        });

        store.update(cx, |store, cx| {
            store.set_args_for_test(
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

        let (window, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| gpui_kit::Empty)
            })
            .expect("open test window")
        });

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
