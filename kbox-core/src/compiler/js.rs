use std::collections::{BTreeMap, HashMap};
use std::env;
use std::path::{Path, PathBuf};

use anyhow::{Error, anyhow};

use super::compiler::{CompileRequest, CompileResponse, CompilerExecutor, PipelineResponse};
use super::env::CompilerEnvironment;
use super::target::CompilerTarget;
use crate::fs::{path_to_str, prepare_dirs};
use crate::program::{parse_program, save_program_files, topo_sort_program};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum JsCompiler {
    JsPhase1,
    JsPhase2,
}

/// Stages of the Kotlin/JS pipeline, in execution order.
///
/// The single source of truth for the args editors the UI renders — one per
/// stage — and for tests. New targets add new pipeline functions; callers
/// never hardcode the stage list.
pub fn js_pipeline() -> &'static [JsCompiler] {
    &[JsCompiler::JsPhase1, JsCompiler::JsPhase2]
}

pub fn compile_js(
    compiler_executor: &mut impl CompilerExecutor,
    compiler_env: &CompilerEnvironment,
    input_code: String,
    output_folder: &Path,
    custom_args: &BTreeMap<JsCompiler, Vec<String>>,
) -> Result<PipelineResponse, Error> {
    let sources_dir = &output_folder.join("sources");
    let klib_dir = output_folder.join("build/klib");
    let js_dir = &output_folder.join("build/js");

    prepare_dirs(&[output_folder, sources_dir, &klib_dir, js_dir])?;

    #[cfg(unix)]
    let klib_dir = klib_dir.canonicalize().map_err(|error| {
        anyhow!(
            "Can't canonicalize KLIB output directory '{}': {error}",
            klib_dir.display()
        )
    })?;

    let program = parse_program(&mut input_code.as_bytes())?;
    let input_files_by_modules = save_program_files(sources_dir, &program)?;

    let modules_klib_output_files: HashMap<&str, PathBuf> = program
        .modules()
        .iter()
        .map(|m| (m.name.as_str(), klib_dir.join(format!("{}.klib", m.name))))
        .collect();

    let compile_sequence = topo_sort_program(&program)?;

    let mut klib_response: Vec<(String, CompileResponse)> = Vec::new();
    for module_id in compile_sequence {
        let module = program.get_module(module_id).unwrap();
        let module_deps_files: Vec<PathBuf> = program
            .dependencies_of(module.id)
            .map(|d| {
                modules_klib_output_files
                    .get(d.name.as_str())
                    .unwrap()
                    .clone()
            })
            .collect();
        let module_source_files = input_files_by_modules.get(&module.name).unwrap();

        let module_klib_response = compile_js_phase1(
            &mut *compiler_executor,
            compiler_env,
            &module.name,
            module_deps_files.as_slice(),
            module_source_files.as_slice(),
            &klib_dir,
            custom_stage_args_for(custom_args, &JsCompiler::JsPhase1),
        )?;

        let exit_code = module_klib_response.exit_code;
        klib_response.push((module.name.clone(), module_klib_response));

        if exit_code != 0 {
            return Ok(PipelineResponse {
                klib: klib_response,
                js: None,
            });
        }
    }
    let main_module = program.get_module_by_name("main").unwrap();
    let main_klib_file = modules_klib_output_files.get("main").unwrap();
    let main_deps_files: Vec<PathBuf> = program
        .dependencies_of(main_module.id)
        .map(|d| {
            modules_klib_output_files
                .get(d.name.as_str())
                .unwrap()
                .clone()
        })
        .collect();

    let js_response = compile_js_phase2(
        &mut *compiler_executor,
        compiler_env,
        &main_module.name,
        main_klib_file,
        &main_deps_files,
        js_dir,
        custom_stage_args_for(custom_args, &JsCompiler::JsPhase2),
    )?;

    Ok(PipelineResponse {
        klib: klib_response,
        js: Some(js_response),
    })
}

fn compile_js_phase1(
    compiler_executor: &mut impl CompilerExecutor,
    compiler_environment: &CompilerEnvironment,
    module_name: &str,
    module_klib_deps_files: &[PathBuf],
    module_source_files: &[PathBuf],
    klib_out_dir: &Path,
    custom_args: &[String],
) -> Result<CompileResponse, Error> {
    let klib_out_dir_str = path_to_str(klib_out_dir)?;
    let js_stdlib = compiler_environment.js_stdlib_file().as_path();

    let mut klib_deps = vec![js_stdlib];
    for klib_dep in module_klib_deps_files {
        klib_deps.push(klib_dep.as_path());
    }
    let klib_deps_joined = env::join_paths(&klib_deps)?
        .into_string()
        .map_err(|bad| anyhow!("path is not valid UTF-8: {bad:?}"))?;

    let mut args = Vec::with_capacity(module_source_files.len() + 7 + custom_args.len());
    for source in module_source_files {
        args.push(path_to_str(source)?.to_string());
    }
    args.extend(
        [
            "-Xir-produce-klib-file",
            "-libraries",
            klib_deps_joined.as_str(),
            "-ir-output-dir",
            klib_out_dir_str,
            "-ir-output-name",
            module_name,
        ]
        .map(String::from),
    );
    args.extend(custom_args.iter().cloned());

    compiler_executor.compile(CompileRequest {
        compiler_target: CompilerTarget::Js,
        args,
    })
}

fn compile_js_phase2(
    compiler_executor: &mut impl CompilerExecutor,
    compiler_environment: &CompilerEnvironment,
    module_name: &str,
    module_klib_file: &Path,
    module_klib_deps_files: &[PathBuf],
    js_out_dir: &Path,
    custom_args: &[String],
) -> Result<CompileResponse, Error> {
    let js_stdlib = compiler_environment.js_stdlib_file();
    let klib_str = path_to_str(module_klib_file)?;
    let js_out_dir_str = path_to_str(js_out_dir)?;

    let mut klib_deps = vec![js_stdlib];
    for klib_dep in module_klib_deps_files {
        klib_deps.push(klib_dep);
    }

    let klib_deps_joined = env::join_paths(&klib_deps)?
        .into_string()
        .map_err(|bad| anyhow!("path is not valid UTF-8: {bad:?}"))?;

    let mut args = vec![
        "-Xir-produce-js".to_string(),
        format!("-Xinclude={klib_str}"),
        "-libraries".to_string(),
        klib_deps_joined,
        "-ir-output-dir".to_string(),
        js_out_dir_str.to_string(),
        "-ir-output-name".to_string(),
        module_name.to_string(),
    ];
    args.extend(custom_args.iter().cloned());

    compiler_executor.compile(CompileRequest {
        compiler_target: CompilerTarget::Js,
        args,
    })
}

/// The user's args for `stage`, or none when the map has no entry.
fn custom_stage_args_for<'a>(
    custom_args: &'a BTreeMap<JsCompiler, Vec<String>>,
    stage: &JsCompiler,
) -> &'a [String] {
    custom_args.get(stage).map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Mutex;
    use tempfile::tempdir;

    /// Fake backend: records requests and answers with scripted exit codes, without a session runner.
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
        fn compile(&mut self, request: CompileRequest) -> Result<CompileResponse, Error> {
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

    fn test_compiler_env() -> CompilerEnvironment {
        CompilerEnvironment::new(
            vec![
                PathBuf::from("/kotlinc/lib/kotlin-compiler.jar"),
                PathBuf::from("/kotlinc/lib/kotlin-stdlib.jar"),
            ],
            PathBuf::from("/kotlinc/lib/kotlin-stdlib.klib"),
        )
    }

    fn expected_klib_dir(output_folder: &Path) -> PathBuf {
        let klib_dir = output_folder.join("build/klib");
        #[cfg(unix)]
        {
            klib_dir.canonicalize().expect("canonical klib directory")
        }
        #[cfg(not(unix))]
        {
            klib_dir
        }
    }

    #[test]
    fn test_pipeline_runs_js_stage_after_successful_klib() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);

        let response = compile_js(
            &mut executor,
            &env,
            "fun main() {}".to_string(),
            out,
            &BTreeMap::new(),
        )
        .expect("pipeline should succeed");

        assert_eq!(response.klib[0].1.exit_code, 0);
        assert!(response.js.is_some());

        let main_kt = out.join("sources/main/main.kt");
        let klib_dir = expected_klib_dir(out);
        let main_klib_file = klib_dir.join("main.klib");
        let js_dir = out.join("build/js");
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
    }

    #[cfg(unix)]
    #[test]
    fn test_pipeline_uses_canonical_klib_paths_through_symlinked_parent() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().expect("tempdir");
        let alias_root = dir.path().join("alias");
        symlink(dir.path(), &alias_root).expect("symlink output parent");
        let out = alias_root.join("output");
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);

        compile_js(
            &mut executor,
            &env,
            "fun main() {}".to_string(),
            &out,
            &BTreeMap::new(),
        )
        .expect("pipeline should succeed");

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
        custom_args.insert(JsCompiler::JsPhase1, vec!["-nowarn".to_string()]);
        custom_args.insert(JsCompiler::JsPhase2, vec!["-Xjs-strict".to_string()]);

        let response = compile_js(
            &mut executor,
            &env,
            "fun main() {}".to_string(),
            out,
            &custom_args,
        )
        .expect("pipeline should succeed");

        assert_eq!(response.klib[0].1.exit_code, 0);

        let main_kt = out.join("sources/main/main.kt");
        let klib_dir = expected_klib_dir(out);
        let main_klib_file = klib_dir.join("main.klib");
        let js_dir = out.join("build/js");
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
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);
        let code =
            "// FILE: a.kt\nval answer = 42\n// FILE: b.kt\nfun main() { println(answer) }\n";

        compile_js(&mut executor, &env, code.to_string(), out, &BTreeMap::new())
            .expect("pipeline should succeed");

        let a_kt = out.join("sources/main/a.kt");
        let b_kt = out.join("sources/main/b.kt");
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
        compile_js(&mut executor, &env, code.to_string(), out, &BTreeMap::new())
            .expect("pipeline should succeed");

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
        compile_js(&mut executor, &env, code.to_string(), out, &BTreeMap::new())
            .expect("pipeline should succeed");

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
        let response = compile_js(&mut executor, &env, code.to_string(), out, &BTreeMap::new())
            .expect("pipeline itself should not fail");

        assert_eq!(response.klib.len(), 2);
        assert_eq!(response.klib[0].0, "utils");
        assert_eq!(response.klib[0].1.exit_code, 0);
        assert_eq!(response.klib[1].0, "math");
        assert_eq!(response.klib[1].1.exit_code, 1);
        assert!(response.js.is_none());

        // The failed module's dependants never reach the compiler.
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
    }

    #[test]
    fn js_pipeline_lists_the_js_stages_in_execution_order() {
        assert_eq!(js_pipeline(), &[JsCompiler::JsPhase1, JsCompiler::JsPhase2]);
    }

    #[test]
    fn test_pipeline_skips_js_stage_after_failed_klib() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[1]);

        let response = compile_js(
            &mut executor,
            &env,
            "fun main( {".to_string(),
            out,
            &BTreeMap::new(),
        )
        .expect("pipeline itself should not fail");

        assert_eq!(response.klib[0].1.exit_code, 1);
        assert!(response.js.is_none());
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].compiler_target, CompilerTarget::Js);
    }
}
