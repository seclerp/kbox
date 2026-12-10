use std::backtrace::Backtrace;
use std::fmt::{self, Display, Formatter};
use std::io;

/// Error returned by the compiler catalog operations.
///
/// Callers use the `is_xxx()` helpers to decide how to react, and never inspect the internal kind.
#[derive(Debug)]
pub struct CompilersError {
    kind: ErrorKind,
    backtrace: Backtrace,
}

#[derive(Debug)]
enum ErrorKind {
    Cancelled,
    Network(String),
    ChecksumMismatch { expected: String, actual: String },
    Io(io::Error),
    Archive(String),
    InvalidRelease(String),
}

impl CompilersError {
    fn new(kind: ErrorKind) -> Self {
        Self {
            kind,
            backtrace: Backtrace::capture(),
        }
    }

    pub(crate) fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled)
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Network(message.into()))
    }

    pub(crate) fn checksum_mismatch(
        expected: impl Into<String>,
        actual: impl Into<String>,
    ) -> Self {
        Self::new(ErrorKind::ChecksumMismatch {
            expected: expected.into(),
            actual: actual.into(),
        })
    }

    pub(crate) fn archive(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Archive(message.into()))
    }

    pub(crate) fn invalid_release(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidRelease(message.into()))
    }

    pub fn backtrace(&self) -> &Backtrace {
        &self.backtrace
    }

    /// Returns `true` when the operation was stopped by the user.
    pub fn is_cancelled(&self) -> bool {
        matches!(self.kind, ErrorKind::Cancelled)
    }

    /// Returns `true` when GitHub or the download server could not be reached or answered with an error.
    pub fn is_network(&self) -> bool {
        matches!(self.kind, ErrorKind::Network(_))
    }

    /// Returns `true` when the downloaded archive does not match the published SHA-256.
    pub fn is_checksum_mismatch(&self) -> bool {
        matches!(self.kind, ErrorKind::ChecksumMismatch { .. })
    }
}

impl Display for CompilersError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ErrorKind::Cancelled => write!(f, "Operation was cancelled"),
            ErrorKind::Network(message) => write!(f, "Network request failed: {message}"),
            ErrorKind::ChecksumMismatch { expected, actual } => {
                write!(f, "Checksum mismatch: expected {expected}, got {actual}")
            }
            ErrorKind::Io(error) => write!(f, "I/O error: {error}"),
            ErrorKind::Archive(message) => write!(f, "Invalid archive: {message}"),
            ErrorKind::InvalidRelease(message) => write!(f, "Invalid compiler release: {message}"),
        }
    }
}

impl std::error::Error for CompilersError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ErrorKind::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for CompilersError {
    fn from(error: io::Error) -> Self {
        Self::new(ErrorKind::Io(error))
    }
}
