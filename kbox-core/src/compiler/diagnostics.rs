use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerDiagnostic {
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub location: Option<DiagnosticLocation>,
}

impl std::fmt::Display for CompilerDiagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.location {
            Some(loc) => write!(
                f,
                "{}: {}:{}:{}: {}",
                self.severity,
                loc.path.display(),
                loc.line,
                loc.column,
                self.message
            ),
            None => write!(f, "{}: {}", self.severity, self.message),
        }
    }
}

impl CompilerDiagnostic {
    /// `path:line:column: message` (or just the message without a location),
    /// without the severity — the caller prefixes the level itself.
    pub fn location_and_message(&self) -> String {
        match &self.location {
            Some(loc) => format!(
                "{}:{}:{}: {}",
                loc.path.display(),
                loc.line,
                loc.column,
                self.message
            ),
            None => self.message.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticLocation {
    pub path: PathBuf,
    pub line: i32,
    pub column: i32,
    pub line_end: i32,
    pub column_end: i32,
    pub line_content: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Unspecified = 0,
    Info = 1,
    Warning = 2,
    StrongWarning = 3,
    Error = 4,
    Exception = 5,
    Logging = 6,
    Output = 7,
    Other = 8,
}

impl DiagnosticSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unspecified => "unspecified",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::StrongWarning => "strong warning",
            Self::Error => "error",
            Self::Exception => "exception",
            Self::Logging => "log",
            Self::Output => "output",
            Self::Other => "other",
        }
    }
}

impl std::fmt::Display for DiagnosticSeverity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_and_message_with_location() {
        let diag = CompilerDiagnostic {
            severity: DiagnosticSeverity::Error,
            message: "unresolved reference: foo".to_string(),
            location: Some(DiagnosticLocation {
                path: PathBuf::from("main.kt"),
                line: 1,
                column: 9,
                line_end: 1,
                column_end: 12,
                line_content: None,
            }),
        };

        assert_eq!(
            diag.location_and_message(),
            "main.kt:1:9: unresolved reference: foo"
        );
    }

    #[test]
    fn location_and_message_without_location() {
        let diag = CompilerDiagnostic {
            severity: DiagnosticSeverity::Error,
            message: "something failed".to_string(),
            location: None,
        };

        assert_eq!(diag.location_and_message(), "something failed");
    }

    #[test]
    fn display_still_includes_severity() {
        let diag = CompilerDiagnostic {
            severity: DiagnosticSeverity::Error,
            message: "unresolved reference: foo".to_string(),
            location: Some(DiagnosticLocation {
                path: PathBuf::from("main.kt"),
                line: 1,
                column: 9,
                line_end: 1,
                column_end: 12,
                line_content: None,
            }),
        };

        assert_eq!(
            format!("{diag}"),
            "error: main.kt:1:9: unresolved reference: foo"
        );
    }
}
