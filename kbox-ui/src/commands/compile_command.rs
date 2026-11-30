use super::Command;
use crate::AppState;
use crate::model::FileSystemModel;
use crate::model::log::LogModel;
use anyhow::{Error, anyhow};
use async_trait::async_trait;
use gpui_kit::{AsyncApp, Context, Entity};
use kbox_core::compiler_env::CompilerEnvironment;
use kbox_core::{CompileResponse, Compiler, PipelineResponse, compile_js};
use kbox_daemon_client::service::DaemonService;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

/// Compiles a snippet through the daemon.
pub struct CompileCommand {
    pub code: String,
    /// Custom compiler args per pipeline stage.
    pub args: BTreeMap<Compiler, Vec<String>>,
}

impl CompileCommand {
    async fn run_pipeline(
        &self,
        service: &DaemonService,
        file_system: &Entity<FileSystemModel>,
        kotlinc_sources: Option<PathBuf>,
        cx: &mut AsyncApp,
    ) -> Result<(PipelineResponse, PathBuf), Error> {
        let kotlinc_path = kotlinc_sources.ok_or_else(|| {
            anyhow!(
                "Kotlin compiler sources path is not configured (set --kotlinc-sources or KOTLINC_SOURCES)"
            )
        })?;
        let compiler_env = CompilerEnvironment::from_sources(kotlinc_path)?;
        let output_dir = allocate_dir()?;

        // Point the OUTPUTS tree at the new dir before compiling, so
        // artifacts appear in it as they are written.
        file_system.update(cx, |file_system, cx| {
            file_system.set_root(output_dir.clone(), cx);
        });

        let pipeline_result = compile_js(
            service,
            &compiler_env,
            self.code.clone(),
            &output_dir,
            &self.args,
        )
        .await?;

        Ok((pipeline_result, output_dir))
    }
}

#[async_trait(?Send)]
impl Command for CompileCommand {
    async fn execute(&self, cx: &mut AsyncApp) -> Result<(), Error> {
        let (service, logs, file_system, kotlinc_sources) =
            cx.read_global(|state: &AppState, cx| {
                (
                    state.daemon.read(cx).service().clone(),
                    state.logs.clone(),
                    state.file_system.clone(),
                    state.kotlinc_sources.clone(),
                )
            });

        logs.update(cx, |logs, cx| {
            logs.clear(cx);
            logs.info("Starting Kotlin/JS compilation…", cx);
        });

        match self
            .run_pipeline(&service, &file_system, kotlinc_sources, cx)
            .await
        {
            Ok((pipeline_result, output_dir)) => {
                logs.update(cx, |logs, cx| {
                    report_response(logs, pipeline_result.klib, "klib", &output_dir, cx);
                    if let Some(js) = pipeline_result.js {
                        report_response(logs, js, "js", &output_dir, cx);
                    }
                });
                Ok(())
            }
            Err(error) => {
                logs.update(cx, |logs, cx| {
                    logs.error(format!("{error:#}"), cx);
                });
                Err(error)
            }
        }
    }
}

fn report_response(
    logs: &mut LogModel,
    response: CompileResponse,
    prefix: &str,
    output_dir: &Path,
    cx: &mut Context<LogModel>,
) {
    for diag in &response.diagnostics {
        logs.append_compiler(
            diag.severity.into(),
            format!("[{prefix}] {}", diag.location_and_message()),
            cx,
        );
    }

    if response.exit_code != 0 {
        logs.error(format!("{prefix} compilation failed"), cx);
    }

    logs.info(
        format!("Output is available here '{}'", output_dir.display()),
        cx,
    );
}

fn allocate_dir() -> Result<PathBuf, Error> {
    Ok(tempdir()?.keep())
}

#[cfg(test)]
mod tests {
    use super::CompileCommand;
    use crate::AppState;
    use crate::commands::Command;
    use crate::model::log::{LogEntry, LogEvent, LogLevel};
    use gpui_kit::TestAppContext;
    use kbox_daemon_client::service::DaemonService;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::rc::Rc;

    fn run_compile(
        cx: &mut TestAppContext,
        kotlinc_sources: Option<PathBuf>,
    ) -> (Result<(), anyhow::Error>, Vec<LogEntry>) {
        cx.update(|cx| {
            AppState::init(
                DaemonService::offline("test daemon unavailable"),
                kotlinc_sources,
                cx,
            );
        });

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
        let command = CompileCommand {
            code: "fun main() {}".to_string(),
            args: BTreeMap::new(),
        };

        cx.update(|cx| {
            cx.spawn(async move |cx| {
                let result = command.execute(cx).await;
                *outcome_slot.borrow_mut() = Some(result);
            })
            .detach();
        });
        cx.run_until_parked();

        let result = outcome
            .borrow_mut()
            .take()
            .expect("compile command should complete");
        let entries = recorded.borrow().clone();
        (result, entries)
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
}
