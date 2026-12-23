//! Compiles one snippet in its own compiler process.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Error, bail};
use kbox_core::{CompilationResult, CompilerEnvironment, CompilerPhase, CompilerTarget};
use kbox_session_runner_client::session::{CompileCancel, CompilerSession};

/// How long a compile may take before kbox kills the compiler.
///
/// Snippets compile in seconds. The limit is for a compiler under development that hangs: some
/// clients give up without cancelling the call, which would leave the process running.
const COMPILE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Name of the file in the output directory that holds what the compiler printed.
///
/// A file, because some releases print a line for each of their hundreds of phases.
const STDOUT_FILE: &str = "compiler-stdout.txt";

/// What to compile, and with what.
#[derive(Debug)]
pub(crate) struct Job {
    pub(crate) environment: CompilerEnvironment,
    pub(crate) target: CompilerTarget,
    pub(crate) code: String,
    pub(crate) args: BTreeMap<CompilerPhase, Vec<String>>,
}

/// A finished compile, successful or not.
#[derive(Debug)]
pub(crate) struct Compiled {
    pub(crate) result: CompilationResult,
    /// Canonical, so the paths in diagnostics start with it.
    pub(crate) output_dir: PathBuf,
    /// The file with the compiler's own stdout, or `None` when it printed nothing.
    pub(crate) stdout_file: Option<PathBuf>,
    /// The call passed `-verbose`, so it wants the compiler's internal log messages.
    pub(crate) verbose: bool,
}

/// Kills the compiler when the call that waits for it goes away.
struct KillOnDrop(Arc<CompileCancel>);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Runs `job`. Dropping the future kills the compiler.
///
/// # Errors
///
/// Returns an error when the compiler can't run or doesn't finish, or the snippet doesn't parse.
/// Compile errors in the snippet are part of [`Compiled`].
pub(crate) async fn compile(job: Job) -> Result<Compiled, Error> {
    let cancel = Arc::new(CompileCancel::default());
    let _kill = KillOnDrop(cancel.clone());
    let compile = tokio::task::spawn_blocking(move || compile_blocking(&job, &cancel));
    match tokio::time::timeout(COMPILE_TIMEOUT, compile).await {
        Ok(result) => result.context("The compile stopped unexpectedly")?,
        Err(_elapsed) => bail!(
            "The compiler did not finish within {} seconds and was stopped",
            COMPILE_TIMEOUT.as_secs()
        ),
    }
}

fn compile_blocking(job: &Job, cancel: &CompileCancel) -> Result<Compiled, Error> {
    let output_dir = tempfile::Builder::new().prefix("kbox-").tempdir()?.keep();
    let output_dir = kbox_core::fs::canonicalize(&output_dir)?;
    let mut session = CompilerSession::start(&job.environment)?;
    cancel.attach(session.kill_handle());
    let result = kbox_core::compile(
        job.target,
        &mut session,
        &job.environment,
        &job.code,
        &output_dir,
        &job.args,
    );
    let closed = session.close();
    let result = result?;
    if let Err(error) = closed {
        log::warn!("failed to close the compiler session: {error}");
    }
    Ok(Compiled {
        stdout_file: save_stdout(&result, &output_dir)?,
        result,
        output_dir,
        verbose: job.args.values().flatten().any(|arg| arg == "-verbose"),
    })
}

fn save_stdout(result: &CompilationResult, output_dir: &Path) -> Result<Option<PathBuf>, Error> {
    let stdout: String = result
        .reports
        .iter()
        .flat_map(|report| &report.modules)
        .map(|(_, response)| response.stdout.as_str())
        .collect();
    if stdout.is_empty() {
        return Ok(None);
    }
    let path = output_dir.join(STDOUT_FILE);
    std::fs::write(&path, stdout)?;
    Ok(Some(path))
}
