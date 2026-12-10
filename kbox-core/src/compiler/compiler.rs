use anyhow::Error;

use super::diagnostics::CompilerDiagnostic;
use super::target::CompilerTarget;

pub trait CompilerExecutor {
    fn compile(&mut self, request: CompileRequest) -> Result<CompileResponse, Error>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineResponse {
    pub klib: Vec<(String, CompileResponse)>,
    pub js: Option<CompileResponse>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileRequest {
    pub compiler_target: CompilerTarget,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileResponse {
    pub exit_code: i32,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub stdout: String,
    pub time_ms: i64,
}
