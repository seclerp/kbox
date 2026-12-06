#![allow(clippy::all)]

use std::path::PathBuf;

use crate::proto::CompileRequest as ProtoCompileRequest;
use crate::proto::CompileResponse as ProtoCompileResponse;
use crate::proto::CompilerArgInfo as ProtoCompilerArgInfo;
use crate::proto::CompilerArgsRequest as ProtoCompilerArgsRequest;
use crate::proto::CompilerArgsResponse as ProtoCompilerArgsResponse;
use crate::proto::CompilerDiagnostic as ProtoCompilerDiagnostic;
use crate::proto::CompilerTarget as ProtoCompilerTarget;
use crate::proto::DiagnosticLocation as ProtoDiagnosticLocation;
use crate::proto::DiagnosticSeverity as ProtoDiagnosticSeverity;

tonic::include_proto!("dev.kbox.daemon");

//
// Proto-to-domain model mappings

impl From<ProtoDiagnosticLocation> for kbox_core::DiagnosticLocation {
    fn from(proto: ProtoDiagnosticLocation) -> Self {
        Self {
            path: PathBuf::from(proto.path),
            line: proto.line,
            column: proto.column,
            line_end: proto.line_end,
            column_end: proto.column_end,
            line_content: proto.line_content,
        }
    }
}

impl From<ProtoCompilerDiagnostic> for kbox_core::CompilerDiagnostic {
    fn from(proto: ProtoCompilerDiagnostic) -> Self {
        Self {
            severity: proto.severity().into(),
            message: proto.message,
            location: proto.location.map(kbox_core::DiagnosticLocation::from),
        }
    }
}

impl From<ProtoDiagnosticSeverity> for kbox_core::DiagnosticSeverity {
    fn from(proto: ProtoDiagnosticSeverity) -> Self {
        match proto {
            ProtoDiagnosticSeverity::Unspecified => Self::Unspecified,
            ProtoDiagnosticSeverity::Info => Self::Info,
            ProtoDiagnosticSeverity::Warning => Self::Warning,
            ProtoDiagnosticSeverity::StrongWarning => Self::StrongWarning,
            ProtoDiagnosticSeverity::Error => Self::Error,
            ProtoDiagnosticSeverity::Exception => Self::Exception,
            ProtoDiagnosticSeverity::Logging => Self::Logging,
            ProtoDiagnosticSeverity::Output => Self::Output,
            ProtoDiagnosticSeverity::Other => Self::Other,
        }
    }
}

impl From<ProtoCompileResponse> for kbox_core::CompileResponse {
    fn from(proto: ProtoCompileResponse) -> Self {
        Self {
            exit_code: proto.exit_code_value,
            diagnostics: proto
                .diagnostics
                .into_iter()
                .map(kbox_core::CompilerDiagnostic::from)
                .collect(),
            stdout: proto.stdout,
            time_ms: proto.time_ms,
        }
    }
}

impl From<kbox_core::CompilerTarget> for ProtoCompilerTarget {
    fn from(value: kbox_core::CompilerTarget) -> Self {
        match value {
            kbox_core::CompilerTarget::Js => ProtoCompilerTarget::Js,
        }
    }
}

impl From<kbox_core::compiler::CompileRequest> for ProtoCompileRequest {
    fn from(request: kbox_core::compiler::CompileRequest) -> Self {
        Self {
            compiler_target: ProtoCompilerTarget::from(request.compiler_target).into(),
            compiler_jar_files: request.compiler_jar_files,
            args: request.args,
            cwd: request.cwd,
            output_dir: request.output_dir,
        }
    }
}

impl From<ProtoCompilerArgInfo> for kbox_core::compiler_args::CompilerArg {
    fn from(proto: ProtoCompilerArgInfo) -> Self {
        Self {
            name: proto.flag,
            description: proto.description,
            is_obsolete: proto.is_obsolete,
        }
    }
}

impl From<ProtoCompilerArgsResponse> for kbox_core::compiler_args::CompilerArgsResponse {
    fn from(proto: ProtoCompilerArgsResponse) -> Self {
        Self {
            args: proto
                .args
                .into_iter()
                .map(kbox_core::compiler_args::CompilerArg::from)
                .collect(),
        }
    }
}

impl From<kbox_core::compiler_args::CompilerArgsRequest> for ProtoCompilerArgsRequest {
    fn from(request: kbox_core::compiler_args::CompilerArgsRequest) -> Self {
        Self {
            target: ProtoCompilerTarget::from(request.compiler_target).into(),
            compiler_jar_files: request.compiler_jar_files,
            cwd: request.cwd,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_proto_structs() {
        let req = ProtoCompileRequest {
            compiler_target: ProtoCompilerTarget::Js.into(),
            compiler_jar_files: vec!["/tmp/kotlinc/lib/kotlin-compiler.jar".to_string()],
            args: vec!["-Xir-produce-js".to_string()],
            cwd: "/tmp".to_string(),
            output_dir: "/tmp/out".to_string(),
        };

        assert_eq!(req.compiler_target, ProtoCompilerTarget::Js as i32);
        assert_eq!(
            req.compiler_jar_files,
            vec!["/tmp/kotlinc/lib/kotlin-compiler.jar"]
        );
        assert_eq!(req.cwd, "/tmp");
        assert_eq!(req.args, vec!["-Xir-produce-js"]);
        assert_eq!(req.output_dir, "/tmp/out");
    }

    #[test]
    fn test_from_proto_compile_response() {
        let proto_response = ProtoCompileResponse {
            exit_code_value: 0,
            stdout: "Compilation success".to_string(),
            time_ms: 123,
            diagnostics: vec![ProtoCompilerDiagnostic {
                severity: 4,
                message: "Error message".to_string(),
                location: Some(ProtoDiagnosticLocation {
                    path: "sources/main.kt".to_string(),
                    line: 1,
                    column: 5,
                    line_end: 1,
                    column_end: 10,
                    line_content: Some("fun main()".to_string()),
                }),
            }],
            ..Default::default()
        };

        let response = kbox_core::CompileResponse::from(proto_response);
        assert_eq!(response.exit_code, 0);
        assert_eq!(response.stdout, "Compilation success");
        assert_eq!(response.time_ms, 123);
        assert_eq!(response.diagnostics.len(), 1);

        let diag = &response.diagnostics[0];
        assert_eq!(diag.severity, kbox_core::DiagnosticSeverity::Error);
        assert_eq!(diag.message, "Error message");

        let loc = diag.location.as_ref().unwrap();
        assert_eq!(loc.path, PathBuf::from("sources/main.kt"));
        assert_eq!(loc.line, 1);
        assert_eq!(loc.column, 5);
        assert_eq!(loc.line_end, 1);
        assert_eq!(loc.column_end, 10);
        assert_eq!(loc.line_content, Some("fun main()".to_string()));
    }

    #[test]
    fn test_from_domain_compile_request() {
        let request = kbox_core::compiler::CompileRequest {
            compiler_target: kbox_core::CompilerTarget::Js,
            compiler_jar_files: vec!["/tmp/kotlinc/lib/kotlin-compiler.jar".to_string()],
            args: vec!["-ir-output-name".to_string(), "main".to_string()],
            cwd: "/tmp".to_string(),
            output_dir: "/tmp/build/js".to_string(),
        };

        let proto = ProtoCompileRequest::from(request);
        assert_eq!(proto.compiler_target, ProtoCompilerTarget::Js as i32);
        assert_eq!(
            proto.compiler_jar_files,
            vec!["/tmp/kotlinc/lib/kotlin-compiler.jar"]
        );
        assert_eq!(proto.args, vec!["-ir-output-name", "main"]);
        assert_eq!(proto.cwd, "/tmp");
        assert_eq!(proto.output_dir, "/tmp/build/js");
    }
}
