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
    Network(String),
    Io(io::Error),
}

impl CompilersError {
    fn new(kind: ErrorKind) -> Self {
        Self {
            kind,
            backtrace: Backtrace::capture(),
        }
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Network(message.into()))
    }

    pub fn backtrace(&self) -> &Backtrace {
        &self.backtrace
    }

    /// Returns `true` when GitHub or the download server could not be reached or answered with an error.
    pub fn is_network(&self) -> bool {
        matches!(self.kind, ErrorKind::Network(_))
    }
}

impl Display for CompilersError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ErrorKind::Network(message) => write!(f, "Network request failed: {message}"),
            ErrorKind::Io(error) => write!(f, "I/O error: {error}"),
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
