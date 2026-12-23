//! The results of `compile` and `run`, as agents read them.

use std::fs;
use std::path::{Path, PathBuf};

use kbox_compilers::{DownloadProgress, RemoteRelease};
use kbox_core::{CompilerDiagnostic, CompilerTarget, DiagnosticSeverity};
use schemars::{JsonSchema, Schema};
use serde::Serialize;

use crate::compile::Compiled;
use crate::run::ProgramReport;

/// How many diagnostics or artifacts a result lists, to keep it readable for an agent.
const MAX_LISTED: usize = 200;

/// Drops the `uint64` format from an integer's schema.
///
/// JSON Schema doesn't define it, and MCP clients print a warning for each unknown format.
pub(crate) fn plain_integer(schema: &mut Schema) {
    schema.remove("format");
}

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    /// The snippet compiled. For `run`, the program also started: `program` says how it ended.
    Success,
    /// The compiler rejected the snippet, or crashed on it: see `diagnostics`.
    CompileError,
    /// The snippet compiled, but its program could not be started: see `message`.
    RunFailedToStart,
    /// Nothing happened. Ask the user before repeating the call with `install_missing: true`.
    CompilerNotInstalled,
    /// The compiler is still downloading. Repeat the same call to go on waiting.
    Installing,
}

/// One message of the compiler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Diagnostic {
    pub(crate) severity: String,
    pub(crate) message: String,
    /// The module being compiled.
    pub(crate) module: String,
    /// The pipeline phase that reported it, e.g. `klib`.
    pub(crate) phase: String,
    /// Source file, relative to `output_dir`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) file: Option<String>,
    /// Line in `file`, from 1. It differs from the snippet's line after a `// FILE:` directive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) line: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) column: Option<i32>,
}

/// A compiler release that the call needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct ReleaseReport {
    pub(crate) version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(transform = plain_integer)]
    pub(crate) download_bytes: Option<u64>,
    /// How much of a running download has arrived.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(transform = plain_integer)]
    pub(crate) downloaded_bytes: Option<u64>,
}

/// The result of `compile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct CompileReport {
    pub(crate) status: Status,
    /// What to know or do next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) message: Option<String>,
    pub(crate) target: String,
    /// The compiler that was used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) compiler: Option<String>,
    /// The compiler release that isn't installed yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) release: Option<ReleaseReport>,
    /// Directory with the snippet's `sources/` and the compiler's `build/`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) output_dir: Option<PathBuf>,
    /// Files the compiler wrote, relative to `output_dir`. Read them for the generated code.
    pub(crate) artifacts: Vec<String>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    /// File with what the compiler itself printed, relative to `output_dir`. Debug output added
    /// to a local compiler build ends up there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) compiler_stdout_file: Option<String>,
    /// `artifacts` or `diagnostics` was too long: only the most important ones are listed.
    pub(crate) truncated: bool,
}

/// The result of `run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct RunReport {
    #[serde(flatten)]
    pub(crate) compile: CompileReport,
    /// How the program ran. Absent when it didn't start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) program: Option<ProgramReport>,
}

impl From<CompileReport> for RunReport {
    fn from(compile: CompileReport) -> Self {
        Self {
            compile,
            program: None,
        }
    }
}

impl CompileReport {
    fn empty(status: Status, target: CompilerTarget) -> Self {
        Self {
            status,
            message: None,
            target: target.to_string(),
            compiler: None,
            release: None,
            output_dir: None,
            artifacts: Vec::new(),
            diagnostics: Vec::new(),
            compiler_stdout_file: None,
            truncated: false,
        }
    }

    /// `release` isn't installed, and the call didn't allow installing it.
    pub(crate) fn not_installed(target: CompilerTarget, release: &RemoteRelease) -> Self {
        let version = release.version.to_string();
        Self {
            message: Some(format!(
                "Kotlin {version} is not installed. Ask the user whether to download it, then repeat the call with `compiler: \"{version}\"` and `install_missing: true`."
            )),
            release: Some(ReleaseReport {
                version,
                download_bytes: release.size,
                downloaded_bytes: None,
            }),
            ..Self::empty(Status::CompilerNotInstalled, target)
        }
    }

    /// `release` is still downloading.
    pub(crate) fn installing(
        target: CompilerTarget,
        release: &RemoteRelease,
        progress: DownloadProgress,
    ) -> Self {
        let version = release.version.to_string();
        Self {
            message: Some(format!(
                "Kotlin {version} is still installing. Repeat the call with `compiler: \"{version}\"` to go on."
            )),
            release: Some(ReleaseReport {
                version,
                download_bytes: progress.total.or(release.size),
                downloaded_bytes: Some(progress.downloaded),
            }),
            ..Self::empty(Status::Installing, target)
        }
    }

    /// `compiled`, built for `target` by the compiler called `compiler`.
    pub(crate) fn compiled(target: CompilerTarget, compiler: String, compiled: &Compiled) -> Self {
        let Compiled {
            result,
            output_dir,
            stdout_file,
            verbose,
        } = compiled;
        // The compiler logs several internal messages on every compile.
        let is_wanted = |diagnostic: &&CompilerDiagnostic| {
            *verbose || diagnostic.severity != DiagnosticSeverity::Logging
        };
        let mut diagnostics = Vec::new();
        for report in &result.reports {
            for (module, response) in &report.modules {
                diagnostics.extend(response.diagnostics.iter().filter(is_wanted).map(
                    |diagnostic| {
                        let phase = report.phase.to_string();
                        (
                            diagnostic.severity,
                            Diagnostic::new(diagnostic, module, phase, output_dir),
                        )
                    },
                ));
            }
        }
        let (diagnostics, diagnostics_truncated) = most_severe(diagnostics);
        let mut artifacts = Vec::new();
        collect_files(&output_dir.join("build"), output_dir, &mut artifacts);
        let artifacts_truncated = artifacts.len() > MAX_LISTED;
        artifacts.truncate(MAX_LISTED);

        let status = match result.output {
            Some(_) => Status::Success,
            None => Status::CompileError,
        };
        Self {
            compiler: Some(compiler),
            output_dir: Some(output_dir.clone()),
            artifacts,
            diagnostics,
            compiler_stdout_file: stdout_file
                .as_deref()
                .map(|path| relative(path, output_dir)),
            truncated: diagnostics_truncated || artifacts_truncated,
            ..Self::empty(status, target)
        }
    }
}

impl Diagnostic {
    fn new(
        diagnostic: &CompilerDiagnostic,
        module: &str,
        phase: String,
        output_dir: &Path,
    ) -> Self {
        let location = diagnostic.location.as_ref();
        Self {
            severity: diagnostic.severity.to_string(),
            message: diagnostic.message.clone(),
            module: module.to_owned(),
            phase,
            file: location.map(|location| relative(&location.path, output_dir)),
            line: location.map(|location| location.line),
            column: location.map(|location| location.column),
        }
    }
}

/// Keeps [`MAX_LISTED`] diagnostics in their order, dropping the least severe first.
fn most_severe(diagnostics: Vec<(DiagnosticSeverity, Diagnostic)>) -> (Vec<Diagnostic>, bool) {
    let truncated = diagnostics.len() > MAX_LISTED;
    let (errors, others): (Vec<_>, Vec<_>) = if truncated {
        diagnostics
            .into_iter()
            .partition(|(severity, _)| is_failure(*severity))
    } else {
        (diagnostics, Vec::new())
    };
    let kept = errors
        .into_iter()
        .chain(others)
        .take(MAX_LISTED)
        .map(|(_, diagnostic)| diagnostic)
        .collect();
    (kept, truncated)
}

fn is_failure(severity: DiagnosticSeverity) -> bool {
    matches!(
        severity,
        DiagnosticSeverity::Error | DiagnosticSeverity::Exception
    )
}

/// Adds every file under `dir` to `files`, sorted, stopping soon after [`MAX_LISTED`].
fn collect_files(dir: &Path, root: &Path, files: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if files.len() > MAX_LISTED {
            return;
        }
        if path.is_dir() {
            collect_files(&path, root, files);
        } else {
            files.push(relative(&path, root));
        }
    }
}

/// `path` relative to `root`, or unchanged when it lies elsewhere.
fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use kbox_core::{
        CompilationResult, CompilerExecutionResponse, CompilerPhase, DiagnosticLocation,
        PhaseReport, SnippetMap,
    };

    use super::*;

    fn diagnostic(severity: DiagnosticSeverity, path: Option<PathBuf>) -> CompilerDiagnostic {
        CompilerDiagnostic {
            severity,
            message: "message".into(),
            location: path.map(|path| DiagnosticLocation {
                path,
                line: 2,
                column: 5,
                line_end: 2,
                column_end: 8,
                line_content: None,
            }),
        }
    }

    fn failed(output_dir: &Path, diagnostics: Vec<CompilerDiagnostic>) -> CompileReport {
        report(&failed_compile(output_dir, diagnostics))
    }

    fn report(compiled: &Compiled) -> CompileReport {
        CompileReport::compiled(CompilerTarget::Js, "Kotlin 2.2.0".into(), compiled)
    }

    fn failed_compile(output_dir: &Path, diagnostics: Vec<CompilerDiagnostic>) -> Compiled {
        Compiled {
            result: CompilationResult {
                reports: vec![PhaseReport {
                    phase: CompilerPhase::Klib,
                    modules: vec![(
                        "main".into(),
                        CompilerExecutionResponse {
                            exit_code: 1,
                            diagnostics,
                            stdout: String::new(),
                            time_ms: 0,
                        },
                    )],
                }],
                output: None,
                snippet_map: SnippetMap::default(),
            },
            output_dir: output_dir.to_path_buf(),
            stdout_file: None,
            verbose: false,
        }
    }

    #[test]
    fn paths_are_relative_to_the_output_directory() {
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path().join("build/js");
        fs::create_dir_all(&build).unwrap();
        fs::write(build.join("main.klib"), "").unwrap();
        let source = dir.path().join("sources").join("main").join("main.kt");

        let report = failed(
            dir.path(),
            vec![
                diagnostic(DiagnosticSeverity::Error, Some(source)),
                diagnostic(DiagnosticSeverity::Exception, None),
            ],
        );

        assert_eq!(report.status, Status::CompileError);
        let join = |parts: [&str; 3]| parts.iter().collect::<PathBuf>().display().to_string();
        assert_eq!(report.artifacts, [join(["build", "js", "main.klib"])]);
        let located = &report.diagnostics[0];
        assert_eq!(located.file, Some(join(["sources", "main", "main.kt"])));
        assert_eq!((located.line, located.column), (Some(2), Some(5)));
        assert_eq!(report.diagnostics[1].file, None);
    }

    #[test]
    fn compiler_log_messages_need_verbose() {
        let logging = vec![diagnostic(DiagnosticSeverity::Logging, None)];
        let mut compiled = failed_compile(Path::new("/missing"), logging);
        assert!(report(&compiled).diagnostics.is_empty());

        compiled.verbose = true;

        assert_eq!(report(&compiled).diagnostics.len(), 1);
    }

    #[test]
    fn a_flood_of_warnings_does_not_hide_the_error() {
        let mut diagnostics = vec![diagnostic(DiagnosticSeverity::Warning, None); MAX_LISTED + 10];
        diagnostics.push(diagnostic(DiagnosticSeverity::Error, None));

        let report = failed(Path::new("/missing"), diagnostics);

        assert!(report.truncated);
        assert_eq!(report.diagnostics.len(), MAX_LISTED);
        assert_eq!(report.diagnostics[0].severity, "error");
    }
}
