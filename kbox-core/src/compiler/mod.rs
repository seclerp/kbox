// `compiler::compiler` repeats the parent name on purpose: it is the historical
// `compiler.rs` model (executor + request/response), nested after the rework.
pub mod args;
#[allow(clippy::module_inception)]
pub mod compiler;
pub mod diagnostics;
pub mod env;
pub mod js;
pub mod persistence;
pub mod target;
pub mod version;

pub use args::CompilerArg;
pub use compiler::{CompileRequest, CompileResponse, CompilerExecutor, PipelineResponse};
pub use diagnostics::{CompilerDiagnostic, DiagnosticLocation, DiagnosticSeverity};
pub use env::CompilerEnvironment;
pub use js::{JsCompiler, compile_js, js_entry_file, js_pipeline};
pub use persistence::{
    load_selected_compiler_target, load_selected_compiler_version, save_selected_compiler_target,
    save_selected_compiler_version,
};
pub use target::CompilerTarget;
pub use version::{CompilerId, KotlinVersion};
