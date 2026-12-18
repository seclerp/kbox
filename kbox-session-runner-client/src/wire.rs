//! The kbox ↔ compiler-runner wire contract: one JSON object per line over the runner's
//! stdin/stdout.
//!
//! Requests are `{"id","method","params"}`; replies are `{"id","result"}` or `{"id","error"}`
//! and carry the request's `id`. Each operation is a [`Method`] variant paired with its own
//! params and result types through a [`RunnerMethod`] impl, so the reply type follows from the
//! request.
//!
//! This file is the only hand-written definition of the payloads. Items marked `#[typeshare]`
//! are exported to the Kotlin runner as `kbox-session-runner/src/main/kotlin/Protocol.kt`,
//! which is generated and committed, never edited by hand:
//!
//! ```text
//! typeshare kbox-session-runner-client/src --lang=kotlin --java-package=dev.kbox.session.runner --output-file=kbox-session-runner/src/main/kotlin/Protocol.kt
//! ```
//!
//! Rules for everything in this file:
//! - Enums stay unit-only ([`Method`], [`WireTarget`], [`WireSeverity`]). A new operation is a
//!   new [`Method`] variant with its own params and result structs plus a [`RunnerMethod`] impl,
//!   never a data-carrying enum. The Kotlin side then needs a `RunnerHandler` method and golden
//!   samples in `kbox-session-runner/src/test/resources/protocol/`.
//! - No `u64`/`i64`/`usize`/`isize`: typeshare rejects them, so the wire uses 32-bit integers.
//!   A value that needs 64 bits must use `#[typeshare(serialized_as = "String")]`.
//! - `Option` fields carry `skip_serializing_if = "Option::is_none"`, so Rust omits them the
//!   same way kotlinx omits `= null` defaults and both sides emit identical lines.
//! - Payload structs use `deny_unknown_fields`; kotlinx rejects unknown keys by default.
//! - Doc comments on exported items are copied into `Protocol.kt` as-is, so they avoid Rust
//!   intra-doc links.
//! - The envelopes ([`RequestEnvelope`], [`ReplyEnvelope`]) are not exported. The hand-written
//!   Kotlin envelopes must declare their fields in the same order: `id, method, params` and
//!   `id, result, error`.

use kbox_core::compiler::{
    CompileRequest, CompilerDiagnostic, CompilerExecutionResponse, CompilerTarget,
    DiagnosticLocation, DiagnosticSeverity,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use typeshare::typeshare;

/// Operations the runner can execute.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    Compile,
}

/// Params of the `compile` method: one compiler invocation.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompileParams {
    pub target: WireTarget,
    pub args: Vec<String>,
}

/// Result of the `compile` method. Compile errors are reported here, as a non-zero exit code
/// plus diagnostics, not as an error reply.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompileResult {
    pub exit_code: i32,
    pub diagnostics: Vec<WireDiagnostic>,
    /// Everything printed to `System.out` while the step ran.
    pub stdout: String,
    pub time_ms: u32,
}

/// The shared error shape of every method: the runner couldn't run the step.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireError {
    pub message: String,
}

/// One compiler message.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireDiagnostic {
    pub severity: WireSeverity,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<WireLocation>,
}

/// Source position of a diagnostic.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireLocation {
    pub path: String,
    pub line: u32,
    pub column: u32,
    pub line_end: u32,
    pub column_end: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_content: Option<String>,
}

/// Compiler backends the runner knows.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireTarget {
    #[serde(rename = "JS")]
    Js,
    /// Both wasm-js and wasm-wasi: the `-Xwasm-target` arg picks one.
    #[serde(rename = "WASM")]
    Wasm,
    #[serde(rename = "JVM")]
    Jvm,
}

/// Mirrors the runner's `compiler/DiagnosticSeverity.kt`.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WireSeverity {
    Info,
    Warning,
    StrongWarning,
    Error,
    Exception,
    Logging,
    Output,
    Other,
}

/// Pairs a [`Method`] with its params and result types.
pub trait RunnerMethod {
    const METHOD: Method;
    type Params: Serialize;
    type Result: DeserializeOwned;
}

/// Marker for [`Method::Compile`].
#[derive(Debug)]
pub enum Compile {}

impl RunnerMethod for Compile {
    const METHOD: Method = Method::Compile;
    type Params = CompileParams;
    type Result = CompileResult;
}

/// A request line: `{"id","method","params"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestEnvelope<P> {
    pub id: u32,
    pub method: Method,
    pub params: P,
}

/// A reply line: `{"id","result"}` or `{"id","error"}`. A valid reply carries exactly one of
/// `result` and `error`; the session rejects anything else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyEnvelope<R> {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<R>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<WireError>,
}

impl From<&CompileRequest> for CompileParams {
    fn from(request: &CompileRequest) -> Self {
        Self {
            target: match request.compiler_target {
                CompilerTarget::Js => WireTarget::Js,
                CompilerTarget::WasmJs | CompilerTarget::WasmWasi => WireTarget::Wasm,
                CompilerTarget::Jvm => WireTarget::Jvm,
            },
            args: request.args.clone(),
        }
    }
}

impl From<WireSeverity> for DiagnosticSeverity {
    fn from(severity: WireSeverity) -> Self {
        match severity {
            WireSeverity::Info => Self::Info,
            WireSeverity::Warning => Self::Warning,
            WireSeverity::StrongWarning => Self::StrongWarning,
            WireSeverity::Error => Self::Error,
            WireSeverity::Exception => Self::Exception,
            WireSeverity::Logging => Self::Logging,
            WireSeverity::Output => Self::Output,
            WireSeverity::Other => Self::Other,
        }
    }
}

fn saturating_i32(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

impl From<WireLocation> for DiagnosticLocation {
    fn from(location: WireLocation) -> Self {
        Self {
            path: PathBuf::from(location.path),
            line: saturating_i32(location.line),
            column: saturating_i32(location.column),
            line_end: saturating_i32(location.line_end),
            column_end: saturating_i32(location.column_end),
            line_content: location.line_content,
        }
    }
}

impl From<WireDiagnostic> for CompilerDiagnostic {
    fn from(diagnostic: WireDiagnostic) -> Self {
        Self {
            severity: diagnostic.severity.into(),
            message: diagnostic.message,
            location: diagnostic.location.map(DiagnosticLocation::from),
        }
    }
}

impl From<CompileResult> for CompilerExecutionResponse {
    fn from(result: CompileResult) -> Self {
        Self {
            exit_code: result.exit_code,
            diagnostics: result
                .diagnostics
                .into_iter()
                .map(CompilerDiagnostic::from)
                .collect(),
            stdout: result.stdout,
            time_ms: i64::from(result.time_ms),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: &str =
        include_str!("../../kbox-session-runner/src/test/resources/protocol/compile.request.json");
    const WASM_REQUEST: &str = include_str!(
        "../../kbox-session-runner/src/test/resources/protocol/compile.request.wasm.json"
    );
    const JVM_REQUEST: &str = include_str!(
        "../../kbox-session-runner/src/test/resources/protocol/compile.request.jvm.json"
    );
    const RESULT: &str =
        include_str!("../../kbox-session-runner/src/test/resources/protocol/compile.result.json");
    const ERROR: &str =
        include_str!("../../kbox-session-runner/src/test/resources/protocol/error.json");

    type CompileReply = ReplyEnvelope<<Compile as RunnerMethod>::Result>;

    #[test]
    fn compile_request_decodes_and_round_trips() {
        let request: RequestEnvelope<CompileParams> =
            serde_json::from_str(REQUEST.trim_end()).expect("decode request");

        assert_eq!(request.id, 1);
        assert_eq!(request.method, Method::Compile);
        assert_eq!(request.params.target, WireTarget::Js);
        assert_eq!(
            request.params.args,
            [
                "/tmp/kbox/sources/program/main.kt",
                "-Xir-produce-klib-dir",
                "-libraries",
                "/kotlinc/lib/kotlin-stdlib-js.klib",
                "-ir-output-dir",
                "/tmp/kbox/build/klib",
                "-ir-output-name",
                "main",
            ]
        );
        assert_eq!(
            serde_json::to_string(&request).expect("encode request"),
            REQUEST.trim_end()
        );
    }

    #[test]
    fn target_requests_decode_and_round_trip() {
        for (line, target) in [
            (WASM_REQUEST, WireTarget::Wasm),
            (JVM_REQUEST, WireTarget::Jvm),
        ] {
            let request: RequestEnvelope<CompileParams> =
                serde_json::from_str(line.trim_end()).expect("decode request");

            assert_eq!(request.params.target, target);
            assert_eq!(
                serde_json::to_string(&request).expect("encode request"),
                line.trim_end()
            );
        }
    }

    #[test]
    fn compile_result_decodes_and_round_trips() {
        let reply: CompileReply = serde_json::from_str(RESULT.trim_end()).expect("decode reply");

        assert_eq!(reply.id, 1);
        assert_eq!(reply.error, None);
        let result = reply.result.as_ref().expect("result");
        assert_eq!(result.exit_code, 1);
        assert_eq!(result.time_ms, 120);
        assert_eq!(result.stdout, "héllo ✓\n");

        let severities: Vec<WireSeverity> = result.diagnostics.iter().map(|d| d.severity).collect();
        assert_eq!(
            severities,
            [
                WireSeverity::Error,
                WireSeverity::Warning,
                WireSeverity::Logging
            ]
        );
        let second = result.diagnostics[1].location.as_ref().expect("location");
        assert_eq!(second.line_content, None);
        assert!(result.diagnostics[2].location.is_none());

        assert_eq!(
            serde_json::to_string(&reply).expect("encode reply"),
            RESULT.trim_end()
        );
    }

    #[test]
    fn error_reply_decodes_and_round_trips() {
        let reply: CompileReply = serde_json::from_str(ERROR.trim_end()).expect("decode reply");

        assert_eq!(reply.result, None);
        assert_eq!(
            reply.error,
            Some(WireError {
                message: "Compilation execution failed: boom".to_string(),
            })
        );
        assert_eq!(
            serde_json::to_string(&reply).expect("encode reply"),
            ERROR.trim_end()
        );
    }

    #[test]
    fn request_rejects_unknown_envelope_field() {
        let line = r#"{"id":1,"method":"compile","params":{"target":"JS","args":[]},"extra":true}"#;

        serde_json::from_str::<RequestEnvelope<CompileParams>>(line)
            .expect_err("unknown envelope field must fail");
    }

    #[test]
    fn params_reject_unknown_field() {
        let line = r#"{"id":1,"method":"compile","params":{"target":"JS","args":[],"extra":true}}"#;

        serde_json::from_str::<RequestEnvelope<CompileParams>>(line)
            .expect_err("unknown params field must fail");
    }

    #[test]
    fn diagnostic_rejects_unknown_field() {
        let line = r#"{"id":1,"result":{"exitCode":0,"diagnostics":[{"severity":"INFO","message":"m","extra":true}],"stdout":"","timeMs":0}}"#;

        serde_json::from_str::<CompileReply>(line).expect_err("unknown diagnostic field must fail");
    }

    #[test]
    fn unknown_method_is_rejected() {
        let line = r#"{"id":1,"method":"dump","params":{"target":"JS","args":[]}}"#;

        serde_json::from_str::<RequestEnvelope<CompileParams>>(line)
            .expect_err("unknown method must fail");
    }

    #[test]
    fn compile_request_maps_into_params() {
        let request = CompileRequest {
            compiler_target: CompilerTarget::Js,
            args: vec!["a.kt".to_string(), "-nowarn".to_string()],
        };

        assert_eq!(
            CompileParams::from(&request),
            CompileParams {
                target: WireTarget::Js,
                args: vec!["a.kt".to_string(), "-nowarn".to_string()],
            }
        );
    }

    #[test]
    fn compiler_targets_map_into_wire_targets() {
        let pairs = [
            (CompilerTarget::Js, WireTarget::Js),
            (CompilerTarget::WasmJs, WireTarget::Wasm),
            (CompilerTarget::WasmWasi, WireTarget::Wasm),
            (CompilerTarget::Jvm, WireTarget::Jvm),
        ];
        for (compiler_target, wire) in pairs {
            let request = CompileRequest {
                compiler_target,
                args: vec![],
            };
            assert_eq!(CompileParams::from(&request).target, wire);
        }
    }

    #[test]
    fn severities_map_one_to_one() {
        let pairs = [
            (WireSeverity::Info, DiagnosticSeverity::Info),
            (WireSeverity::Warning, DiagnosticSeverity::Warning),
            (
                WireSeverity::StrongWarning,
                DiagnosticSeverity::StrongWarning,
            ),
            (WireSeverity::Error, DiagnosticSeverity::Error),
            (WireSeverity::Exception, DiagnosticSeverity::Exception),
            (WireSeverity::Logging, DiagnosticSeverity::Logging),
            (WireSeverity::Output, DiagnosticSeverity::Output),
            (WireSeverity::Other, DiagnosticSeverity::Other),
        ];
        for (wire, core) in pairs {
            assert_eq!(DiagnosticSeverity::from(wire), core);
        }
    }

    #[test]
    fn location_saturates_large_positions() {
        let location = DiagnosticLocation::from(WireLocation {
            path: "main.kt".to_string(),
            line: u32::MAX,
            column: i32::MAX as u32 + 1,
            line_end: 7,
            column_end: 0,
            line_content: Some("x".to_string()),
        });

        assert_eq!(location.path, PathBuf::from("main.kt"));
        assert_eq!(location.line, i32::MAX);
        assert_eq!(location.column, i32::MAX);
        assert_eq!(location.line_end, 7);
        assert_eq!(location.column_end, 0);
        assert_eq!(location.line_content.as_deref(), Some("x"));
    }

    #[test]
    fn golden_result_maps_into_response() {
        let reply: CompileReply = serde_json::from_str(RESULT.trim_end()).expect("decode reply");
        let wire = reply.result.expect("result");
        let wire_diagnostics = wire.diagnostics.clone();

        let response = CompilerExecutionResponse::from(wire);

        assert_eq!(response.exit_code, 1);
        assert_eq!(response.time_ms, 120_i64);
        assert_eq!(response.stdout, "héllo ✓\n");
        assert_eq!(response.diagnostics.len(), 3);
        let severities: Vec<DiagnosticSeverity> =
            response.diagnostics.iter().map(|d| d.severity).collect();
        assert_eq!(
            severities,
            [
                DiagnosticSeverity::Error,
                DiagnosticSeverity::Warning,
                DiagnosticSeverity::Logging
            ]
        );
        for (core, wire) in response.diagnostics.iter().zip(&wire_diagnostics) {
            assert_eq!(core.message, wire.message);
            assert_eq!(core.location.is_some(), wire.location.is_some());
        }
        let first = response.diagnostics[0].location.as_ref().expect("location");
        let wire_first = wire_diagnostics[0].location.as_ref().expect("location");
        assert_eq!(first.path, PathBuf::from(&wire_first.path));
        assert_eq!(first.line as u32, wire_first.line);
        assert_eq!(first.column as u32, wire_first.column);
        assert_eq!(first.line_end as u32, wire_first.line_end);
        assert_eq!(first.column_end as u32, wire_first.column_end);
        assert_eq!(first.line_content, wire_first.line_content);
        assert!(response.diagnostics[2].location.is_none());
    }

    #[test]
    fn compile_method_serializes_as_compile() {
        assert_eq!(
            serde_json::to_string(&<Compile as RunnerMethod>::METHOD).expect("encode method"),
            "\"compile\""
        );
    }
}
