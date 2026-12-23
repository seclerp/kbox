use std::collections::BTreeMap;

use anyhow::Error;
use async_trait::async_trait;
use gpui_kit::{AsyncApp, Entity};
use kbox_core::CompilerPhase;

use super::Command;
use super::compile_command::{CompileOutcome, compile_snippet};
use crate::AppState;
use crate::model::session::SessionKind;
use crate::source_editor::Diagnostics;

/// Compiles the snippet, then hands the program it produced to the session to run.
pub struct CompileAndRunCommand {
    pub code: String,
    pub args: BTreeMap<CompilerPhase, Vec<String>>,
    /// Receives what the compiler reports about the snippet.
    pub diagnostics: Entity<Diagnostics>,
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

        let result = match compile_snippet(
            self.code.clone(),
            self.args.clone(),
            &self.diagnostics,
            cancel,
            cx,
        )
        .await
        {
            Ok(CompileOutcome::Succeeded(output)) => {
                // JVM programs run against the compiler's stdlib jar. The version and target
                // selectors are disabled during a session, so this is the compiler that just
                // compiled.
                let jvm_stdlib = cx.read_global(|state: &AppState, cx| {
                    state.compiler.read_with(cx, |compiler, _| {
                        compiler
                            .environment()
                            .ok()
                            .and_then(|environment| environment.jvm_stdlib_file().cloned())
                    })
                });
                session.update(cx, |session, cx| {
                    session.start_run(&output, jvm_stdlib.as_deref(), cx)
                });
                return Ok(());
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

    use gpui_kit::{Subscription, TestAppContext};

    use super::*;
    use crate::commands::compile_command::tests::{execute_with_logs, new_diagnostics, poll_until};
    use crate::model::log::LogLevel;
    use crate::model::session::{ConsoleStream, SessionEvent, SessionStage, SessionState};
    use crate::test_support::init_app_state;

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

    fn hello(cx: &mut TestAppContext) -> CompileAndRunCommand {
        CompileAndRunCommand {
            code: r#"fun main() { println("Hello") }"#.into(),
            args: BTreeMap::new(),
            diagnostics: new_diagnostics(cx),
        }
    }

    #[gpui_kit::test]
    fn missing_compiler_leaves_log_error_and_does_not_run(cx: &mut TestAppContext) {
        cx.update(|cx| init_app_state(None, cx));
        let (events, _subscription) = record_session(cx);
        let command = hello(cx);
        let (result, logs) = execute_with_logs(command, cx);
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

        cx.update(|cx| init_app_state(Some(sources.into()), cx));
        let (events, _subscription) = record_session(cx);
        let command = hello(cx);
        let (result, _) = execute_with_logs(command, cx);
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

    /// Real end-to-end compile-and-run on the JVM target; needs a Kotlin dist and `java`,
    /// so it is gated on `KOTLINC_SOURCES`.
    #[gpui_kit::test]
    fn compiles_with_kotlinc_and_runs_with_java(cx: &mut TestAppContext) {
        if !jvm_e2e_available(cx) {
            return;
        }
        let (events, _subscription) = record_session(cx);
        let command = hello(cx);
        let (result, _) = execute_with_logs(command, cx);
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
        assert!(
            events.iter().any(|event| matches!(
                event,
                SessionEvent::ConsoleOutput { stream: ConsoleStream::System, text }
                    if text == "java MainKt finished with exit code 0"
            )),
            "{events:?}"
        );
    }

    /// Real multi-module compile-and-run on the JVM target; needs a Kotlin dist and `java`,
    /// so it is gated on `KOTLINC_SOURCES`. Exercises the per-module jars: `main` resolves
    /// `library`'s jar through `-classpath` at compile time and on the `java -cp` at run time.
    #[gpui_kit::test]
    fn compiles_a_multi_module_jvm_snippet_and_runs_it_with_java(cx: &mut TestAppContext) {
        if !jvm_e2e_available(cx) {
            return;
        }
        let code = "\
// MODULE: library
// FILE: Greeting.kt
fun greeting() = \"Hello\"
// MODULE: main(library)
// FILE: main.kt
fun main() { println(greeting()) }
";
        let (events, _subscription) = record_session(cx);
        let command = CompileAndRunCommand {
            code: code.into(),
            args: BTreeMap::new(),
            diagnostics: new_diagnostics(cx),
        };
        let (result, _) = execute_with_logs(command, cx);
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
        assert!(
            events.iter().any(|event| matches!(
                event,
                SessionEvent::ConsoleOutput { stream: ConsoleStream::System, text }
                    if text == "java MainKt finished with exit code 0"
            )),
            "{events:?}"
        );
    }

    /// Initializes the JVM-target e2e setup; `false` when its prerequisites are missing.
    fn jvm_e2e_available(cx: &mut TestAppContext) -> bool {
        let Some(sources) = std::env::var_os(kbox_core::env::KOTLINC_SOURCES) else {
            return false;
        };
        // The same Java the run uses.
        if !Command::new(kbox_core::process::java_path())
            .arg("-version")
            .output()
            .is_ok_and(|output| output.status.success())
        {
            return false;
        }

        cx.update(|cx| {
            init_app_state(Some(sources.into()), cx);
            let compiler = AppState::global(cx).compiler.clone();
            compiler.update(cx, |compiler, cx| {
                compiler.activate_target(kbox_core::CompilerTarget::Jvm, cx)
            });
        });
        true
    }
}
