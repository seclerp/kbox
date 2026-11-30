use super::Command;
use crate::AppState;
use crate::model::FileSystemModel;
use crate::model::log::LogModel;
use anyhow::Error;
use async_trait::async_trait;
use gpui_kit::{AsyncApp, Context, Entity};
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
        kotlinc_sources: Option<String>,
        cx: &mut AsyncApp,
    ) -> Result<(PipelineResponse, PathBuf), Error> {
        let output_dir = allocate_dir()?;

        // Point the OUTPUTS tree at the new dir before compiling, so
        // artifacts appear in it as they are written.
        file_system.update(cx, |file_system, cx| {
            file_system.set_root(output_dir.clone(), cx);
        });

        let pipeline_result = compile_js(
            service,
            kotlinc_sources,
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
                    state
                        .kotlinc_sources
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string()),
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
