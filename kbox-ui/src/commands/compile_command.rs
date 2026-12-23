use super::Command;
use crate::AppState;
use crate::model::log::{LogModel, SnippetLink};
use crate::model::session::{CompileCancel, SessionKind};
use crate::source_editor::{Diagnostics, editor_diagnostics};
use anyhow::{Error, anyhow};
use async_trait::async_trait;
use gpui_kit::{AppContext, AsyncApp, Context, Entity};
use kbox_core::{
    CompilationResult, CompilerDiagnostic, CompilerExecutionResponse, CompilerPhase, OutputProgram,
    SnippetMap,
};
use kbox_session_runner_client::session::{CompilerSession, RunnerError};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::tempdir;

/// Compiles a snippet through a per-run compiler session.
pub struct CompileCommand {
    pub code: String,
    /// Custom compiler args per pipeline stage.
    pub args: BTreeMap<CompilerPhase, Vec<String>>,
    /// Receives what the compiler reports about the snippet.
    pub diagnostics: Entity<Diagnostics>,
}

#[async_trait(?Send)]
impl Command for CompileCommand {
    async fn execute(&self, cx: &mut AsyncApp) -> Result<(), Error> {
        let session = cx.read_global(|state: &AppState, _| state.session.clone());
        let Some(cancel) =
            session.update(cx, |session, cx| session.begin(SessionKind::Compile, cx))
        else {
            return Ok(());
        };
        let result = compile_snippet(
            self.code.clone(),
            self.args.clone(),
            &self.diagnostics,
            cancel,
            cx,
        )
        .await;
        session.update(cx, |session, cx| session.finish(cx));
        result.map(|_| ())
    }
}

pub(super) enum CompileOutcome {
    Succeeded(OutputProgram),
    Failed,
    Stopped,
}

pub(super) async fn compile_snippet(
    code: String,
    args: BTreeMap<CompilerPhase, Vec<String>>,
    diagnostics: &Entity<Diagnostics>,
    cancel: Arc<CompileCancel>,
    cx: &mut AsyncApp,
) -> Result<CompileOutcome, Error> {
    let logs = cx.read_global(|state: &AppState, _| state.logs.clone());
    logs.update(cx, |logs, cx| {
        logs.clear(cx);
        logs.info("Starting compilation…", cx);
    });
    diagnostics.update(cx, |diagnostics, cx| diagnostics.clear(cx));
    // Switches away from a compiler whose files were removed since it was selected.
    cx.update(AppState::refresh_compilers).await;

    match run_pipeline(code.clone(), args, cancel.clone(), &logs, cx).await {
        Ok(Some((compiled, output_dir))) if !cancel.is_cancelled() => {
            logs.update(cx, |logs, cx| {
                for report in &compiled.reports {
                    for (module, response) in &report.modules {
                        report_response(
                            logs,
                            response,
                            &format!("{module}:{}", report.phase),
                            &compiled.snippet_map,
                            &output_dir,
                            cx,
                        );
                    }
                }
            });
            let items = editor_diagnostics(&code, &compiled);
            diagnostics.update(cx, |diagnostics, cx| diagnostics.set(code, items, cx));
            Ok(match compiled.output {
                Some(output) => CompileOutcome::Succeeded(output),
                None => CompileOutcome::Failed,
            })
        }
        Ok(_) => Ok(report_stopped(&logs, cx)),
        Err(error)
            if cancel.is_cancelled()
                && matches!(
                    error.downcast_ref::<RunnerError>(),
                    Some(RunnerError::Exited { .. })
                ) =>
        {
            Ok(report_stopped(&logs, cx))
        }
        Err(error) => {
            logs.update(cx, |logs, cx| logs.error(format!("{error:#}"), cx));
            Err(error)
        }
    }
}

async fn run_pipeline(
    code: String,
    args: BTreeMap<CompilerPhase, Vec<String>>,
    cancel: Arc<CompileCancel>,
    logs: &Entity<LogModel>,
    cx: &mut AsyncApp,
) -> Result<Option<(CompilationResult, PathBuf)>, Error> {
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let (compiler, file_system) =
        cx.read_global(|state: &AppState, _| (state.compiler.clone(), state.file_system.clone()));
    let (environment, label, target) = compiler.read_with(cx, |compiler, _| {
        (
            compiler.environment().cloned().map_err(str::to_owned),
            compiler.active_label(),
            compiler.selected_target().cloned(),
        )
    });
    let environment = environment.map_err(|message| anyhow!(message))?;
    if let Some(label) = label {
        logs.update(cx, |logs, cx| {
            logs.info(format!("Compiling with {label}"), cx);
        });
    }
    let output_dir = allocate_dir()?;

    // Point the OUTPUTS tree at the new dir before compiling, so
    // artifacts appear in it as they are written.
    file_system.update(cx, |file_system, cx| {
        file_system.set_root(output_dir.clone(), cx);
    });

    cx.background_spawn(async move {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let target = target.ok_or_else(|| anyhow!("Please select the compiler target."))?;
        let mut session = CompilerSession::start(&environment)?;
        cancel.attach(session.kill_handle());
        let result = kbox_core::compile(
            target,
            &mut session,
            &environment,
            &code,
            &output_dir,
            &args,
        );
        let closed = session.close();
        let compiled = result?;
        if let Err(error) = closed {
            log::warn!("failed to close the compiler session: {error}");
        }
        Ok(Some((compiled, output_dir)))
    })
    .await
}

fn report_stopped(logs: &Entity<LogModel>, cx: &mut AsyncApp) -> CompileOutcome {
    logs.update(cx, |logs, cx| logs.info("Compilation stopped", cx));
    CompileOutcome::Stopped
}

fn report_response(
    logs: &mut LogModel,
    response: &CompilerExecutionResponse,
    prefix: &str,
    snippet_map: &SnippetMap,
    output_dir: &Path,
    cx: &mut Context<LogModel>,
) {
    for diag in &response.diagnostics {
        let (message, link) = diagnostic_message(prefix, diag, snippet_map);
        logs.append_compiler(diag.severity.into(), message, link, cx);
    }

    if response.exit_code != 0 {
        logs.error(format!("{prefix} compilation failed"), cx);
    }

    logs.info(
        format!("Output is available here '{}'", output_dir.display()),
        cx,
    );
}

/// The log message for `diag`.
///
/// A position in the snippet is shown as a linked `file:line:column`, relative to its `// FILE`.
/// Any other position keeps its full path.
fn diagnostic_message(
    prefix: &str,
    diag: &CompilerDiagnostic,
    snippet_map: &SnippetMap,
) -> (String, Option<SnippetLink>) {
    let location = diag
        .location
        .as_ref()
        .and_then(|location| snippet_map.locate(location));
    let Some(location) = location else {
        return (format!("[{prefix}] {}", diag.location_and_message()), None);
    };

    let mut message = format!("[{prefix}] ");
    let start = message.len();
    message.push_str(&format!(
        "{}:{}:{}",
        location.file, location.file_line, location.column
    ));
    let range = start..message.len();
    message.push_str(": ");
    message.push_str(&diag.message);
    (message, Some(SnippetLink { range, location }))
}

fn allocate_dir() -> Result<PathBuf, Error> {
    Ok(tempdir()?.keep())
}

#[cfg(test)]
pub(super) mod tests {
    use super::{CompileCommand, diagnostic_message};
    use crate::AppState;
    use crate::commands::Command;
    use crate::model::log::{LogEntry, LogEvent, LogLevel, SnippetLink};
    use crate::model::session::{SessionEvent, SessionStage, SessionState};
    use crate::source_editor::Diagnostics;
    use crate::test_support::{init_app_state, init_app_state_in, install_fake_release};
    use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSeverity as EditorSeverity};
    use gpui_kit::component::input::Position;
    use gpui_kit::{AppContext as _, Entity, TestAppContext};
    use kbox_core::{
        CompilerDiagnostic, CompilerTarget, DiagnosticLocation, DiagnosticSeverity,
        SnippetLocation, SnippetMap,
    };
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::rc::Rc;

    fn error_at(path: &str, line: i32, column: i32) -> CompilerDiagnostic {
        CompilerDiagnostic {
            severity: DiagnosticSeverity::Error,
            message: "Unresolved reference 'hello1'.".to_string(),
            location: Some(DiagnosticLocation {
                path: PathBuf::from(path),
                line,
                column,
                line_end: line,
                column_end: column,
                line_content: None,
            }),
        }
    }

    #[test]
    fn snippet_diagnostics_link_to_the_snippet() {
        let map: SnippetMap = [(
            PathBuf::from("/run/sources/main/main.kt"),
            "main.kt".to_string(),
            6,
        )]
        .into_iter()
        .collect();

        let (message, link) = diagnostic_message(
            "main:klib",
            &error_at("/run/sources/main/main.kt", 2, 3),
            &map,
        );

        assert_eq!(
            message,
            "[main:klib] main.kt:2:3: Unresolved reference 'hello1'."
        );
        let SnippetLink { range, location } = link.expect("linked");
        assert_eq!(&message[range], "main.kt:2:3");
        assert_eq!(
            location,
            SnippetLocation {
                file: "main.kt".to_string(),
                file_line: 2,
                line: 8,
                column: 3,
                end_line: 8,
                end_column: 3,
            }
        );
    }

    #[test]
    fn other_diagnostics_keep_their_path_and_have_no_link() {
        let (message, link) = diagnostic_message(
            "main:klib",
            &error_at("/elsewhere/lib.kt", 2, 3),
            &SnippetMap::default(),
        );

        assert_eq!(
            message,
            "[main:klib] /elsewhere/lib.kt:2:3: Unresolved reference 'hello1'."
        );
        assert_eq!(link, None);
    }

    fn run_compile(
        cx: &mut TestAppContext,
        kotlinc_sources: Option<PathBuf>,
    ) -> (Result<(), anyhow::Error>, Vec<LogEntry>) {
        cx.update(|cx| {
            init_app_state(kotlinc_sources, cx);
        });
        execute_compile(cx)
    }

    /// Runs a compile against the already initialized [`AppState`].
    fn execute_compile(cx: &mut TestAppContext) -> (Result<(), anyhow::Error>, Vec<LogEntry>) {
        let command = CompileCommand {
            code: "fun main() {}".to_string(),
            args: BTreeMap::new(),
            diagnostics: new_diagnostics(cx),
        };
        execute_with_logs(command, cx)
    }

    pub(in crate::commands) fn new_diagnostics(cx: &mut TestAppContext) -> Entity<Diagnostics> {
        cx.update(|cx| cx.new(|_| Diagnostics::default()))
    }

    pub(in crate::commands) fn execute_with_logs(
        command: impl Command + 'static,
        cx: &mut TestAppContext,
    ) -> (Result<(), anyhow::Error>, Vec<LogEntry>) {
        let logs = cx.read(|cx| AppState::global(cx).logs.clone());
        let recorded = Rc::new(RefCell::new(Vec::<LogEntry>::new()));
        let _subscription = cx.update(|cx| {
            logs.update(cx, |_, cx| {
                let recorded = recorded.clone();
                cx.subscribe(&logs, move |_, _, event: &LogEvent, _| {
                    if let LogEvent::Appended(entry) = event {
                        recorded.borrow_mut().push(entry.clone());
                    }
                })
            })
        });

        let outcome: Rc<RefCell<Option<Result<(), anyhow::Error>>>> = Rc::new(RefCell::new(None));
        let outcome_slot = outcome.clone();

        cx.update(|cx| {
            cx.spawn(async move |cx| {
                let result = command.execute(cx).await;
                *outcome_slot.borrow_mut() = Some(result);
            })
            .detach();
        });
        poll_until(cx, || outcome.borrow().is_some());

        let result = outcome
            .borrow_mut()
            .take()
            .expect("compile command should complete");
        let entries = recorded.borrow().clone();
        (result, entries)
    }

    /// Polls the GPUI executor for work driven by a background process.
    pub(in crate::commands) fn poll_until(cx: &mut TestAppContext, mut done: impl FnMut() -> bool) {
        cx.executor().allow_parking();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        loop {
            cx.run_until_parked();
            if done() {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "background work timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    #[gpui_kit::test]
    fn errors_without_panicking_when_kotlinc_sources_is_none(cx: &mut TestAppContext) {
        let (result, entries) = run_compile(cx, None);

        let error = result.expect_err("expected Err when kotlinc_sources is None");
        assert!(
            entries.iter().any(
                |entry| entry.level == LogLevel::Error && entry.message == format!("{error:#}")
            ),
            "expected an Error log entry matching '{error:#}', got: {entries:?}"
        );
    }

    #[gpui_kit::test]
    fn errors_without_panicking_when_kotlinc_sources_path_is_invalid(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("does-not-exist");

        let (result, entries) = run_compile(cx, Some(missing));

        let error = result.expect_err("expected Err when kotlinc_sources points to a missing path");
        assert!(
            entries.iter().any(
                |entry| entry.level == LogLevel::Error && entry.message == format!("{error:#}")
            ),
            "expected an Error log entry matching '{error:#}', got: {entries:?}"
        );
    }

    #[gpui_kit::test]
    fn a_compile_that_fails_to_start_clears_old_diagnostics(cx: &mut TestAppContext) {
        cx.update(|cx| init_app_state(None, cx));
        let diagnostics = new_diagnostics(cx);
        let code = "fun main() {}".to_string();
        diagnostics.update(cx, |diagnostics, cx| {
            let old = Diagnostic::new(Position::new(0, 0)..Position::new(0, 3), "old");
            diagnostics.set(code.clone(), vec![old], cx);
        });

        let command = CompileCommand {
            code,
            args: BTreeMap::new(),
            diagnostics: diagnostics.clone(),
        };
        let (result, _) = execute_with_logs(command, cx);

        result.expect_err("no compiler selected");
        assert_eq!(cx.read(|cx| diagnostics.read(cx).items().to_vec()), []);
    }

    /// Needs a Kotlin dist, so it is gated on `KOTLINC_SOURCES`.
    #[gpui_kit::test]
    fn reports_snippet_errors_with_a_real_kotlinc(cx: &mut TestAppContext) {
        let Some(sources) = std::env::var_os(kbox_core::env::KOTLINC_SOURCES) else {
            return;
        };
        let code = "\
// FILE: lib.kt
fun hello() {
    println2(\"Hello, world!\")
}

// FILE: main.kt
fun main() {
  hello1()
}
";
        for target in [CompilerTarget::Js, CompilerTarget::Jvm] {
            cx.update(|cx| {
                init_app_state(Some(PathBuf::from(&sources)), cx);
                let compiler = AppState::global(cx).compiler.clone();
                compiler.update(cx, |compiler, cx| compiler.activate_target(target, cx));
            });
            let diagnostics = new_diagnostics(cx);
            let command = CompileCommand {
                code: code.to_string(),
                args: BTreeMap::new(),
                diagnostics: diagnostics.clone(),
            };
            let (result, entries) = execute_with_logs(command, cx);
            result.expect("a failed compilation is not a command failure");

            let reported: Vec<_> = cx.read(|cx| {
                let diagnostics = diagnostics.read(cx);
                assert_eq!(diagnostics.code(), code);
                diagnostics
                    .items()
                    .iter()
                    .map(|item| (item.severity, item.range.clone()))
                    .collect()
            });
            assert_eq!(
                reported,
                [
                    (
                        EditorSeverity::Error,
                        Position::new(2, 4)..Position::new(2, 12)
                    ),
                    (
                        EditorSeverity::Error,
                        Position::new(7, 2)..Position::new(7, 8)
                    ),
                ],
                "{target:?}: {entries:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn stop_at_compile_start_logs_stopped_and_releases_session(cx: &mut TestAppContext) {
        cx.update(|cx| init_app_state(None, cx));
        let session = cx.read(|cx| AppState::global(cx).session.clone());
        let _subscription = cx.update(|cx| {
            session.update(cx, |_, cx| {
                cx.subscribe(&session, |session, _, event: &SessionEvent, cx| {
                    if matches!(
                        event,
                        SessionEvent::StateChanged(SessionState::Active {
                            stage: SessionStage::Compiling,
                            ..
                        })
                    ) {
                        session.stop(cx);
                    }
                })
            })
        });

        let (result, entries) = execute_compile(cx);
        result.expect("stopping is not a compiler failure");
        assert!(
            entries
                .iter()
                .any(|entry| entry.message == "Compilation stopped")
        );
        assert_eq!(cx.read(|cx| session.read(cx).state()), SessionState::Idle);
    }

    #[gpui_kit::test]
    fn logs_which_compiler_is_used(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().expect("tempdir");
        let sources = dir.path().to_path_buf();
        let lib = sources.join("dist/kotlinc/lib");
        std::fs::create_dir_all(&lib).expect("create lib dir");
        std::fs::write(lib.join("kotlin-compiler.jar"), b"").expect("write jar");
        std::fs::write(lib.join("kotlin-stdlib.klib"), b"").expect("write stdlib");
        std::fs::write(sources.join("dist/kotlinc/build.txt"), "2.5.255-SNAPSHOT")
            .expect("write build.txt");

        let (_result, entries) = run_compile(cx, Some(sources.clone()));

        let expected = format!(
            "Compiling with local Kotlin sources 2.5.255-SNAPSHOT ({})",
            sources.display()
        );
        assert!(
            entries.iter().any(|entry| entry.message == expected),
            "expected a log entry '{expected}', got: {entries:?}"
        );
    }

    #[gpui_kit::test]
    fn compiles_with_a_fallback_when_the_active_release_was_removed(cx: &mut TestAppContext) {
        let store = tempfile::tempdir().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        install_fake_release(store.path(), "2.1.0");
        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();
        std::fs::remove_dir_all(store.path().join("release-2.2.0")).expect("remove outside kbox");

        let (_result, entries) = execute_compile(cx);

        let messages: Vec<&str> = entries.iter().map(|entry| entry.message.as_str()).collect();
        assert!(
            messages.contains(&"Compiling with Kotlin 2.1.0 (release:2.1.0)"),
            "{messages:?}"
        );
    }

    /// Compiles `fun main() {}` for `target` with the dist at `KOTLINC_SOURCES` and returns the
    /// output dir, or `None` when the variable is unset or the dist lacks the target's stdlib.
    fn compile_with_real_kotlinc(
        target: CompilerTarget,
        code: &str,
        cx: &mut TestAppContext,
    ) -> Option<PathBuf> {
        let sources = PathBuf::from(std::env::var_os(kbox_core::env::KOTLINC_SOURCES)?);
        let env = kbox_core::CompilerEnvironment::from_sources(sources.clone()).ok()?;
        let has_stdlib = match target {
            CompilerTarget::WasmJs => env.wasm_js_stdlib_file().is_some(),
            CompilerTarget::WasmWasi => env.wasm_wasi_stdlib_file().is_some(),
            _ => true,
        };
        if !has_stdlib {
            return None;
        }
        cx.update(|cx| {
            init_app_state(Some(sources), cx);
            let compiler = AppState::global(cx).compiler.clone();
            compiler.update(cx, |compiler, cx| compiler.activate_target(target, cx));
        });

        let command = CompileCommand {
            code: code.to_string(),
            args: BTreeMap::new(),
            diagnostics: new_diagnostics(cx),
        };
        let (result, entries) = execute_with_logs(command, cx);

        result.expect("compilation should succeed");
        let output = entries
            .iter()
            .find_map(|entry| entry.message.strip_prefix("Output is available here '"))
            .expect("output dir is reported")
            .trim_end_matches('\'');
        Some(PathBuf::from(output))
    }

    #[gpui_kit::test]
    fn compiles_a_wasm_js_snippet_with_a_real_kotlinc(cx: &mut TestAppContext) {
        if let Some(output) = compile_with_real_kotlinc(CompilerTarget::WasmJs, "fun main() {}", cx)
        {
            assert!(output.join("build/wasm/main.mjs").is_file());
            assert!(output.join("build/wasm/main.wasm").is_file());
        }
    }

    #[gpui_kit::test]
    fn compiles_a_wasm_wasi_snippet_with_a_real_kotlinc(cx: &mut TestAppContext) {
        if let Some(output) =
            compile_with_real_kotlinc(CompilerTarget::WasmWasi, "fun main() {}", cx)
        {
            assert!(output.join("build/wasm/main.wasm").is_file());
        }
    }

    #[gpui_kit::test]
    fn compiles_a_jvm_snippet_with_a_real_kotlinc(cx: &mut TestAppContext) {
        if let Some(output) = compile_with_real_kotlinc(CompilerTarget::Jvm, "fun main() {}", cx) {
            assert!(output.join("build/jvm/main.jar").is_file());
        }
    }

    /// Real multi-module compile on the JVM target; needs a Kotlin dist, so it is gated on
    /// `KOTLINC_SOURCES`.
    #[gpui_kit::test]
    fn compiles_a_multi_module_jvm_snippet_with_a_real_kotlinc(cx: &mut TestAppContext) {
        let code = "\
// MODULE: library
// FILE: Greeting.kt
fun greeting() = \"Hello\"
// MODULE: main(library)
// FILE: main.kt
fun main() { println(greeting()) }
";
        if let Some(output) = compile_with_real_kotlinc(CompilerTarget::Jvm, code, cx) {
            assert!(output.join("build/jvm/library.jar").is_file());
            assert!(output.join("build/jvm/main.jar").is_file());
        }
    }

    #[gpui_kit::test]
    fn compiles_a_snippet_with_a_real_kotlinc(cx: &mut TestAppContext) {
        let Some(sources) = std::env::var_os(kbox_core::env::KOTLINC_SOURCES) else {
            return;
        };

        let (result, entries) = run_compile(cx, Some(PathBuf::from(sources)));

        result.expect("compilation should succeed");
        let output = entries
            .iter()
            .find_map(|entry| entry.message.strip_prefix("Output is available here '"))
            .expect("output dir is reported")
            .trim_end_matches('\'');
        assert!(
            std::path::Path::new(output)
                .join("build/js/main.js")
                .is_file()
        );
    }
}
