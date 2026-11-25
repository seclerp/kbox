use crate::program::{KotlinProgram, parse_program};
use anyhow::{Error, anyhow};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum Compiler {
    KtToJsKlib,
    KlibToJs,
}

/// Stages of the Kotlin/JS pipeline, in execution order.
///
/// The single source of truth for the args editors the UI renders — one per
/// stage — and for tests. New targets add new pipeline functions; callers
/// never hardcode the stage list.
pub fn js_pipeline() -> &'static [Compiler] {
    &[Compiler::KtToJsKlib, Compiler::KlibToJs]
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
    pub compiler: Compiler,
    pub compiler_version: Option<String>,
    pub args: Vec<String>,
    pub cwd: String,
    pub inputs: Vec<String>,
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
    stage: Compiler,
    compiler_version: Option<String>,
    inputs: &[PathBuf],
    output_dir: &Path,
    extra_args: Vec<String>,
) -> CompileRequest {
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| ".".to_string());

    CompileRequest {
        compiler: stage,
        compiler_version,
        args: extra_args,
        cwd,
        inputs: inputs
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
        output_dir: output_dir.to_string_lossy().to_string(),
    }
}

/// Required per-stage args, followed by the user's custom args.
fn stage_args(custom_args: &[String]) -> Vec<String> {
    let mut args = vec!["-ir-output-name".to_string(), "main".to_string()];
    args.extend(custom_args.iter().cloned());
    args
}

/// The user's args for `stage`, or none when the map has no entry.
fn stage_args_for<'a>(
    custom_args: &'a BTreeMap<Compiler, Vec<String>>,
    stage: &Compiler,
) -> &'a [String] {
    custom_args.get(stage).map_or(&[], Vec::as_slice)
}

async fn compile_kt_to_js_klib(
    compiler_executor: &impl CompilerExecutor,
    compiler_version: Option<String>,
    sources: &[PathBuf],
    klib_dir: &Path,
    custom_args: &[String],
) -> Result<CompileResponse, Error> {
    let request = build_request(
        Compiler::KtToJsKlib,
        compiler_version,
        sources,
        klib_dir,
        stage_args(custom_args),
    );

    compiler_executor.compile(request).await
}

async fn compile_klib_to_js(
    compiler_executor: &impl CompilerExecutor,
    compiler_version: Option<String>,
    klib_dir: &Path,
    js_dir: &Path,
    custom_args: &[String],
) -> Result<CompileResponse, Error> {
    let request = build_request(
        Compiler::KlibToJs,
        compiler_version,
        &[klib_dir.to_path_buf()],
        js_dir,
        stage_args(custom_args),
    );

    compiler_executor.compile(request).await
}

pub async fn compile_js(
    compiler_executor: &impl CompilerExecutor,
    compiler_version: Option<String>,
    input_code: String,
    output_folder: &Path,
    custom_args: &BTreeMap<Compiler, Vec<String>>,
) -> Result<PipelineResponse, Error> {
    let compiler_version =
        compiler_version.or_else(|| std::env::var(crate::env::KOTLINC_SOURCES).ok());

    if output_folder.exists() {
        clean_directory(output_folder).map_err(|e| anyhow!("Can't clean output directory: {e}"))?;
    } else {
        create_directory(output_folder)
            .map_err(|e| anyhow!("Can't create output directory: {e}"))?;
    }

    let sources_dir = output_folder.join("sources");
    create_directory(&sources_dir).map_err(|e| anyhow!("Can't create sources folder: {e}"))?;

    let program = parse_program(&mut input_code.as_bytes())?;
    let input_files = save_program_files(&sources_dir, &program)?;

    let build_dir = output_folder.join("build");
    let klib_dir = build_dir.join("klib");
    let js_dir = build_dir.join("js");
    create_directory(&klib_dir).map_err(|e| anyhow!("Can't create klib folder: {e}"))?;
    create_directory(&js_dir).map_err(|e| anyhow!("Can't create js folder: {e}"))?;

    let klib_response = compile_kt_to_js_klib(
        compiler_executor,
        compiler_version.clone(),
        input_files.as_slice(),
        &klib_dir,
        stage_args_for(custom_args, &Compiler::KtToJsKlib),
    )
    .await?;

    let js_response = if klib_response.exit_code == 0 {
        Some(
            compile_klib_to_js(
                compiler_executor,
                compiler_version,
                &klib_dir,
                &js_dir,
                stage_args_for(custom_args, &Compiler::KlibToJs),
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

    #[test]
    fn test_pipeline_runs_js_stage_after_successful_klib() {
        let out = std::env::temp_dir().join("kbox_test_pipeline_success");
        let executor = FakeExecutor::new(&[0, 0]);

        let response = block_on(compile_js(
            &executor,
            None,
            "fun main() {}".to_string(),
            &out,
            &BTreeMap::new(),
        ))
        .expect("pipeline should succeed");

        assert_eq!(response.klib.exit_code, 0);
        assert!(response.js.is_some());
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].compiler, Compiler::KtToJsKlib);
        assert_eq!(requests[1].compiler, Compiler::KlibToJs);
        assert_eq!(
            fs::read_to_string(out.join("sources/program/main.kt")).unwrap(),
            "fun main() {}"
        );

        fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    fn test_pipeline_passes_per_stage_custom_args() {
        let out = std::env::temp_dir().join("kbox_test_pipeline_custom_args");
        let executor = FakeExecutor::new(&[0, 0]);
        let mut custom_args = BTreeMap::new();
        custom_args.insert(Compiler::KtToJsKlib, vec!["-nowarn".to_string()]);
        custom_args.insert(Compiler::KlibToJs, vec!["-Xjs-strict".to_string()]);

        let response = block_on(compile_js(
            &executor,
            None,
            "fun main() {}".to_string(),
            &out,
            &custom_args,
        ))
        .expect("pipeline should succeed");

        assert_eq!(response.klib.exit_code, 0);
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].args,
            vec![
                "-ir-output-name".to_string(),
                "main".to_string(),
                "-nowarn".to_string()
            ]
        );
        assert_eq!(
            requests[1].args,
            vec![
                "-ir-output-name".to_string(),
                "main".to_string(),
                "-Xjs-strict".to_string()
            ]
        );

        fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    fn js_pipeline_lists_the_js_stages_in_execution_order() {
        assert_eq!(js_pipeline(), &[Compiler::KtToJsKlib, Compiler::KlibToJs]);
    }

    #[test]
    fn test_pipeline_skips_js_stage_after_failed_klib() {
        let out = std::env::temp_dir().join("kbox_test_pipeline_failure");
        let executor = FakeExecutor::new(&[1]);

        let response = block_on(compile_js(
            &executor,
            None,
            "fun main( {".to_string(),
            &out,
            &BTreeMap::new(),
        ))
        .expect("pipeline itself should not fail");

        assert_eq!(response.klib.exit_code, 1);
        assert!(response.js.is_none());
        assert_eq!(executor.requests.lock().unwrap().len(), 1);

        fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    fn test_build_request_kt_to_js_klib() {
        let sources = vec![PathBuf::from("sources/main.kt")];
        let klib_dir = PathBuf::from("build/klib");
        let extra_args = vec!["-ir-output-name".to_string(), "main".to_string()];

        let req = build_request(
            Compiler::KtToJsKlib,
            None,
            &sources,
            &klib_dir,
            extra_args.clone(),
        );

        assert_eq!(req.compiler, Compiler::KtToJsKlib);
        assert_eq!(req.compiler_version, None);
        assert_eq!(req.inputs, vec!["sources/main.kt"]);
        assert_eq!(req.output_dir, "build/klib");
        assert_eq!(req.args, extra_args);
        assert!(!req.cwd.is_empty());
    }

    #[test]
    fn test_build_request_klib_to_js() {
        let klib = vec![PathBuf::from("build/klib")];
        let js_dir = PathBuf::from("build/js");
        let extra_args = vec!["-ir-output-name".to_string(), "main".to_string()];

        let req = build_request(Compiler::KlibToJs, None, &klib, &js_dir, extra_args.clone());

        assert_eq!(req.compiler, Compiler::KlibToJs);
        assert_eq!(req.compiler_version, None);
        assert_eq!(req.inputs, vec!["build/klib"]);
        assert_eq!(req.output_dir, "build/js");
        assert_eq!(req.args, extra_args);
        assert!(!req.cwd.is_empty());
    }

    #[test]
    fn test_build_request_with_compiler_version() {
        let sources = vec![PathBuf::from("sources/main.kt")];
        let klib_dir = PathBuf::from("build/klib");
        let extra_args = vec!["-ir-output-name".to_string(), "main".to_string()];

        let req = build_request(
            Compiler::KtToJsKlib,
            Some("/path/to/sources".to_string()),
            &sources,
            &klib_dir,
            extra_args,
        );

        assert_eq!(req.compiler_version, Some("/path/to/sources".to_string()));
    }

    #[test]
    fn test_pipeline_passes_compiler_version_explicit() {
        let out = std::env::temp_dir().join("kbox_test_pipeline_explicit_version");
        let executor = FakeExecutor::new(&[0, 0]);

        let response = block_on(compile_js(
            &executor,
            Some("/custom/kotlinc/sources".to_string()),
            "fun main() {}".to_string(),
            &out,
            &BTreeMap::new(),
        ))
        .expect("pipeline should succeed");

        assert_eq!(response.klib.exit_code, 0);
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].compiler_version,
            Some("/custom/kotlinc/sources".to_string())
        );
        assert_eq!(
            requests[1].compiler_version,
            Some("/custom/kotlinc/sources".to_string())
        );

        fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    fn test_pipeline_passes_compiler_version_from_env() {
        let out = std::env::temp_dir().join("kbox_test_pipeline_env_version");
        let executor = FakeExecutor::new(&[0, 0]);

        unsafe {
            std::env::set_var(crate::env::KOTLINC_SOURCES, "/env/kotlinc/sources");
        }

        let response = block_on(compile_js(
            &executor,
            None,
            "fun main() {}".to_string(),
            &out,
            &BTreeMap::new(),
        ))
        .expect("pipeline should succeed");

        unsafe {
            std::env::remove_var(crate::env::KOTLINC_SOURCES);
        }

        assert_eq!(response.klib.exit_code, 0);
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].compiler_version,
            Some("/env/kotlinc/sources".to_string())
        );
        assert_eq!(
            requests[1].compiler_version,
            Some("/env/kotlinc/sources".to_string())
        );

        fs::remove_dir_all(&out).unwrap();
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
