use anyhow::{Error, anyhow};
use tonic::transport::Channel;

use crate::connection::DaemonConnection;
use crate::error::DaemonError;
use crate::proto;
use crate::proto::daemon_service_client::DaemonServiceClient;
use kbox_core::CompileResponse;
use kbox_core::compiler::{CompileRequest, CompilerExecutor};
use kbox_core::compiler_args::{CompilerArgsProvider, CompilerArgsRequest, CompilerArgsResponse};

#[derive(Clone)]
pub struct DaemonClient {
    rt: tokio::runtime::Handle,
    grpc: DaemonServiceClient<Channel>,
}

impl DaemonClient {
    pub(crate) fn new(rt: tokio::runtime::Handle, connection: DaemonConnection) -> Self {
        Self {
            rt,
            grpc: connection.client,
        }
    }
}

impl CompilerExecutor for DaemonClient {
    async fn compile(&self, request: CompileRequest) -> Result<CompileResponse, Error> {
        let proto_request = proto::CompileRequest::from(request);
        let mut grpc = self.grpc.clone();
        self.rt
            .spawn(async move { grpc.compile(proto_request).await })
            .await
            .map_err(|error| anyhow!("daemon request task failed: {error}"))?
            .map(tonic::Response::into_inner)
            .map(CompileResponse::from)
            .map_err(DaemonError::from)
            .map_err(|error| anyhow!(error.to_string()))
    }
}
impl CompilerArgsProvider for DaemonClient {
    async fn arguments(&self, request: CompilerArgsRequest) -> Result<CompilerArgsResponse, Error> {
        let proto_request = proto::CompilerArgsRequest::from(request);
        let mut grpc = self.grpc.clone();
        self.rt
            .spawn(async move { grpc.fetch_compiler_args(proto_request).await })
            .await
            .map_err(|error| anyhow!("daemon request task failed: {error}"))?
            .map(tonic::Response::into_inner)
            .map(CompilerArgsResponse::from)
            .map_err(DaemonError::from)
            .map_err(|error| anyhow!(error.to_string()))
    }
}
