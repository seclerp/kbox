use super::diagnostics::CompilerDiagnostic;
use super::env::CompilerEnvironment;
use super::js::{JsOutput, compile_js};
use super::jvm::{JvmOutput, compile_jvm};
use super::target::CompilerTarget;
use super::wasm::{WasmTarget, compile_wasm};
use crate::program::{SavedProgram, topo_sort_program};
use crate::snippet_map::SnippetMap;
use anyhow::Error;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};

/// A pipeline phase, named after what it produces.
///
/// The name keys the per-stage custom args in the UI and names the phase in a
/// [`PhaseReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum CompilerPhase {
    /// Every module to a `.klib` — the first phase of the JS and Wasm pipelines.
    Klib,
    /// `.klib` to JavaScript — the last phase of the Kotlin/JS pipeline.
    Js,
    /// `.klib` to Wasm for the JS host.
    WasmJs,
    /// `.klib` to Wasm for WASI.
    WasmWasi,
    /// Sources to JVM jars — the single phase of the Kotlin/JVM pipeline.
    Jvm,
}

impl fmt::Display for CompilerPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CompilerPhase::Klib => "klib",
            CompilerPhase::Js => "js",
            CompilerPhase::WasmJs => "wasm-js",
            CompilerPhase::WasmWasi => "wasm-wasi",
            CompilerPhase::Jvm => "jvm",
        })
    }
}

pub trait CompilerExecutor {
    fn compile(&mut self, request: CompileRequest) -> Result<CompilerExecutionResponse, Error>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileRequest {
    pub compiler_target: CompilerTarget,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerExecutionResponse {
    pub exit_code: i32,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub stdout: String,
    pub time_ms: i64,
}

/// What compilation hands to the run side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputProgram {
    Js(JsOutput),
    Jvm(JvmOutput),
}

/// What the compiler said about each module in one phase, in compile order.
///
/// Only the log reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseReport {
    pub phase: CompilerPhase,
    pub modules: Vec<(String, CompilerExecutionResponse)>,
}

impl PhaseReport {
    /// Whether a module failed to compile.
    pub fn failed(&self) -> bool {
        self.modules
            .iter()
            .any(|(_, response)| response.exit_code != 0)
    }
}

/// The outcome of compiling a snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilationResult {
    /// One report per phase that ran, in order.
    pub reports: Vec<PhaseReport>,
    /// What to run; `None` when a phase failed.
    pub output: Option<OutputProgram>,
    /// Finds the snippet position behind a diagnostic's location.
    pub snippet_map: SnippetMap,
}

/// Compiles `snippet` for `target` into `out_dir`.
///
/// # Errors
///
/// Returns an error when the compiler can't build `target`, the snippet doesn't parse, a file
/// can't be written, the compiler executor fails, or a step reports success without writing
/// its output.
pub fn compile(
    target: CompilerTarget,
    executor: &mut impl CompilerExecutor,
    env: &CompilerEnvironment,
    snippet: &str,
    out_dir: &Path,
    custom_args: &BTreeMap<CompilerPhase, Vec<String>>,
) -> Result<CompilationResult, Error> {
    match target {
        CompilerTarget::Js => compile_js(executor, env, snippet, out_dir, custom_args),
        CompilerTarget::WasmJs => compile_wasm(
            executor,
            env,
            WasmTarget::WasmJs,
            snippet,
            out_dir,
            custom_args,
        ),
        CompilerTarget::WasmWasi => compile_wasm(
            executor,
            env,
            WasmTarget::WasmWasi,
            snippet,
            out_dir,
            custom_args,
        ),
        CompilerTarget::Jvm => compile_jvm(executor, env, snippet, out_dir, custom_args),
    }
}

/// Compiles each module after the modules it depends on, stopping after the first failure.
///
/// `compile_module` gets a module's name, its deps and its sources. The deps are
/// `global_deps` (files every module compiles against: the stdlib for JS and Wasm, none for
/// the JVM, which adds its stdlib itself), then the `outputs` of the modules it depends on.
///
/// Returns the responses in compile order.
///
/// # Errors
///
/// Returns an error when the module graph has a cycle or the compiler executor fails.
pub fn compile_modules<E: CompilerExecutor>(
    executor: &mut E,
    saved: &SavedProgram,
    global_deps: &[PathBuf],
    outputs: &HashMap<String, PathBuf>,
    mut compile_module: impl FnMut(
        &mut E,
        &str,
        Vec<PathBuf>,
        &[PathBuf],
    ) -> Result<CompilerExecutionResponse, Error>,
) -> Result<Vec<(String, CompilerExecutionResponse)>, Error> {
    let program = saved.program();
    let mut responses = Vec::new();
    for id in topo_sort_program(program)? {
        let module = program
            .get_module(id)
            .expect("topo_sort_program returns the program's own module ids");
        let deps = global_deps
            .iter()
            .cloned()
            .chain(
                program
                    .dependencies_of(id)
                    .map(|dep| outputs[&dep.name].clone()),
            )
            .collect();
        let response =
            compile_module(executor, &module.name, deps, saved.sources_of(&module.name))?;
        let failed = response.exit_code != 0;
        responses.push((module.name.clone(), response));
        if failed {
            break;
        }
    }
    Ok(responses)
}

/// The user's args for `stage`, or none when the map has no entry.
pub fn custom_stage_args_for<'a>(
    custom_args: &'a BTreeMap<CompilerPhase, Vec<String>>,
    stage: &CompilerPhase,
) -> &'a [String] {
    custom_args.get(stage).map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{parse_program, save_program};
    use std::cell::RefCell;
    use tempfile::tempdir;

    /// Records each compile and answers with scripted exit codes.
    struct FakeExecutor {
        exit_codes: Vec<i32>,
        calls: usize,
    }

    impl CompilerExecutor for FakeExecutor {
        fn compile(&mut self, _: CompileRequest) -> Result<CompilerExecutionResponse, Error> {
            let exit_code = self.exit_codes.get(self.calls).copied().unwrap_or(0);
            self.calls += 1;
            Ok(CompilerExecutionResponse {
                exit_code,
                diagnostics: vec![],
                stdout: String::new(),
                time_ms: 0,
            })
        }
    }

    /// utils ← math ← main, plus a standalone `extra` module main also depends on.
    const CHAIN: &str = "\
// MODULE: utils
// FILE: a.kt
val answer = 42
// MODULE: math(utils)
// FILE: m.kt
fun square(x: Int) = x * x
// MODULE: extra
// FILE: e.kt
val extra = 1
// MODULE: main(math, extra)
// FILE: main.kt
fun main() { println(square(answer) + extra) }
";

    /// One recorded `compile_module` call: module name, deps, sources.
    type Call = (String, Vec<PathBuf>, Vec<PathBuf>);

    fn run(exit_codes: &[i32]) -> (Vec<Call>, Vec<(String, CompilerExecutionResponse)>, PathBuf) {
        let dir = tempdir().expect("tempdir");
        let saved = save_program(parse_program(CHAIN).unwrap(), dir.path()).expect("saves");
        let outputs = saved.output_files(Path::new("/out"), "klib");
        let mut executor = FakeExecutor {
            exit_codes: exit_codes.to_vec(),
            calls: 0,
        };
        let calls = RefCell::new(Vec::new());

        let responses = compile_modules(
            &mut executor,
            &saved,
            &[PathBuf::from("/stdlib.klib")],
            &outputs,
            |executor, name, deps, sources| {
                calls
                    .borrow_mut()
                    .push((name.to_string(), deps, sources.to_vec()));
                executor.compile(CompileRequest {
                    compiler_target: CompilerTarget::Js,
                    args: vec![],
                })
            },
        )
        .expect("modules compile");

        let sources_root = canonicalize_dir(dir.path()).join("sources");
        (calls.into_inner(), responses, sources_root)
    }

    fn canonicalize_dir(path: &Path) -> PathBuf {
        crate::fs::canonicalize(path).expect("canonical dir")
    }

    fn names<T>(items: &[(String, T)]) -> Vec<&str> {
        items.iter().map(|(name, _)| name.as_str()).collect()
    }

    #[test]
    fn compiles_dependencies_before_their_dependents() {
        let (calls, responses, _) = run(&[]);

        let order: Vec<&str> = calls.iter().map(|(name, ..)| name.as_str()).collect();
        let position = |name: &str| order.iter().position(|n| *n == name).unwrap();
        assert_eq!(order.len(), 4);
        assert!(position("utils") < position("math"));
        assert!(position("math") < position("main"));
        assert!(position("extra") < position("main"));
        assert_eq!(names(&responses), order);
    }

    #[test]
    fn passes_global_deps_then_dependency_outputs() {
        let (calls, _, sources_root) = run(&[]);

        let call = |name: &str| calls.iter().find(|(n, ..)| n == name).unwrap();
        assert_eq!(call("utils").1, [PathBuf::from("/stdlib.klib")]);
        assert_eq!(
            call("main").1,
            [
                PathBuf::from("/stdlib.klib"),
                PathBuf::from("/out/math.klib"),
                PathBuf::from("/out/extra.klib"),
            ]
        );
        assert_eq!(call("math").2, [sources_root.join("math/m.kt")]);
    }

    #[test]
    fn stops_after_the_first_failed_module() {
        let (calls, responses, _) = run(&[0, 1]);

        assert_eq!(calls.len(), 2);
        assert_eq!(responses.len(), 2);
        assert_eq!(responses[1].1.exit_code, 1);
    }

    #[test]
    fn phase_report_fails_when_any_module_failed() {
        let response = |exit_code| CompilerExecutionResponse {
            exit_code,
            diagnostics: vec![],
            stdout: String::new(),
            time_ms: 0,
        };
        let report = |codes: &[i32]| PhaseReport {
            phase: CompilerPhase::Klib,
            modules: codes
                .iter()
                .map(|code| ("m".to_string(), response(*code)))
                .collect(),
        };

        assert!(!report(&[0, 0]).failed());
        assert!(report(&[0, 1]).failed());
    }
}
