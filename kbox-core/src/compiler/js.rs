use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Error, anyhow};

use super::compiler::{
    CompilationResult, CompileRequest, CompilerExecutor, CompilerPhase, OutputProgram, PhaseReport,
    compile_modules, custom_stage_args_for,
};
use super::env::CompilerEnvironment;
use super::target::CompilerTarget;
use crate::KotlinVersion;
use crate::fs::{join_path_list, path_args, path_to_str};
use crate::program::{SavedProgram, parse_program, save_program};

/// JS and Wasm phase 1: every module compiled to a klib.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KlibOutput {
    /// Each module's `.klib`.
    pub files: HashMap<String, PathBuf>,
}

/// JS and Wasm phase 2: the `.mjs`/`.js` entry file Node.js runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsOutput {
    pub entry: PathBuf,
}

/// Stages of the Kotlin/JS pipeline, in execution order.
///
pub fn js_pipeline() -> &'static [CompilerPhase] {
    &[CompilerPhase::Klib, CompilerPhase::Js]
}

/// Compiles the snippet to JavaScript: every module to a klib, then main's klib to JS.
///
/// # Errors
///
/// Returns an error when the compiler is older than the JS target's supported range, the
/// snippet doesn't parse, a file can't be written, the compiler executor fails, or the JS
/// step reports success without writing the entry file.
pub fn compile_js(
    executor: &mut impl CompilerExecutor,
    env: &CompilerEnvironment,
    snippet: &str,
    out_dir: &Path,
    custom_args: &BTreeMap<CompilerPhase, Vec<String>>,
) -> Result<CompilationResult, Error> {
    CompilerTarget::Js.ensure_supported(env)?;
    let saved = save_program(parse_program(snippet)?, out_dir)?;
    let deps = collect_js_deps(env);

    let version = env.version();
    let (klib_report, klibs) =
        compile_js_klibs(executor, &saved, &deps, version.as_ref(), custom_args)?;
    let Some(klibs) = klibs else {
        return Ok(CompilationResult {
            reports: vec![klib_report],
            output: None,
            snippet_map: saved.snippet_map(),
        });
    };
    let (js_report, js) = generate_js(executor, &saved, &klibs, &deps, custom_args)?;
    Ok(CompilationResult {
        reports: vec![klib_report, js_report],
        output: js.map(OutputProgram::Js),
        snippet_map: saved.snippet_map(),
    })
}

/// The klibs every JS module compiles and links against: the JS stdlib.
fn collect_js_deps(env: &CompilerEnvironment) -> Vec<PathBuf> {
    vec![env.js_stdlib_file().clone()]
}

/// Compiles every module to `build/klib/<module>.klib`, against `deps` and its dependencies'
/// klibs.
fn compile_js_klibs(
    executor: &mut impl CompilerExecutor,
    saved: &SavedProgram,
    deps: &[PathBuf],
    version: Option<&KotlinVersion>,
    custom_args: &BTreeMap<CompilerPhase, Vec<String>>,
) -> Result<(PhaseReport, Option<KlibOutput>), Error> {
    let klib_dir = saved.prepare_build_dir("klib")?;
    let klib_dir_arg = path_to_str(&klib_dir)?;
    let files = saved.output_files(&klib_dir, "klib");
    let custom = custom_stage_args_for(custom_args, &CompilerPhase::Klib);

    let modules = compile_modules(
        executor,
        saved,
        deps,
        &files,
        |executor, name, deps, sources| {
            let mut args = path_args(sources)?;
            // The packed klib is produced by default since 2.4.21 and the flag is deprecated, so pass
            // it only to older compilers; keep it for unknown versions, where dropping it could
            // break them.
            if version.is_none_or(|v| !v.is_at_least((2, 4, 21))) {
                args.push("-Xir-produce-klib-file".into());
            }
            args.extend([
                "-libraries".to_string(),
                join_path_list(&deps)?,
                "-ir-output-dir".to_string(),
                klib_dir_arg.to_string(),
                "-ir-output-name".to_string(),
                name.to_string(),
            ]);
            args.extend(custom.iter().cloned());
            executor.compile(CompileRequest {
                compiler_target: CompilerTarget::Js,
                args,
            })
        },
    )?;

    let report = PhaseReport {
        phase: CompilerPhase::Klib,
        modules,
    };
    let output = (!report.failed()).then_some(KlibOutput { files });
    Ok((report, output))
}

/// Generates JavaScript into `build/js` from main's klib, linked against `deps` and main's
/// dependency klibs.
///
/// # Errors
///
/// Returns an error when the compiler exits 0 but leaves no `main.mjs` or `main.js`.
fn generate_js(
    executor: &mut impl CompilerExecutor,
    saved: &SavedProgram,
    klibs: &KlibOutput,
    deps: &[PathBuf],
    custom_args: &BTreeMap<CompilerPhase, Vec<String>>,
) -> Result<(PhaseReport, Option<JsOutput>), Error> {
    let js_dir = saved.prepare_build_dir("js")?;
    let program = saved.program();
    let main = program
        .get_module_by_name("main")
        .expect("a parsed program always has a main module");
    let libraries: Vec<PathBuf> = deps
        .iter()
        .cloned()
        .chain(
            program
                .dependencies_of(main.id)
                .map(|dep| klibs.files[&dep.name].clone()),
        )
        .collect();

    let mut args = vec![
        "-Xir-produce-js".to_string(),
        format!("-Xinclude={}", path_to_str(&klibs.files[&main.name])?),
        "-libraries".to_string(),
        join_path_list(&libraries)?,
        "-ir-output-dir".to_string(),
        path_to_str(&js_dir)?.to_string(),
        "-ir-output-name".to_string(),
        main.name.clone(),
    ];
    args.extend(
        custom_stage_args_for(custom_args, &CompilerPhase::Js)
            .iter()
            .cloned(),
    );
    let response = executor.compile(CompileRequest {
        compiler_target: CompilerTarget::Js,
        args,
    })?;

    let report = PhaseReport {
        phase: CompilerPhase::Js,
        modules: vec![(main.name.clone(), response)],
    };
    let output = if report.failed() {
        None
    } else {
        Some(JsOutput {
            entry: js_entry_file(&js_dir)?,
        })
    };
    Ok((report, output))
}

/// `main.mjs` in `js_dir`, else `main.js`.
///
/// # Errors
///
/// Returns an error when neither exists.
fn js_entry_file(js_dir: &Path) -> Result<PathBuf, Error> {
    ["main.mjs", "main.js"]
        .iter()
        .map(|name| js_dir.join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            anyhow!(
                "The compiler reported success but wrote no main.mjs or main.js to {}",
                js_dir.display()
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::compiler::CompilerExecutionResponse;
    use crate::fs::canonicalize;
    use crate::snippet_map::SnippetMap;
    use std::fs;
    use std::sync::Mutex;
    use tempfile::tempdir;

    /// Fake backend: records requests and answers with scripted exit codes, without a session
    /// runner. Like the compiler, a successful JS request writes `<-ir-output-name>.<entry_ext>`
    /// into `-ir-output-dir`.
    struct FakeExecutor {
        exit_codes: Vec<i32>,
        /// The entry file extension a successful JS request writes; `None` writes nothing.
        entry_ext: Option<&'static str>,
        requests: Mutex<Vec<CompileRequest>>,
    }

    impl FakeExecutor {
        fn new(exit_codes: &[i32]) -> Self {
            Self {
                exit_codes: exit_codes.to_vec(),
                entry_ext: Some("mjs"),
                requests: Mutex::new(Vec::new()),
            }
        }

        fn writing(entry_ext: Option<&'static str>) -> Self {
            Self {
                entry_ext,
                ..Self::new(&[])
            }
        }
    }

    impl CompilerExecutor for FakeExecutor {
        fn compile(&mut self, request: CompileRequest) -> Result<CompilerExecutionResponse, Error> {
            let mut requests = self.requests.lock().unwrap();
            let exit_code = self.exit_codes.get(requests.len()).copied().unwrap_or(0);
            if exit_code == 0
                && let Some(ext) = self.entry_ext
                && request.args.iter().any(|arg| arg == "-Xir-produce-js")
            {
                let value_of = |flag: &str| {
                    let ix = request.args.iter().position(|arg| arg == flag).unwrap();
                    request.args[ix + 1].clone()
                };
                let entry = PathBuf::from(value_of("-ir-output-dir"))
                    .join(format!("{}.{ext}", value_of("-ir-output-name")));
                fs::write(entry, "").unwrap();
            }
            requests.push(request);
            Ok(CompilerExecutionResponse {
                exit_code,
                diagnostics: vec![],
                stdout: String::new(),
                time_ms: 0,
            })
        }
    }

    fn test_compiler_env() -> CompilerEnvironment {
        CompilerEnvironment::new(
            vec![
                PathBuf::from("/kotlinc/lib/kotlin-compiler.jar"),
                PathBuf::from("/kotlinc/lib/kotlin-stdlib.jar"),
            ],
            PathBuf::from("/kotlinc/lib/kotlin-stdlib.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-wasm-js.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-wasm-wasi.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib.jar"),
        )
    }

    /// The run directory as `compile_js` hands it to the compiler: canonical.
    fn expected_output_dir(output_folder: &Path) -> PathBuf {
        canonicalize(output_folder).expect("canonical output directory")
    }

    fn expected_klib_dir(output_folder: &Path) -> PathBuf {
        expected_output_dir(output_folder).join("build/klib")
    }

    /// Each module's name and exit code, in compile order.
    fn exit_codes(report: &PhaseReport) -> Vec<(&str, i32)> {
        report
            .modules
            .iter()
            .map(|(name, response)| (name.as_str(), response.exit_code))
            .collect()
    }

    fn compile(executor: &mut FakeExecutor, code: &str, out: &Path) -> CompilationResult {
        compile_js(executor, &test_compiler_env(), code, out, &BTreeMap::new())
            .expect("pipeline should succeed")
    }

    #[test]
    fn test_pipeline_runs_js_stage_after_successful_klib() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);

        let result = compile(&mut executor, "fun main() {}", out);

        assert_eq!(result.reports.len(), 2);
        assert_eq!(result.reports[0].phase, CompilerPhase::Klib);
        assert_eq!(exit_codes(&result.reports[0]), [("main", 0)]);
        assert_eq!(result.reports[1].phase, CompilerPhase::Js);

        let out_dir = expected_output_dir(out);
        let main_kt = out_dir.join("sources/main/main.kt");
        assert_eq!(
            result.snippet_map,
            SnippetMap::from_iter([(main_kt.clone(), "main.kt".to_string(), 0)])
        );
        let klib_dir = expected_klib_dir(out);
        let main_klib_file = klib_dir.join("main.klib");
        let js_dir = out_dir.join("build/js");
        let expected_phase2_libraries = env.js_stdlib_file().to_string_lossy().to_string();

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);

        assert_eq!(requests[0].compiler_target, CompilerTarget::Js);
        assert_eq!(
            requests[0].args,
            vec![
                main_kt.to_string_lossy().to_string(),
                "-Xir-produce-klib-file".to_string(),
                "-libraries".to_string(),
                "/kotlinc/lib/kotlin-stdlib.klib".to_string(),
                "-ir-output-dir".to_string(),
                klib_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
            ]
        );

        assert_eq!(requests[1].compiler_target, CompilerTarget::Js);
        assert_eq!(
            requests[1].args,
            vec![
                "-Xir-produce-js".to_string(),
                format!("-Xinclude={}", main_klib_file.to_string_lossy()),
                "-libraries".to_string(),
                expected_phase2_libraries,
                "-ir-output-dir".to_string(),
                js_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
            ]
        );

        assert_eq!(fs::read_to_string(&main_kt).unwrap(), "fun main() {}");
        assert_eq!(
            result.output,
            Some(OutputProgram::Js(JsOutput {
                entry: js_dir.join("main.mjs")
            }))
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_pipeline_uses_canonical_klib_paths_through_symlinked_parent() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().expect("tempdir");
        let alias_root = dir.path().join("alias");
        symlink(dir.path(), &alias_root).expect("symlink output parent");
        let out = alias_root.join("output");
        let mut executor = FakeExecutor::new(&[0, 0]);

        compile(&mut executor, "fun main() {}", &out);

        let canonical_klib_dir = fs::canonicalize(dir.path().join("output/build/klib"))
            .expect("canonical klib directory");
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].args[5],
            canonical_klib_dir.to_string_lossy().to_string()
        );
        assert_eq!(
            requests[1].args[1],
            format!("-Xinclude={}/main.klib", canonical_klib_dir.display())
        );
    }

    #[test]
    fn test_pipeline_passes_per_stage_custom_args() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);
        let mut custom_args = BTreeMap::new();
        custom_args.insert(CompilerPhase::Klib, vec!["-nowarn".to_string()]);
        custom_args.insert(CompilerPhase::Js, vec!["-Xjs-strict".to_string()]);

        let result = compile_js(&mut executor, &env, "fun main() {}", out, &custom_args)
            .expect("pipeline should succeed");

        assert_eq!(exit_codes(&result.reports[0]), [("main", 0)]);

        let out_dir = expected_output_dir(out);
        let main_kt = out_dir.join("sources/main/main.kt");
        let klib_dir = expected_klib_dir(out);
        let main_klib_file = klib_dir.join("main.klib");
        let js_dir = out_dir.join("build/js");
        let expected_phase2_libraries = env.js_stdlib_file().to_string_lossy().to_string();

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].args,
            vec![
                main_kt.to_string_lossy().to_string(),
                "-Xir-produce-klib-file".to_string(),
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
                format!("-Xinclude={}", main_klib_file.to_string_lossy()),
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
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let mut executor = FakeExecutor::new(&[0, 0]);
        let code =
            "// FILE: a.kt\nval answer = 42\n// FILE: b.kt\nfun main() { println(answer) }\n";

        compile(&mut executor, code, out);

        let out_dir = expected_output_dir(out);
        let a_kt = out_dir.join("sources/main/a.kt");
        let b_kt = out_dir.join("sources/main/b.kt");
        let klib_dir = expected_klib_dir(out);

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].args,
            vec![
                a_kt.to_string_lossy().to_string(),
                b_kt.to_string_lossy().to_string(),
                "-Xir-produce-klib-file".to_string(),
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
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0, 0]);

        let code = "\
// MODULE: utils
// FILE: a.kt
val answer = 42
// MODULE: main(utils)
// FILE: b.kt
fun main() { println(answer) }
";
        compile(&mut executor, code, out);

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);

        let phase2_args = &requests[2].args;
        let libraries_idx = phase2_args
            .iter()
            .position(|arg| arg == "-libraries")
            .expect("-libraries flag should be present");
        let libraries_value = &phase2_args[libraries_idx + 1];

        let split: Vec<PathBuf> = std::env::split_paths(libraries_value).collect();
        assert_eq!(
            split,
            vec![
                env.js_stdlib_file().clone(),
                expected_klib_dir(out).join("utils.klib")
            ]
        );
    }

    #[test]
    fn test_pipeline_phase1_passes_dependency_klibs_in_libraries() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0, 0]);

        let code = "\
// MODULE: utils
// FILE: a.kt
val answer = 42
// MODULE: main(utils)
// FILE: b.kt
fun main() { println(answer) }
";
        compile(&mut executor, code, out);

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);

        let libraries_of = |request_ix: usize| -> Vec<PathBuf> {
            let args = &requests[request_ix].args;
            let libraries_idx = args
                .iter()
                .position(|arg| arg == "-libraries")
                .expect("-libraries flag should be present");
            std::env::split_paths(&args[libraries_idx + 1]).collect()
        };

        // A dependency-less module compiles against the stdlib alone…
        assert_eq!(libraries_of(0), vec![env.js_stdlib_file().clone()]);
        // …and a dependent module also links its dependency's klib.
        assert_eq!(
            libraries_of(1),
            vec![
                env.js_stdlib_file().clone(),
                expected_klib_dir(out).join("utils.klib")
            ]
        );
    }

    #[test]
    fn test_pipeline_stops_at_first_failed_module() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let mut executor = FakeExecutor::new(&[0, 1]);

        // A dependency chain forces the order: utils → math → main.
        let code = "\
// MODULE: utils
// FILE: a.kt
val answer = 42
// MODULE: math(utils)
// FILE: m.kt
fun square(x: Int) = x * x
// MODULE: main(math)
// FILE: main.kt
fun main() { println(square(answer)) }
";
        let result = compile(&mut executor, code, out);

        assert_eq!(result.reports.len(), 1);
        assert_eq!(result.reports[0].phase, CompilerPhase::Klib);
        assert_eq!(exit_codes(&result.reports[0]), [("utils", 0), ("math", 1)]);
        assert_eq!(result.output, None);
        let sources = expected_output_dir(out).join("sources");
        assert_eq!(
            result.snippet_map,
            SnippetMap::from_iter([
                (sources.join("utils/a.kt"), "a.kt".to_string(), 2),
                (sources.join("math/m.kt"), "m.kt".to_string(), 5),
                (sources.join("main/main.kt"), "main.kt".to_string(), 8),
            ])
        );

        // The failed module's dependants never reach the compiler.
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
    }

    #[test]
    fn test_pipeline_outputs_the_js_fallback_entry() {
        let dir = tempdir().expect("tempdir");
        let mut executor = FakeExecutor::writing(Some("js"));

        let result = compile(&mut executor, "fun main() {}", dir.path());

        let js_dir = expected_output_dir(dir.path()).join("build/js");
        assert_eq!(
            result.output,
            Some(OutputProgram::Js(JsOutput {
                entry: js_dir.join("main.js")
            }))
        );
    }

    #[test]
    fn test_pipeline_errors_when_the_compiler_writes_no_entry_file() {
        let dir = tempdir().expect("tempdir");
        let mut executor = FakeExecutor::writing(None);

        let error = compile_js(
            &mut executor,
            &test_compiler_env(),
            "fun main() {}",
            dir.path(),
            &BTreeMap::new(),
        )
        .expect_err("a missing entry file must fail the pipeline");

        assert!(
            error.to_string().contains("no main.mjs or main.js"),
            "{error}"
        );
    }

    #[test]
    fn test_pipeline_rejects_a_compiler_below_the_supported_range() {
        let dir = tempdir().expect("tempdir");
        let env = test_compiler_env().with_build_version("1.9.24-release-822");
        let mut executor = FakeExecutor::new(&[]);

        let error = compile_js(
            &mut executor,
            &env,
            "fun main() {}",
            dir.path(),
            &BTreeMap::new(),
        )
        .expect_err("an unsupported compiler must fail the pipeline");

        assert!(error.to_string().contains("kbox supports"), "{error}");
        assert!(executor.requests.lock().unwrap().is_empty());
        assert!(!dir.path().join("sources").exists());
    }

    #[test]
    fn js_pipeline_lists_the_js_stages_in_execution_order() {
        assert_eq!(js_pipeline(), &[CompilerPhase::Klib, CompilerPhase::Js]);
    }

    #[test]
    fn js_entry_file_prefers_mjs_over_js() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("main.js"), "").expect("js");
        fs::write(dir.path().join("main.mjs"), "").expect("mjs");

        assert_eq!(
            js_entry_file(dir.path()).unwrap(),
            dir.path().join("main.mjs")
        );
    }

    #[test]
    fn js_entry_file_is_an_error_without_output() {
        let dir = tempdir().expect("tempdir");

        assert!(js_entry_file(dir.path()).is_err());
    }

    #[test]
    fn test_pipeline_skips_js_stage_after_failed_klib() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let mut executor = FakeExecutor::new(&[1]);

        let result = compile(&mut executor, "fun main( {", out);

        assert_eq!(result.reports.len(), 1);
        assert_eq!(result.reports[0].phase, CompilerPhase::Klib);
        assert_eq!(exit_codes(&result.reports[0]), [("main", 1)]);
        assert_eq!(result.output, None);
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].compiler_target, CompilerTarget::Js);
    }

    /// Whether `compile_js_klibs` passes `-Xir-produce-klib-file` to a compiler of `version`.
    fn passes_klib_flag(version: Option<&str>) -> bool {
        let dir = tempdir().expect("tempdir");
        let saved = save_program(parse_program("fun main() {}").unwrap(), dir.path()).unwrap();
        let version = version.map(|build| KotlinVersion::from_build(build).expect("version"));
        let mut executor = FakeExecutor::new(&[0]);

        compile_js_klibs(
            &mut executor,
            &saved,
            &[],
            version.as_ref(),
            &BTreeMap::new(),
        )
        .expect("phase 1 compiles");

        let requests = executor.requests.lock().unwrap();
        requests[0]
            .args
            .iter()
            .any(|arg| arg == "-Xir-produce-klib-file")
    }

    #[test]
    fn phase1_passes_the_klib_flag_to_compilers_older_than_2_4_21() {
        assert!(passes_klib_flag(Some("2.4.20-release-1")));
    }

    #[test]
    fn phase1_drops_the_klib_flag_since_2_4_21() {
        assert!(!passes_klib_flag(Some("2.4.21-release-1")));
    }

    #[test]
    fn phase1_keeps_the_klib_flag_when_the_version_is_unknown() {
        assert!(passes_klib_flag(None));
    }
}
