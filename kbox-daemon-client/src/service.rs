use crate::client::DaemonClient;
use crate::connection::DaemonConnection;
use crate::process::DaemonProcess;
use anyhow::{Error, anyhow};
use kbox_core::CompileResponse;
use kbox_core::compiler::{CompileRequest, CompilerExecutor};
use kbox_core::compiler_args::{CompilerArgsProvider, CompilerArgsRequest, CompilerArgsResponse};
use std::fmt;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};

#[derive(Clone)]
pub struct DaemonService {
    status: watch::Receiver<DaemonStatus>,
    shutdown: mpsc::Sender<()>,
}

impl CompilerExecutor for DaemonService {
    async fn compile(&self, request: CompileRequest) -> Result<CompileResponse, Error> {
        match self.status() {
            DaemonStatus::Ready(client) => client.compile(request).await,
            DaemonStatus::Starting => Err(anyhow!("Daemon is still starting")),
            DaemonStatus::Failed(err) => Err(anyhow!("Daemon failed: {err}")),
            DaemonStatus::Stopped => Err(anyhow!("Daemon is stopped")),
        }
    }
}

impl CompilerArgsProvider for DaemonService {
    async fn arguments(&self, request: CompilerArgsRequest) -> Result<CompilerArgsResponse, Error> {
        match self.status() {
            DaemonStatus::Ready(client) => client.arguments(request).await,
            DaemonStatus::Starting => Err(anyhow!("Daemon is still starting")),
            DaemonStatus::Failed(err) => Err(anyhow!("Daemon failed: {err}")),
            DaemonStatus::Stopped => Err(anyhow!("Daemon is stopped")),
        }
    }
}

#[derive(Clone)]
pub enum DaemonStatus {
    Starting,
    Ready(DaemonClient),
    Failed(String),
    Stopped,
}

impl fmt::Debug for DaemonStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Starting => f.write_str("Starting"),
            Self::Ready(_) => f.write_str("Ready"),
            Self::Failed(message) => f.debug_tuple("Failed").field(message).finish(),
            Self::Stopped => f.write_str("Stopped"),
        }
    }
}

impl fmt::Display for DaemonStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Starting => f.write_str("Starting"),
            Self::Ready(_) => f.write_str("Ready"),
            Self::Failed(message) => write!(f, "Failed: {message}"),
            Self::Stopped => f.write_str("Stopped"),
        }
    }
}

impl DaemonService {
    pub fn launch(runtime: &Handle, port: u16) -> Self {
        let (status_tx, status_rx) = watch::channel(DaemonStatus::Starting);
        let (shutdown_tx, mut shutdown_rx) = mpsc::channel(1);
        let client_runtime = runtime.clone();

        drop(runtime.spawn(async move {
            let process = match DaemonProcess::spawn(port).await {
                Ok(process) => process,
                Err(error) => {
                    status_tx.send_replace(DaemonStatus::Failed(error.to_string()));
                    return;
                }
            };

            let connection = match DaemonConnection::connect(process.port).await {
                Ok(connection) => connection,
                Err(error) => {
                    let message = error.to_string();
                    let _ = tokio::task::spawn_blocking(move || drop(process)).await;
                    status_tx.send_replace(DaemonStatus::Failed(message));
                    return;
                }
            };

            status_tx.send_replace(DaemonStatus::Ready(DaemonClient::new(
                client_runtime,
                connection,
            )));

            tokio::select! {
                _ = status_tx.closed() => {},
                _ = shutdown_rx.recv() => {},
            }

            let _ = tokio::task::spawn_blocking(move || drop(process)).await;
            status_tx.send_replace(DaemonStatus::Stopped);
        }));

        Self {
            status: status_rx,
            shutdown: shutdown_tx,
        }
    }

    /// A daemon-free service for UI tests and preview states.
    pub fn offline(reason: impl Into<String>) -> Self {
        let (status_tx, status_rx) = watch::channel(DaemonStatus::Failed(reason.into()));
        drop(status_tx);
        let (shutdown, shutdown_rx) = mpsc::channel(1);
        drop(shutdown_rx);
        Self {
            status: status_rx,
            shutdown,
        }
    }

    pub fn status(&self) -> DaemonStatus {
        self.status.borrow().clone()
    }

    /// Returns `None` when the lifecycle task has ended and dropped its status sender.
    pub async fn changed(&mut self) -> Option<DaemonStatus> {
        self.status.changed().await.ok()?;
        Some(self.status())
    }

    pub async fn shutdown(&self) {
        let mut status = self.status.clone();
        if matches!(*status.borrow(), DaemonStatus::Stopped) {
            return;
        }

        if self.shutdown.send(()).await.is_err() {
            return;
        }

        let _ = status
            .wait_for(|current| matches!(current, DaemonStatus::Stopped))
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kbox_core::CompilerTarget;
    use kbox_core::compiler::{CompileRequest, CompilerExecutor};

    #[tokio::test]
    async fn launch_publishes_ready_compiles_and_shuts_down() {
        let test_port = 50153;
        let mut service = DaemonService::launch(&Handle::current(), test_port);

        let client = loop {
            match service.status() {
                DaemonStatus::Ready(client) => break client,
                DaemonStatus::Failed(message) => panic!("daemon failed to start: {message}"),
                DaemonStatus::Stopped => panic!("daemon stopped before becoming ready"),
                DaemonStatus::Starting => {
                    service
                        .changed()
                        .await
                        .expect("lifecycle task should stay alive while starting");
                }
            }
        };

        // Domain request without compiler JAR files: the daemon rejects it with InvalidArgument
        let result = client
            .compile(CompileRequest {
                compiler_target: CompilerTarget::Js,
                compiler_jar_files: vec![],
                args: vec![],
                cwd: String::new(),
                output_dir: String::new(),
            })
            .await;

        let error = result.expect_err("Expected an error for a request without compiler JAR files");
        assert!(
            error
                .to_string()
                .contains("compiler_jar_files must not be empty"),
            "unexpected error: {error}"
        );

        service.shutdown().await;
        assert!(matches!(service.status(), DaemonStatus::Stopped));
    }

    #[tokio::test]
    async fn offline_service_reports_failure_and_closed_status_stream() {
        let mut service = DaemonService::offline("test daemon unavailable");

        assert!(matches!(
            service.status(),
            DaemonStatus::Failed(message) if message == "test daemon unavailable"
        ));
        assert!(service.changed().await.is_none());
    }
}
