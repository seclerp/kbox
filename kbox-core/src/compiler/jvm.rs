use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Error, bail};

use super::compiler::{
    CompilationResult, CompileRequest, CompilerExecutor, CompilerPhase, OutputProgram, PhaseReport,
    compile_modules, custom_stage_args_for,
};
use super::env::CompilerEnvironment;
use super::target::CompilerTarget;
use crate::fs::{join_path_list, path_args, path_to_str};
use crate::program::{SavedProgram, parse_program, save_program};

/// JVM: every module compiled to a jar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JvmOutput {
    pub main_jar: PathBuf,
    /// The other modules' jars, in dependency order.
    pub jars: Vec<PathBuf>,
}

/// Stages of the Kotlin/JVM pipeline, in execution order.
///
/// K2JVM compiles source straight to bytecode, so the pipeline is a single stage: every
/// module to its own jar.
pub fn jvm_pipeline() -> &'static [CompilerPhase] {
    &[CompilerPhase::Jvm]
}

/// Compiles every module of the snippet to its own jar, in dependency order.
///
/// # Errors
///
/// Returns an error when the compiler is older than the JVM target's supported range, the
/// snippet doesn't parse, a file can't be written, the compiler executor fails, or the
/// compiler reports success without writing `main.jar`.
pub fn compile_jvm(
    executor: &mut impl CompilerExecutor,
    env: &CompilerEnvironment,
    snippet: &str,
    out_dir: &Path,
    custom_args: &BTreeMap<CompilerPhase, Vec<String>>,
) -> Result<CompilationResult, Error> {
    CompilerTarget::Jvm.ensure_supported(env)?;
    let saved = save_program(parse_program(snippet)?, out_dir)?;

    let (report, jvm) = compile_jars(executor, &saved, custom_args)?;
    Ok(CompilationResult {
        reports: vec![report],
        output: jvm.map(OutputProgram::Jvm),
        snippet_map: saved.snippet_map(),
    })
}

/// Compiles every module to `build/jvm/<module>.jar`, with its dependencies' jars on
/// `-classpath`.
fn compile_jars(
    executor: &mut impl CompilerExecutor,
    saved: &SavedProgram,
    custom_args: &BTreeMap<CompilerPhase, Vec<String>>,
) -> Result<(PhaseReport, Option<JvmOutput>), Error> {
    let jar_dir = saved.prepare_build_dir("jvm")?;
    let jars = saved.output_files(&jar_dir, "jar");
    let custom = custom_stage_args_for(custom_args, &CompilerPhase::Jvm);

    // The JVM compiler puts the stdlib on the compile classpath itself: no global deps.
    let modules = compile_modules(
        executor,
        saved,
        &[],
        &jars,
        |executor, name, deps, sources| {
            let mut args = path_args(sources)?;
            if !deps.is_empty() {
                args.extend(["-classpath".to_string(), join_path_list(&deps)?]);
            }
            args.extend([
                "-module-name".to_string(),
                name.to_string(),
                "-d".to_string(),
                path_to_str(&jars[name])?.to_string(),
            ]);
            args.extend(custom.iter().cloned());
            executor.compile(CompileRequest {
                compiler_target: CompilerTarget::Jvm,
                args,
            })
        },
    )?;

    let report = PhaseReport {
        phase: CompilerPhase::Jvm,
        modules,
    };
    let output = if report.failed() {
        None
    } else {
        Some(jvm_output(&report, &jars)?)
    };
    Ok((report, output))
}

/// `main.jar` plus the other modules' jars, in compile order.
///
/// # Errors
///
/// Returns an error when the compiler reported success but wrote no `main.jar`.
fn jvm_output(report: &PhaseReport, jars: &HashMap<String, PathBuf>) -> Result<JvmOutput, Error> {
    let main_jar = jars["main"].clone();
    if !main_jar.is_file() {
        bail!(
            "The compiler reported success but wrote no {}",
            main_jar.display()
        );
    }
    let jars = report
        .modules
        .iter()
        .filter(|(name, _)| name != "main")
        .map(|(name, _)| jars[name].clone())
        .collect();
    Ok(JvmOutput { main_jar, jars })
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
    /// runner. Like the compiler, a successful request writes its `-d` jar, unless `writes` is
    /// off.
    struct FakeExecutor {
        exit_codes: Vec<i32>,
        writes: bool,
        requests: Mutex<Vec<CompileRequest>>,
    }

    impl FakeExecutor {
        fn new(exit_codes: &[i32]) -> Self {
            Self {
                exit_codes: exit_codes.to_vec(),
                writes: true,
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    impl CompilerExecutor for FakeExecutor {
        fn compile(&mut self, request: CompileRequest) -> Result<CompilerExecutionResponse, Error> {
            let mut requests = self.requests.lock().unwrap();
            let exit_code = self.exit_codes.get(requests.len()).copied().unwrap_or(0);
            if exit_code == 0 && self.writes {
                let ix = request.args.iter().position(|arg| arg == "-d").unwrap();
                fs::write(&request.args[ix + 1], "").unwrap();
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
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-js.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-wasm-js.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-wasm-wasi.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib.jar"),
        )
    }

    /// The run directory as `compile_jvm` hands it to the compiler: canonical.
    fn expected_output_dir(output_folder: &Path) -> PathBuf {
        canonicalize(output_folder).expect("canonical output directory")
    }

    fn expected_jvm_dir(output_folder: &Path) -> PathBuf {
        expected_output_dir(output_folder).join("build/jvm")
    }

    /// Each module's name and exit code, in compile order.
    fn exit_codes(report: &PhaseReport) -> Vec<(&str, i32)> {
        report
            .modules
            .iter()
            .map(|(name, response)| (name.as_str(), response.exit_code))
            .collect()
    }

    #[test]
    fn test_pipeline_compiles_a_single_module_to_a_jar() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0]);

        let result = compile_jvm(&mut executor, &env, "fun main() {}", out, &BTreeMap::new())
            .expect("pipeline should succeed");

        assert_eq!(result.reports.len(), 1);
        assert_eq!(result.reports[0].phase, CompilerPhase::Jvm);

        let out_dir = expected_output_dir(out);
        let main_kt = out_dir.join("sources/main/main.kt");
        assert_eq!(
            result.snippet_map,
            SnippetMap::from_iter([(main_kt.clone(), "main.kt".to_string(), 0)])
        );
        let main_jar = expected_jvm_dir(out).join("main.jar");

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].compiler_target, CompilerTarget::Jvm);
        assert_eq!(
            requests[0].args,
            vec![
                main_kt.to_string_lossy().to_string(),
                "-module-name".to_string(),
                "main".to_string(),
                "-d".to_string(),
                main_jar.to_string_lossy().to_string(),
            ]
        );
        assert!(!requests[0].args.contains(&"-classpath".to_string()));
        assert_eq!(
            fs::read_to_string(&main_kt).unwrap(),
            "fun main() {}",
            "the snippet is saved as the compiled source"
        );

        assert_eq!(exit_codes(&result.reports[0]), [("main", 0)]);
        assert_eq!(
            result.output,
            Some(OutputProgram::Jvm(JvmOutput {
                main_jar,
                jars: vec![]
            }))
        );
    }

    #[test]
    fn test_pipeline_includes_all_multifile_source_paths_in_args() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0]);
        let code =
            "// FILE: a.kt\nval answer = 42\n// FILE: b.kt\nfun main() { println(answer) }\n";

        compile_jvm(&mut executor, &env, code, out, &BTreeMap::new())
            .expect("pipeline should succeed");

        let out_dir = expected_output_dir(out);
        let a_kt = out_dir.join("sources/main/a.kt");
        let b_kt = out_dir.join("sources/main/b.kt");
        let main_jar = expected_jvm_dir(out).join("main.jar");

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].args,
            vec![
                a_kt.to_string_lossy().to_string(),
                b_kt.to_string_lossy().to_string(),
                "-module-name".to_string(),
                "main".to_string(),
                "-d".to_string(),
                main_jar.to_string_lossy().to_string(),
            ]
        );
    }

    #[test]
    fn test_pipeline_passes_dependency_jars_on_the_classpath() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);

        let code = "\
// MODULE: utils
// FILE: a.kt
val answer = 42
// MODULE: main(utils)
// FILE: b.kt
fun main() { println(answer) }
";
        compile_jvm(&mut executor, &env, code, out, &BTreeMap::new())
            .expect("pipeline should succeed");

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);

        let classpath_of = |request_ix: usize| -> Vec<PathBuf> {
            let args = &requests[request_ix].args;
            let ix = args
                .iter()
                .position(|arg| arg == "-classpath")
                .expect("-classpath flag should be present");
            std::env::split_paths(&args[ix + 1]).collect()
        };

        // A dependency-less module compiles without `-classpath`…
        assert!(!requests[0].args.contains(&"-classpath".to_string()));
        // …and a dependent module resolves against the dependency's jar.
        assert_eq!(
            classpath_of(1),
            vec![expected_jvm_dir(out).join("utils.jar")]
        );
    }

    #[test]
    fn test_pipeline_passes_custom_args() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0]);
        let mut custom_args = BTreeMap::new();
        custom_args.insert(CompilerPhase::Jvm, vec!["-nowarn".to_string()]);

        compile_jvm(&mut executor, &env, "fun main() {}", out, &custom_args)
            .expect("pipeline should succeed");

        let out_dir = expected_output_dir(out);
        let main_kt = out_dir.join("sources/main/main.kt");
        let main_jar = expected_jvm_dir(out).join("main.jar");

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].args,
            vec![
                main_kt.to_string_lossy().to_string(),
                "-module-name".to_string(),
                "main".to_string(),
                "-d".to_string(),
                main_jar.to_string_lossy().to_string(),
                "-nowarn".to_string(),
            ]
        );
    }

    #[test]
    fn test_pipeline_stops_at_first_failed_module() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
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
        let result = compile_jvm(&mut executor, &env, code, out, &BTreeMap::new())
            .expect("pipeline itself should not fail");

        assert_eq!(result.reports.len(), 1);
        assert_eq!(result.reports[0].phase, CompilerPhase::Jvm);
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
    fn test_pipeline_outputs_main_jar_and_dependency_jars_in_compile_order() {
        let dir = tempdir().expect("tempdir");
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[]);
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

        let result = compile_jvm(&mut executor, &env, code, dir.path(), &BTreeMap::new())
            .expect("pipeline should succeed");

        let jvm_dir = expected_jvm_dir(dir.path());
        assert_eq!(
            result.output,
            Some(OutputProgram::Jvm(JvmOutput {
                main_jar: jvm_dir.join("main.jar"),
                jars: vec![jvm_dir.join("utils.jar"), jvm_dir.join("math.jar")],
            }))
        );
    }

    #[test]
    fn test_pipeline_errors_when_the_compiler_writes_no_main_jar() {
        let dir = tempdir().expect("tempdir");
        let env = test_compiler_env();
        let mut executor = FakeExecutor {
            writes: false,
            ..FakeExecutor::new(&[])
        };

        let error = compile_jvm(
            &mut executor,
            &env,
            "fun main() {}",
            dir.path(),
            &BTreeMap::new(),
        )
        .expect_err("a missing main.jar must fail the pipeline");

        assert!(error.to_string().contains("wrote no"), "{error}");
        assert!(error.to_string().contains("main.jar"), "{error}");
    }

    #[test]
    fn test_pipeline_rejects_a_compiler_below_the_supported_range() {
        let dir = tempdir().expect("tempdir");
        let env = test_compiler_env().with_build_version("1.9.24-release-822");
        let mut executor = FakeExecutor::new(&[]);

        let error = compile_jvm(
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

    #[cfg(unix)]
    #[test]
    fn test_pipeline_uses_canonical_jar_paths_through_symlinked_parent() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().expect("tempdir");
        let alias_root = dir.path().join("alias");
        symlink(dir.path(), &alias_root).expect("symlink output parent");
        let out = alias_root.join("output");
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0]);

        compile_jvm(&mut executor, &env, "fun main() {}", &out, &BTreeMap::new())
            .expect("pipeline should succeed");

        let canonical_jvm_dir =
            fs::canonicalize(dir.path().join("output/build/jvm")).expect("canonical jvm directory");
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let d_index = requests[0]
            .args
            .iter()
            .position(|arg| arg == "-d")
            .expect("-d flag should be present");
        assert_eq!(
            requests[0].args[d_index + 1],
            canonical_jvm_dir
                .join("main.jar")
                .to_string_lossy()
                .to_string()
        );
    }

    #[test]
    fn jvm_pipeline_lists_the_jvm_stages_in_execution_order() {
        assert_eq!(jvm_pipeline(), &[CompilerPhase::Jvm]);
    }
}
