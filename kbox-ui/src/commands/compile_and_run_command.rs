use std::collections::BTreeMap;

use anyhow::{Error, anyhow};
use async_trait::async_trait;
use gpui_kit::AsyncApp;
use kbox_core::{JsCompiler, js_entry_file};

use super::Command;
use super::compile_command::{CompileOutcome, compile_snippet};
use crate::AppState;
use crate::model::session::SessionKind;

/// Compiles Kotlin/JS, then hands the entry file to the session to run independently.
pub struct CompileAndRunCommand {
    pub code: String,
    pub args: BTreeMap<JsCompiler, Vec<String>>,
}

#[async_trait(?Send)]
impl Command for CompileAndRunCommand {
    async fn execute(&self, cx: &mut AsyncApp) -> Result<(), Error> {
        let session = cx.read_global(|state: &AppState, _| state.session.clone());
        let Some(cancel) = session.update(cx, |session, cx| {
            session.begin(SessionKind::CompileAndRun, cx)
        }) else {
            return Ok(());
        };

        let result = match compile_snippet(self.code.clone(), self.args.clone(), cancel, cx).await {
            Ok(CompileOutcome::Succeeded(output_dir)) => {
                if let Some(entry) = js_entry_file(&output_dir) {
                    session.update(cx, |session, cx| session.start_run(&entry, cx));
                    return Ok(());
                }
                let error = anyhow!(
                    "Compilation did not produce main.mjs or main.js in '{}'.",
                    output_dir.join("build/js").display()
                );
                let logs = cx.read_global(|state: &AppState, _| state.logs.clone());
                logs.update(cx, |logs, cx| logs.error(error.to_string(), cx));
                Err(error)
            }
            result => result.map(|_| ()),
        };
        session.update(cx, |session, cx| session.finish(cx));
        result
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::process::Command;
    use std::rc::Rc;
    use std::sync::Arc;

    use gpui_kit::{Subscription, TestAppContext};

    use super::*;
    use crate::commands::compile_command::tests::{execute_with_logs, poll_until};
    use crate::model::log::LogLevel;
    use crate::model::session::{ConsoleStream, SessionEvent, SessionStage, SessionState};
    use crate::runner::NodeRunner;
    use crate::test_support::{init_app_state, init_app_state_with_runner};

    fn record_session(cx: &mut TestAppContext) -> (Rc<RefCell<Vec<SessionEvent>>>, Subscription) {
        let session = cx.read(|cx| AppState::global(cx).session.clone());
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = events.clone();
        let subscription = cx.update(|cx| {
            session.update(cx, |_, cx| {
                cx.subscribe(&session, move |_, _, event: &SessionEvent, _| {
                    received.borrow_mut().push(event.clone())
                })
            })
        });
        (events, subscription)
    }

    fn hello() -> CompileAndRunCommand {
        CompileAndRunCommand {
            code: r#"fun main() { println("Hello") }"#.into(),
            args: BTreeMap::new(),
        }
    }

    #[gpui_kit::test]
    fn missing_compiler_leaves_log_error_and_does_not_run(cx: &mut TestAppContext) {
        cx.update(|cx| init_app_state(None, cx));
        let (events, _subscription) = record_session(cx);
        let (result, logs) = execute_with_logs(hello(), cx);
        let error = result.expect_err("no compiler selected");
        assert!(
            logs.iter().any(
                |entry| entry.level == LogLevel::Error && entry.message == format!("{error:#}")
            )
        );
        assert_eq!(
            *events.borrow(),
            [
                SessionEvent::StateChanged(SessionState::Active {
                    kind: SessionKind::CompileAndRun,
                    stage: SessionStage::Compiling
                }),
                SessionEvent::StateChanged(SessionState::Idle),
            ]
        );
        assert_eq!(
            cx.read(|cx| AppState::global(cx).session.read(cx).state()),
            SessionState::Idle
        );
    }

    #[gpui_kit::test]
    fn compiles_with_kotlinc_and_runs_with_node(cx: &mut TestAppContext) {
        let Some(sources) = std::env::var_os(kbox_core::env::KOTLINC_SOURCES) else {
            return;
        };
        if !Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
        {
            return;
        }

        cx.update(|cx| {
            init_app_state_with_runner(
                Some(sources.into()),
                Arc::new(NodeRunner::with_binary("node")),
                cx,
            )
        });
        let (events, _subscription) = record_session(cx);
        let (result, _) = execute_with_logs(hello(), cx);
        result.expect("compilation should succeed");
        poll_until(cx, || {
            events.borrow().last() == Some(&SessionEvent::StateChanged(SessionState::Idle))
        });

        let events = events.borrow();
        let stdout: String = events
            .iter()
            .filter_map(|event| match event {
                SessionEvent::ConsoleOutput {
                    stream: ConsoleStream::Stdout,
                    text,
                } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(stdout, "Hello\n", "{events:?}");
        assert!(events.iter().any(|event| matches!(event, SessionEvent::ConsoleOutput { stream: ConsoleStream::System, text } if text == "node main.mjs finished with exit code 0" || text == "node main.js finished with exit code 0")), "{events:?}");
    }
}
