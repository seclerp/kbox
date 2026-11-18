use super::Command;
use crate::AppState;
use crate::model::log::LogModel;
use anyhow::Error;
use async_trait::async_trait;
use gpui_kit::{AsyncApp, Context};
use kbox_core::{CompileResponse, compile_js};
use std::path::PathBuf;
use tempfile::tempdir;

/// Compiles a snippet through the daemon.
pub struct CompileCommand {
    pub code: String,
    pub args: Vec<String>,
}

#[async_trait(?Send)]
impl Command for CompileCommand {
    async fn execute(&self, _cx: &mut AsyncApp) {
        let code = self.code.clone();
        let output_dir = allocate_dir().expect("temp directory");

        let (service, logs, file_system, kotlinc_sources) =
            _cx.read_global(|state: &AppState, cx| {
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

        // Point the OUTPUTS tree at the new dir before compiling, so
        // artifacts appear in it as they are written.
        file_system.update(_cx, |file_system, cx| {
            file_system.set_root(output_dir.clone(), cx);
        });

        logs.update(_cx, |logs, cx| {
            logs.clear(cx);
            logs.info("Starting Kotlin/JS compilation…", cx);
        });

        let pipeline_result = compile_js(&service, kotlinc_sources, code, &output_dir)
            .await
            .unwrap();

        logs.update(_cx, |logs, cx| {
            report_response(logs, pipeline_result.klib, "klib", &output_dir, cx);
            if let Some(js) = pipeline_result.js {
                report_response(logs, js, "js", &output_dir, cx);
            }
        });
    }
}

fn report_response(
    logs: &mut LogModel,
    response: CompileResponse,
    prefix: &str,
    output_dir: &PathBuf,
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
        format!(
            "Output is available here '{}'",
            output_dir.to_str().unwrap()
        ),
        cx,
    )
}

fn allocate_dir() -> Result<PathBuf, Error> {
    Ok(tempdir()?.keep())
}
