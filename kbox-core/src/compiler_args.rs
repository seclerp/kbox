use crate::CompilerTarget;
use anyhow::Error;

pub trait CompilerArgsProvider {
    fn arguments(
        &self,
        request: CompilerArgsRequest,
    ) -> impl Future<Output = Result<CompilerArgsResponse, Error>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerArgsRequest {
    pub compiler_target: CompilerTarget,
    pub compiler_jar_files: Vec<String>,
    pub args: Vec<String>,
    pub cwd: String,
    pub output_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerArgsResponse {
    pub args: Vec<CompilerArg>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerArg {
    pub name: String,
    pub description: String,
    pub is_obsolete: bool,
}
