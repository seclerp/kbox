use crate::compiler_env::CompilerEnvironment;
use crate::program::{KotlinProgram, parse_program};
use anyhow::{Error, anyhow};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum Compiler {
    JsPhase1,
    JsPhase2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum CompilerTarget {
    Js,
}

/// Stages of the Kotlin/JS pipeline, in execution order.
///
/// The single source of truth for the args editors the UI renders — one per
/// stage — and for tests. New targets add new pipeline functions; callers
/// never hardcode the stage list.
pub fn js_pipeline() -> &'static [Compiler] {
    &[Compiler::JsPhase1, Compiler::JsPhase2]
}

pub trait CompilerExecutor {
    fn compile(
        &self,
        request: CompileRequest,
    ) -> impl Future<Output = Result<CompileResponse, Error>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineResponse {
    pub klib: CompileResponse,
    pub js: Option<CompileResponse>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileRequest {
    pub compiler_target: CompilerTarget,
    pub compiler_jar_files: Vec<String>,
    pub args: Vec<String>,
    pub cwd: String,
    pub output_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileResponse {
    pub exit_code: i32,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub stdout: String,
    pub time_ms: i64,
}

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

fn build_request(
    compiler_target: CompilerTarget,
    compiler_jar_files: &[PathBuf],
    output_dir: &Path,
    args: Vec<String>,
) -> CompileRequest {
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| ".".to_string());

    let compiler_jar_files = compiler_jar_files
        .iter()
        .map(|p| p.to_string_lossy())
        .map(String::from)
        .collect();

    CompileRequest {
        compiler_target,
        compiler_jar_files,
        args,
        cwd,
        output_dir: output_dir.to_string_lossy().to_string(),
    }
}

pub async fn compile_js(
    compiler_executor: &impl CompilerExecutor,
    compiler_env: &CompilerEnvironment,
    input_code: String,
    output_folder: &Path,
    custom_args: &BTreeMap<Compiler, Vec<String>>,
) -> Result<PipelineResponse, Error> {
    let sources_dir = &output_folder.join("sources");
    let klib_dir = &output_folder.join("build/klib");
    let js_dir = &output_folder.join("build/js");

    prepare_dirs(&[output_folder, sources_dir, klib_dir, js_dir])?;

    let program = parse_program(&mut input_code.as_bytes())?;
    let input_files = save_program_files(sources_dir, &program)?;

    let klib_response = compile_js_phase1(
        compiler_executor,
        compiler_env,
        input_files.as_slice(),
        klib_dir,
        custom_stage_args_for(custom_args, &Compiler::JsPhase1),
    )
    .await?;

    let js_response = if klib_response.exit_code == 0 {
        Some(
            compile_js_phase2(
                compiler_executor,
                compiler_env,
                klib_dir,
                js_dir,
                custom_stage_args_for(custom_args, &Compiler::JsPhase2),
            )
            .await?,
        )
    } else {
        None
    };

    Ok(PipelineResponse {
        klib: klib_response,
        js: js_response,
    })
}

fn prepare_dirs(directories: &[&Path]) -> Result<(), Error> {
    for dir in directories {
        if dir.exists() {
            clean_directory(dir).map_err(|e| anyhow!("Can't clean output directory: {e}"))?;
        } else {
            create_directory(dir).map_err(|e| anyhow!("Can't create output directory: {e}"))?;
        }
    }

    Ok(())
}

fn path_to_str(path: &Path) -> Result<&str, Error> {
    path.to_str()
        .ok_or_else(|| anyhow!("Path is not valid UTF-8: {}", path.display()))
}

async fn compile_js_phase1(
    compiler_executor: &impl CompilerExecutor,
    compiler_environment: &CompilerEnvironment,
    sources: &[PathBuf],
    klib_out_dir: &Path,
    custom_args: &[String],
) -> Result<CompileResponse, Error> {
    let js_stdlib = path_to_str(compiler_environment.js_stdlib_file())?;
    let klib_out_dir_str = path_to_str(klib_out_dir)?;

    let mut args = Vec::with_capacity(sources.len() + 7 + custom_args.len());
    for source in sources {
        args.push(path_to_str(source)?.to_string());
    }
    args.extend(
        [
            "-Xir-produce-klib-dir",
            "-libraries",
            js_stdlib,
            "-ir-output-dir",
            klib_out_dir_str,
            "-ir-output-name",
            "main",
        ]
        .map(String::from),
    );
    args.extend(custom_args.iter().cloned());

    let request = build_request(
        CompilerTarget::Js,
        compiler_environment.jar_files(),
        klib_out_dir,
        args,
    );

    compiler_executor.compile(request).await
}

async fn compile_js_phase2(
    compiler_executor: &impl CompilerExecutor,
    compiler_environment: &CompilerEnvironment,
    klib_dir: &Path,
    js_out_dir: &Path,
    custom_args: &[String],
) -> Result<CompileResponse, Error> {
    let js_stdlib = compiler_environment.js_stdlib_file();
    let klib_str = path_to_str(klib_dir)?;
    let js_out_dir_str = path_to_str(js_out_dir)?;
    let libraries = std::env::join_paths([js_stdlib.as_path(), klib_dir])
        .map_err(|e| anyhow!("Failed to join -libraries paths: {e}"))?
        .into_string()
        .map_err(|_| anyhow!("Joined -libraries path is not valid UTF-8"))?;

    let mut args = vec![
        "-Xir-produce-js".to_string(),
        format!("-Xinclude={klib_str}"),
        "-libraries".to_string(),
        libraries,
        "-ir-output-dir".to_string(),
        js_out_dir_str.to_string(),
        "-ir-output-name".to_string(),
        "main".to_string(),
    ];
    args.extend(custom_args.iter().cloned());

    let request = build_request(
        CompilerTarget::Js,
        compiler_environment.jar_files(),
        js_out_dir,
        args,
    );

    compiler_executor.compile(request).await
}

/// The user's args for `stage`, or none when the map has no entry.
fn custom_stage_args_for<'a>(
    custom_args: &'a BTreeMap<Compiler, Vec<String>>,
    stage: &Compiler,
) -> &'a [String] {
    custom_args.get(stage).map_or(&[], Vec::as_slice)
}

/// Saves the Kotlin program model into the corresponding files in the filesystem.
///
/// Returns a list of absolute paths.
fn save_program_files(sources_dir: &Path, program: &KotlinProgram) -> Result<Vec<PathBuf>, Error> {
    let mut kt_file_paths: Vec<PathBuf> = Vec::new();
    for module in program.modules() {
        let module_path = sources_dir.join(&module.name);
        fs::create_dir(&module_path)?;
        for file in module.files() {
            let file_path = module_path.join(&file.name);
            fs::write(&file_path, &file.contents)?;
            kt_file_paths.push(file_path);
        }
    }
    Ok(kt_file_paths)
}

fn clean_directory(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn create_directory(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::pin;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    /// Fake backend: records requests and answers with scripted exit codes, without a daemon.
    struct FakeExecutor {
        exit_codes: Vec<i32>,
        requests: Mutex<Vec<CompileRequest>>,
    }

    impl FakeExecutor {
        fn new(exit_codes: &[i32]) -> Self {
            Self {
                exit_codes: exit_codes.to_vec(),
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    impl CompilerExecutor for FakeExecutor {
        async fn compile(&self, request: CompileRequest) -> Result<CompileResponse, Error> {
            let mut requests = self.requests.lock().unwrap();
            let exit_code = self.exit_codes.get(requests.len()).copied().unwrap_or(0);
            requests.push(request);
            Ok(CompileResponse {
                exit_code,
                diagnostics: vec![],
                stdout: String::new(),
                time_ms: 0,
            })
        }
    }

    /// Minimal executor: the fake backend never suspends, so polling until ready is enough.
    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return output;
            }
        }
    }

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

    fn test_compiler_env() -> CompilerEnvironment {
        CompilerEnvironment::new(
            vec![
                PathBuf::from("/kotlinc/lib/kotlin-compiler.jar"),
                PathBuf::from("/kotlinc/lib/kotlin-stdlib.jar"),
            ],
            PathBuf::from("/kotlinc/lib/kotlin-stdlib.klib"),
        )
    }

    #[test]
    fn test_pipeline_runs_js_stage_after_successful_klib() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let executor = FakeExecutor::new(&[0, 0]);

        let response = block_on(compile_js(
            &executor,
            &env,
            "fun main() {}".to_string(),
            out,
            &BTreeMap::new(),
        ))
        .expect("pipeline should succeed");

        assert_eq!(response.klib.exit_code, 0);
        assert!(response.js.is_some());

        let main_kt = out.join("sources/program/main.kt");
        let klib_dir = out.join("build/klib");
        let js_dir = out.join("build/js");
        let expected_jars = vec![
            "/kotlinc/lib/kotlin-compiler.jar".to_string(),
            "/kotlinc/lib/kotlin-stdlib.jar".to_string(),
        ];
        let expected_phase2_libraries =
            std::env::join_paths([env.js_stdlib_file().as_path(), klib_dir.as_path()])
                .expect("join_paths")
                .into_string()
                .expect("utf8");

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);

        assert_eq!(requests[0].compiler_target, CompilerTarget::Js);
        assert_eq!(requests[0].compiler_jar_files, expected_jars);
        assert_eq!(requests[0].output_dir, klib_dir.to_string_lossy());
        assert_eq!(
            requests[0].args,
            vec![
                main_kt.to_string_lossy().to_string(),
                "-Xir-produce-klib-dir".to_string(),
                "-libraries".to_string(),
                "/kotlinc/lib/kotlin-stdlib.klib".to_string(),
                "-ir-output-dir".to_string(),
                klib_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
            ]
        );

        assert_eq!(requests[1].compiler_target, CompilerTarget::Js);
        assert_eq!(requests[1].compiler_jar_files, expected_jars);
        assert_eq!(requests[1].output_dir, js_dir.to_string_lossy());
        assert_eq!(
            requests[1].args,
            vec![
                "-Xir-produce-js".to_string(),
                format!("-Xinclude={}", klib_dir.to_string_lossy()),
                "-libraries".to_string(),
                expected_phase2_libraries,
                "-ir-output-dir".to_string(),
                js_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
            ]
        );

        assert_eq!(fs::read_to_string(&main_kt).unwrap(), "fun main() {}");
    }

    #[test]
    fn test_pipeline_passes_per_stage_custom_args() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let executor = FakeExecutor::new(&[0, 0]);
        let mut custom_args = BTreeMap::new();
        custom_args.insert(Compiler::JsPhase1, vec!["-nowarn".to_string()]);
        custom_args.insert(Compiler::JsPhase2, vec!["-Xjs-strict".to_string()]);

        let response = block_on(compile_js(
            &executor,
            &env,
            "fun main() {}".to_string(),
            out,
            &custom_args,
        ))
        .expect("pipeline should succeed");

        assert_eq!(response.klib.exit_code, 0);

        let main_kt = out.join("sources/program/main.kt");
        let klib_dir = out.join("build/klib");
        let js_dir = out.join("build/js");
        let expected_phase2_libraries =
            std::env::join_paths([env.js_stdlib_file().as_path(), klib_dir.as_path()])
                .expect("join_paths")
                .into_string()
                .expect("utf8");

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].args,
            vec![
                main_kt.to_string_lossy().to_string(),
                "-Xir-produce-klib-dir".to_string(),
                "-libraries".to_string(),
                "/kotlinc/lib/kotlin-stdlib.klib".to_string(),
                "-ir-output-dir".to_string(),
                klib_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
                "-nowarn".to_string(),
            ]
        );
        assert_eq!(
            requests[1].args,
            vec![
                "-Xir-produce-js".to_string(),
                format!("-Xinclude={}", klib_dir.to_string_lossy()),
                "-libraries".to_string(),
                expected_phase2_libraries,
                "-ir-output-dir".to_string(),
                js_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
                "-Xjs-strict".to_string(),
            ]
        );
    }

    #[test]
    fn test_pipeline_phase1_includes_all_multifile_source_paths_in_args() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let executor = FakeExecutor::new(&[0, 0]);
        let code =
            "// FILE: a.kt\nval answer = 42\n// FILE: b.kt\nfun main() { println(answer) }\n";

        block_on(compile_js(
            &executor,
            &env,
            code.to_string(),
            out,
            &BTreeMap::new(),
        ))
        .expect("pipeline should succeed");

        let a_kt = out.join("sources/program/a.kt");
        let b_kt = out.join("sources/program/b.kt");
        let klib_dir = out.join("build/klib");

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].args,
            vec![
                a_kt.to_string_lossy().to_string(),
                b_kt.to_string_lossy().to_string(),
                "-Xir-produce-klib-dir".to_string(),
                "-libraries".to_string(),
                "/kotlinc/lib/kotlin-stdlib.klib".to_string(),
                "-ir-output-dir".to_string(),
                klib_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
            ]
        );
    }

    #[test]
    fn test_pipeline_phase2_joins_libraries_with_os_path_separator() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let executor = FakeExecutor::new(&[0, 0]);

        block_on(compile_js(
            &executor,
            &env,
            "fun main() {}".to_string(),
            out,
            &BTreeMap::new(),
        ))
        .expect("pipeline should succeed");

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);

        let phase2_args = &requests[1].args;
        let libraries_idx = phase2_args
            .iter()
            .position(|arg| arg == "-libraries")
            .expect("-libraries flag should be present");
        let libraries_value = &phase2_args[libraries_idx + 1];

        let split: Vec<PathBuf> = std::env::split_paths(libraries_value).collect();
        assert_eq!(
            split,
            vec![env.js_stdlib_file().clone(), out.join("build/klib")]
        );
    }

    #[test]
    fn js_pipeline_lists_the_js_stages_in_execution_order() {
        assert_eq!(js_pipeline(), &[Compiler::JsPhase1, Compiler::JsPhase2]);
    }

    #[test]
    fn test_pipeline_skips_js_stage_after_failed_klib() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let executor = FakeExecutor::new(&[1]);

        let response = block_on(compile_js(
            &executor,
            &env,
            "fun main( {".to_string(),
            out,
            &BTreeMap::new(),
        ))
        .expect("pipeline itself should not fail");

        assert_eq!(response.klib.exit_code, 1);
        assert!(response.js.is_none());
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].compiler_target, CompilerTarget::Js);
    }

    #[test]
    fn test_build_request_kt_to_js_klib() {
        let env = test_compiler_env();
        let klib_dir = PathBuf::from("build/klib");
        let extra_args = vec![
            "sources/main.kt".to_string(),
            "-ir-output-name".to_string(),
            "main".to_string(),
        ];

        let req = build_request(
            CompilerTarget::Js,
            env.jar_files(),
            &klib_dir,
            extra_args.clone(),
        );

        assert_eq!(req.compiler_target, CompilerTarget::Js);
        assert_eq!(
            req.compiler_jar_files,
            vec![
                "/kotlinc/lib/kotlin-compiler.jar",
                "/kotlinc/lib/kotlin-stdlib.jar",
            ]
        );
        assert_eq!(req.output_dir, "build/klib");
        assert_eq!(req.args, extra_args);
        assert!(!req.cwd.is_empty());
    }

    #[test]
    fn test_build_request_klib_to_js() {
        let env = test_compiler_env();
        let js_dir = PathBuf::from("build/js");
        let extra_args = vec![
            "-Xir-produce-js".to_string(),
            "-ir-output-name".to_string(),
            "main".to_string(),
        ];

        let req = build_request(
            CompilerTarget::Js,
            env.jar_files(),
            &js_dir,
            extra_args.clone(),
        );

        assert_eq!(req.compiler_target, CompilerTarget::Js);
        assert_eq!(
            req.compiler_jar_files,
            vec![
                "/kotlinc/lib/kotlin-compiler.jar",
                "/kotlinc/lib/kotlin-stdlib.jar",
            ]
        );
        assert_eq!(req.output_dir, "build/js");
        assert_eq!(req.args, extra_args);
        assert!(!req.cwd.is_empty());
    }

    #[test]
    fn test_clean_and_create_directories() {
        let temp_dir = std::env::temp_dir().join("kbox_test_compiler_dirs");
        if temp_dir.exists() {
            fs::remove_dir_all(&temp_dir).unwrap();
        }

        create_directory(&temp_dir).unwrap();
        let sources_dir = temp_dir.join("sources");
        create_directory(&sources_dir).unwrap();
        let main_kt = sources_dir.join("main.kt");
        fs::write(&main_kt, "fun main() {}").unwrap();

        assert!(main_kt.exists());

        clean_directory(&temp_dir).unwrap();
        assert!(temp_dir.exists());
        assert!(!main_kt.exists());

        fs::remove_dir_all(&temp_dir).unwrap();
    }

    #[test]
    fn test_pipeline_layout_preparation() {
        let temp_dir = std::env::temp_dir().join("kbox_test_pipeline_layout");
        if temp_dir.exists() {
            fs::remove_dir_all(&temp_dir).unwrap();
        }

        let sources_dir = temp_dir.join("sources");
        let build_dir = temp_dir.join("build");
        let klib_dir = build_dir.join("klib");
        let js_dir = build_dir.join("js");

        create_directory(&sources_dir).unwrap();
        create_directory(&klib_dir).unwrap();
        create_directory(&js_dir).unwrap();

        let main_kt = sources_dir.join("main.kt");
        fs::write(&main_kt, "fun main() {}").unwrap();

        assert!(main_kt.exists());
        assert!(klib_dir.exists());
        assert!(js_dir.exists());

        fs::remove_dir_all(&temp_dir).unwrap();
    }
}
