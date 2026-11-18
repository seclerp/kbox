use crate::error::DaemonError;
use crate::proto::daemon_service_client::DaemonServiceClient;
use tonic::transport::Channel;

pub(crate) struct DaemonConnection {
    pub client: DaemonServiceClient<Channel>,
}

impl DaemonConnection {
    pub(crate) async fn connect(port: u16) -> Result<DaemonConnection, DaemonError> {
        let endpoint_str = format!("http://127.0.0.1:{}", port);
        let channel = Channel::from_shared(endpoint_str)?.connect().await?;
        let client = DaemonServiceClient::new(channel);

        Ok(Self { client })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::DaemonProcess;
    use crate::proto::{CompileRequest, LogsRequest};
    use std::net::TcpListener;

    #[tokio::test]
    async fn test_connect_fails_without_daemon() {
        // Bind and release an ephemeral port, so nothing listens on it
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").expect("Failed to bind ephemeral port");
            listener.local_addr().unwrap().port()
        };

        let result = DaemonConnection::connect(port).await;
        assert!(
            matches!(result, Err(DaemonError::TransportError(_))),
            "connect to a closed port should fail with a transport error"
        );
    }

    #[tokio::test]
    async fn test_connect_to_spawned_daemon() {
        let test_port = 50152;

        let process = DaemonProcess::spawn(test_port)
            .await
            .expect("Failed to spawn daemon");
        let mut connection = DaemonConnection::connect(process.port)
            .await
            .expect("Failed to connect to daemon");

        // Verify logs stream works
        let logs_response = connection.client.subscribe_logs(LogsRequest {}).await;
        assert!(
            logs_response.is_ok(),
            "subscribe_logs should succeed: {:?}",
            logs_response
        );

        // Verify gRPC communication responds with expected validation error on empty request
        let compile_response = connection
            .client
            .compile(CompileRequest {
                compiler: 0,
                compiler_version: None,
                args: vec![],
                cwd: ".".to_string(),
                inputs: vec![],
                output_dir: String::new(),
            })
            .await;

        match compile_response {
            Err(status) => {
                assert_eq!(status.code(), tonic::Code::InvalidArgument);
                assert!(status.message().contains("from_sources must be specified"));
            }
            Ok(_) => panic!("Expected InvalidArgument error for empty compiler request"),
        }
    }
}
