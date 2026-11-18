use std::time::Duration;

#[derive(Debug)]
pub enum DaemonError {
    BinaryNotFound(String),
    SpawnFailed(std::io::Error),
    ProcessTerminated(String),
    TimeoutWaitingForPort { port: u16, timeout: Duration },
    TransportError(tonic::transport::Error),
    InvalidUri(tonic::codegen::http::uri::InvalidUri),
    IoError(std::io::Error),
    RequestFailed { code: tonic::Code, message: String },
}

impl std::fmt::Display for DaemonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DaemonError::BinaryNotFound(msg) => {
                write!(f, "{}", msg)
            }
            DaemonError::SpawnFailed(err) => {
                write!(f, "Failed to spawn kbox-daemon process: {}", err)
            }
            DaemonError::ProcessTerminated(msg) => {
                write!(f, "Daemon process terminated unexpectedly: {}", msg)
            }
            DaemonError::TimeoutWaitingForPort { port, timeout } => {
                write!(
                    f,
                    "Timed out after {:?} waiting for kbox-daemon to start on port {}",
                    timeout, port,
                )
            }
            DaemonError::TransportError(err) => {
                write!(f, "gRPC transport error connecting to kbox-daemon: {}", err)
            }
            DaemonError::InvalidUri(err) => {
                write!(f, "Invalid daemon URI: {}", err)
            }
            DaemonError::IoError(err) => {
                write!(f, "I/O error: {}", err)
            }
            DaemonError::RequestFailed { code, message } => {
                write!(
                    f,
                    "Request failed with code '{}' and message '{}'",
                    code, message
                )
            }
        }
    }
}

impl std::error::Error for DaemonError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DaemonError::SpawnFailed(err) | DaemonError::IoError(err) => Some(err),
            DaemonError::TransportError(err) => Some(err),
            DaemonError::InvalidUri(err) => Some(err),
            _ => None,
        }
    }
}

impl From<tonic::codegen::http::uri::InvalidUri> for DaemonError {
    fn from(err: tonic::codegen::http::uri::InvalidUri) -> Self {
        DaemonError::InvalidUri(err)
    }
}

impl From<tonic::transport::Error> for DaemonError {
    fn from(err: tonic::transport::Error) -> Self {
        DaemonError::TransportError(err)
    }
}

impl From<std::io::Error> for DaemonError {
    fn from(err: std::io::Error) -> Self {
        DaemonError::IoError(err)
    }
}

impl From<tonic::Status> for DaemonError {
    fn from(status: tonic::Status) -> Self {
        DaemonError::RequestFailed {
            code: status.code(),
            message: status.to_string(),
        }
    }
}
