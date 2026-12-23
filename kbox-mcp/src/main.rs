//! kbox without a window: an MCP server on stdin and stdout for AI agents.
//!
//! Only MCP messages go to stdout. Logs go to stderr and the kbox log file.

mod compile;
mod compiler;
mod installs;
mod report;
mod run;
mod server;
#[cfg(test)]
mod test_support;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Error};
use clap::Parser;
use kbox_compilers::{CompilerStore, GitHubReleases};
use kbox_core::env::KOTLINC_SOURCES;
use kbox_core::{load_selected_compiler_version, logging, paths};
use rmcp::ServiceExt as _;
use rmcp::service::RunningServiceCancellationToken;

use crate::compiler::Compilers;
use crate::server::Kbox;

#[derive(Parser, Debug)]
#[command(
    name = "kbox-mcp",
    version,
    about = "MCP server that compiles and runs Kotlin snippets for AI agents. Speaks MCP on stdin and stdout."
)]
struct Cli {
    #[arg(
        long,
        env = KOTLINC_SOURCES,
        help = "Kotlin checkout with a built dist/, offered to agents as the `local` compiler"
    )]
    kotlinc_sources: Option<PathBuf>,
}

fn main() -> Result<(), Error> {
    let cli = Cli::parse();
    logging::init();
    log::info!("kbox-mcp {} starting", env!("CARGO_PKG_VERSION"));

    let compilers = Compilers {
        source: Arc::new(GitHubReleases::new()),
        store: CompilerStore::new(paths::compilers_dir()),
        local_sources: cli
            .kotlinc_sources
            .map(std::path::absolute)
            .transpose()
            .context("Invalid --kotlinc-sources")?,
        saved_choice: || load_selected_compiler_version().ok().flatten(),
    };
    let kbox = Kbox::new(compilers, Arc::new(kbox_program_runner::run));

    let runtime = tokio::runtime::Runtime::new()?;
    let result = runtime.block_on(serve(kbox));
    // A pending read of stdin or a download can't be interrupted: leave them behind.
    runtime.shutdown_background();
    result
}

/// Serves until the client disconnects or the process is asked to stop.
async fn serve(kbox: Kbox) -> Result<(), Error> {
    let service = kbox.serve(rmcp::transport::stdio()).await?;
    tokio::spawn(cancel_on_signal(service.cancellation_token()));
    let reason = service.waiting().await?;
    log::info!("kbox-mcp stopping: {reason:?}");
    Ok(())
}

/// Ends the service on a stop signal, so running compilers and programs are killed first.
async fn cancel_on_signal(service: RunningServiceCancellationToken) {
    stop_signal().await;
    service.cancel();
}

#[cfg(unix)]
async fn stop_signal() {
    use tokio::signal::unix::{SignalKind, signal};

    match signal(SignalKind::terminate()) {
        Ok(mut terminate) => {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        Err(error) => {
            log::warn!("failed to listen for SIGTERM: {error}");
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

#[cfg(not(unix))]
async fn stop_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
