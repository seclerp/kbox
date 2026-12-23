use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Error, anyhow};

use super::compiler::{
    CompilationResult, CompileRequest, CompilerExecutor, CompilerPhase, OutputProgram, PhaseReport,
    compile_modules, custom_stage_args_for,
};
use super::env::CompilerEnvironment;
use super::js::{JsOutput, KlibOutput};
use super::target::CompilerTarget;
use crate::KotlinVersion;
use crate::fs::{join_path_list, path_args, path_to_str};
use crate::program::{SavedProgram, parse_program, save_program};

pub enum WasmTarget {
    WasmJs,
    WasmWasi,
}

impl WasmTarget {
    /// The Kotlin stdlib klib this target compiles and links against.
    ///
    /// # Errors
    ///
    /// Returns an error when the compiler doesn't ship it (Wasm-JS before 2.4.0, Wasm-WASI
    /// before 2.4.20).
    fn stdlib_file<'a>(&self, compiler_env: &'a CompilerEnvironment) -> Result<&'a PathBuf, Error> {
        let (stdlib, name, since) = match self {
            WasmTarget::WasmJs => (compiler_env.wasm_js_stdlib_file(), "wasm-js", "2.4.0"),
            WasmTarget::WasmWasi => (compiler_env.wasm_wasi_stdlib_file(), "wasm-wasi", "2.4.20"),
        };
        stdlib.ok_or_else(|| {
            anyhow!(
                "This compiler doesn't ship kotlin-stdlib-{name}.klib. The {name} target needs Kotlin {since} or newer."
            )
        })
    }

    /// The runner target, which selects `KotlinWasmCompiler`.
    fn compiler_target(&self) -> CompilerTarget {
        match self {
            WasmTarget::WasmJs => CompilerTarget::WasmJs,
            WasmTarget::WasmWasi => CompilerTarget::WasmWasi,
        }
    }

    /// The `-Xwasm-target` flag; both phases need it.
    fn target_arg(&self) -> &'static str {
        match self {
            WasmTarget::WasmJs => "-Xwasm-target=wasm-js",
            WasmTarget::WasmWasi => "-Xwasm-target=wasm-wasi",
        }
    }

    /// The name of the pipeline's second, codegen phase.
    fn phase2(&self) -> CompilerPhase {
        match self {
            WasmTarget::WasmJs => CompilerPhase::WasmJs,
            WasmTarget::WasmWasi => CompilerPhase::WasmWasi,
        }
    }
}

/// Stages of the Kotlin/Wasm pipeline for `target`, in execution order.
///
pub fn wasm_pipeline(target: &WasmTarget) -> &'static [CompilerPhase] {
    match target {
        WasmTarget::WasmJs => &[CompilerPhase::Klib, CompilerPhase::WasmJs],
        WasmTarget::WasmWasi => &[CompilerPhase::Klib, CompilerPhase::WasmWasi],
    }
}

/// Compiles the snippet to Wasm: every module to a klib, then main's klib to Wasm and its
/// `.mjs` loader.
///
/// # Errors
///
/// Returns an error when the compiler is older than the target's supported range or lacks its
/// stdlib, the snippet doesn't parse, a file can't be written, the compiler executor fails,
/// or the Wasm step reports success without writing the loader.
pub fn compile_wasm(
    executor: &mut impl CompilerExecutor,
    env: &CompilerEnvironment,
    wasm_target: WasmTarget,
    snippet: &str,
    out_dir: &Path,
    custom_args: &BTreeMap<CompilerPhase, Vec<String>>,
) -> Result<CompilationResult, Error> {
    wasm_target.compiler_target().ensure_supported(env)?;
    let saved = save_program(parse_program(snippet)?, out_dir)?;
    let deps = collect_wasm_deps(&wasm_target, env)?;

    let version = env.version();
    let (klib_report, klibs) = compile_wasm_klibs(
        executor,
        &wasm_target,
        &saved,
        &deps,
        version.as_ref(),
        custom_args,
    )?;
    let Some(klibs) = klibs else {
        return Ok(CompilationResult {
            reports: vec![klib_report],
            output: None,
            snippet_map: saved.snippet_map(),
        });
    };
    let (wasm_report, js) =
        generate_wasm(executor, &wasm_target, &saved, &klibs, &deps, custom_args)?;
    Ok(CompilationResult {
        reports: vec![klib_report, wasm_report],
        output: js.map(OutputProgram::Js),
        snippet_map: saved.snippet_map(),
    })
}

/// The klibs every Wasm module compiles and links against: the target's Wasm stdlib.
fn collect_wasm_deps(
    wasm_target: &WasmTarget,
    env: &CompilerEnvironment,
) -> Result<Vec<PathBuf>, Error> {
    Ok(vec![wasm_target.stdlib_file(env)?.clone()])
}

/// Compiles every module to `build/klib/<module>.klib`, against `deps` and its dependencies'
/// klibs.
fn compile_wasm_klibs(
    executor: &mut impl CompilerExecutor,
    wasm_target: &WasmTarget,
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
                wasm_target.target_arg().to_string(),
                "-libraries".to_string(),
                join_path_list(&deps)?,
                "-ir-output-dir".to_string(),
                klib_dir_arg.to_string(),
                "-ir-output-name".to_string(),
                name.to_string(),
            ]);
            args.extend(custom.iter().cloned());
            executor.compile(CompileRequest {
                compiler_target: wasm_target.compiler_target(),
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

/// Generates Wasm and its `.mjs` loader into `build/wasm` from main's klib, linked against
/// `deps` and main's dependency klibs.
///
/// # Errors
///
/// Returns an error when the compiler exits 0 but leaves no `main.mjs` or `main.js`.
fn generate_wasm(
    executor: &mut impl CompilerExecutor,
    wasm_target: &WasmTarget,
    saved: &SavedProgram,
    klibs: &KlibOutput,
    deps: &[PathBuf],
    custom_args: &BTreeMap<CompilerPhase, Vec<String>>,
) -> Result<(PhaseReport, Option<JsOutput>), Error> {
    let wasm_dir = saved.prepare_build_dir("wasm")?;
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
        wasm_target.target_arg().to_string(),
        "-libraries".to_string(),
        join_path_list(&libraries)?,
        "-ir-output-dir".to_string(),
        path_to_str(&wasm_dir)?.to_string(),
        "-ir-output-name".to_string(),
        main.name.clone(),
    ];
    args.extend(
        custom_stage_args_for(custom_args, &wasm_target.phase2())
            .iter()
            .cloned(),
    );
    let response = executor.compile(CompileRequest {
        compiler_target: wasm_target.compiler_target(),
        args,
    })?;

    let report = PhaseReport {
        phase: wasm_target.phase2(),
        modules: vec![(main.name.clone(), response)],
    };
    let output = if report.failed() {
        None
    } else {
        Some(JsOutput {
            entry: wasm_entry_file(&wasm_dir)?,
        })
    };
    Ok((report, output))
}

/// `main.mjs` in `wasm_dir`, else `main.js`.
///
/// # Errors
///
/// Returns an error when neither exists.
fn wasm_entry_file(wasm_dir: &Path) -> Result<PathBuf, Error> {
    ["main.mjs", "main.js"]
        .iter()
        .map(|name| wasm_dir.join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            anyhow!(
                "The compiler reported success but wrote no main.mjs or main.js to {}",
                wasm_dir.display()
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
    /// runner. Like the compiler, a successful codegen request writes
    /// `<-ir-output-name>.<entry_ext>` into `-ir-output-dir`.
    struct FakeExecutor {
        exit_codes: Vec<i32>,
        /// The entry file extension a successful codegen request writes; `None` writes nothing.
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
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-js.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-wasm-js.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-wasm-wasi.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib.jar"),
        )
    }

    /// The run directory as `compile_wasm` hands it to the compiler: canonical.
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

    #[test]
    fn test_pipeline_runs_wasm_stage_after_successful_klib() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);

        let result = compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
            "fun main() {}",
            out,
            &BTreeMap::new(),
        )
        .expect("pipeline should succeed");

        assert_eq!(result.reports.len(), 2);
        assert_eq!(result.reports[0].phase, CompilerPhase::Klib);
        assert_eq!(exit_codes(&result.reports[0]), [("main", 0)]);
        assert_eq!(result.reports[1].phase, CompilerPhase::WasmJs);

        let out_dir = expected_output_dir(out);
        let main_kt = out_dir.join("sources/main/main.kt");
        assert_eq!(
            result.snippet_map,
            SnippetMap::from_iter([(main_kt.clone(), "main.kt".to_string(), 0)])
        );
        let klib_dir = expected_klib_dir(out);
        let main_klib_file = klib_dir.join("main.klib");
        let wasm_dir = out_dir.join("build/wasm");
        let expected_phase2_libraries = env
            .wasm_js_stdlib_file()
            .unwrap()
            .to_string_lossy()
            .to_string();

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);

        assert_eq!(requests[0].compiler_target, CompilerTarget::WasmJs);
        assert_eq!(
            requests[0].args,
            vec![
                main_kt.to_string_lossy().to_string(),
                "-Xir-produce-klib-file".to_string(),
                "-Xwasm-target=wasm-js".to_string(),
                "-libraries".to_string(),
                "/kotlinc/lib/kotlin-stdlib-wasm-js.klib".to_string(),
                "-ir-output-dir".to_string(),
                klib_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
            ]
        );

        assert_eq!(requests[1].compiler_target, CompilerTarget::WasmJs);
        assert_eq!(
            requests[1].args,
            vec![
                "-Xir-produce-js".to_string(),
                format!("-Xinclude={}", main_klib_file.to_string_lossy()),
                "-Xwasm-target=wasm-js".to_string(),
                "-libraries".to_string(),
                expected_phase2_libraries,
                "-ir-output-dir".to_string(),
                wasm_dir.to_string_lossy().to_string(),
                "-ir-output-name".to_string(),
                "main".to_string(),
            ]
        );

        assert_eq!(fs::read_to_string(&main_kt).unwrap(), "fun main() {}");
        assert_eq!(
            result.output,
            Some(OutputProgram::Js(JsOutput {
                entry: wasm_dir.join("main.mjs")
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
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);

        compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
            "fun main() {}",
            &out,
            &BTreeMap::new(),
        )
        .expect("pipeline should succeed");

        let canonical_klib_dir = fs::canonicalize(dir.path().join("output/build/klib"))
            .expect("canonical klib directory");
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].args[6],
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
        custom_args.insert(CompilerPhase::WasmJs, vec!["-Xjs-strict".to_string()]);

        let result = compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
            "fun main() {}",
            out,
            &custom_args,
        )
        .expect("pipeline should succeed");

        assert_eq!(exit_codes(&result.reports[0]), [("main", 0)]);

        let out_dir = expected_output_dir(out);
        let main_kt = out_dir.join("sources/main/main.kt");
        let klib_dir = expected_klib_dir(out);
        let main_klib_file = klib_dir.join("main.klib");
        let wasm_dir = out_dir.join("build/wasm");
        let expected_phase2_libraries = env
            .wasm_js_stdlib_file()
            .unwrap()
            .to_string_lossy()
            .to_string();

        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].args,
            vec![
                main_kt.to_string_lossy().to_string(),
                "-Xir-produce-klib-file".to_string(),
                "-Xwasm-target=wasm-js".to_string(),
                "-libraries".to_string(),
                "/kotlinc/lib/kotlin-stdlib-wasm-js.klib".to_string(),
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
                "-Xwasm-target=wasm-js".to_string(),
                "-libraries".to_string(),
                expected_phase2_libraries,
                "-ir-output-dir".to_string(),
                wasm_dir.to_string_lossy().to_string(),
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

        compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
            code,
            out,
            &BTreeMap::new(),
        )
        .expect("pipeline should succeed");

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
                "-Xwasm-target=wasm-js".to_string(),
                "-libraries".to_string(),
                "/kotlinc/lib/kotlin-stdlib-wasm-js.klib".to_string(),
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
        compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
            code,
            out,
            &BTreeMap::new(),
        )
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
                env.wasm_js_stdlib_file().unwrap().clone(),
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
        compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
            code,
            out,
            &BTreeMap::new(),
        )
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
        assert_eq!(
            libraries_of(0),
            vec![env.wasm_js_stdlib_file().unwrap().clone()]
        );
        // …and a dependent module also links its dependency's klib.
        assert_eq!(
            libraries_of(1),
            vec![
                env.wasm_js_stdlib_file().unwrap().clone(),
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
        let result = compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
            code,
            out,
            &BTreeMap::new(),
        )
        .expect("pipeline itself should not fail");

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
    fn test_pipeline_links_wasi_stdlib_for_wasi_target() {
        let dir = tempdir().expect("tempdir");
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[0, 0]);

        compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmWasi,
            "fun main() {}",
            dir.path(),
            &BTreeMap::new(),
        )
        .expect("pipeline should succeed");

        let requests = executor.requests.lock().unwrap();
        let wasi_stdlib = env
            .wasm_wasi_stdlib_file()
            .unwrap()
            .to_string_lossy()
            .to_string();
        for request in requests.iter() {
            let libraries_idx = request
                .args
                .iter()
                .position(|arg| arg == "-libraries")
                .expect("-libraries flag should be present");
            assert_eq!(request.args[libraries_idx + 1], wasi_stdlib);
        }
        assert!(
            requests[1]
                .args
                .contains(&"-Xwasm-target=wasm-wasi".to_string())
        );
    }

    #[test]
    fn test_pipeline_outputs_the_wasm_entry_per_target() {
        for (target, ext, entry) in [
            (WasmTarget::WasmJs, "mjs", "main.mjs"),
            (WasmTarget::WasmWasi, "js", "main.js"),
        ] {
            let dir = tempdir().expect("tempdir");
            let env = test_compiler_env();
            let mut executor = FakeExecutor::writing(Some(ext));
            let phase2 = target.phase2();

            let result = compile_wasm(
                &mut executor,
                &env,
                target,
                "fun main() {}",
                dir.path(),
                &BTreeMap::new(),
            )
            .expect("pipeline should succeed");

            let out_dir = expected_output_dir(dir.path());
            assert_eq!(result.reports[0].phase, CompilerPhase::Klib);
            assert_eq!(result.reports[1].phase, phase2);
            assert_eq!(
                result.output,
                Some(OutputProgram::Js(JsOutput {
                    entry: out_dir.join("build/wasm").join(entry)
                }))
            );
        }
    }

    #[test]
    fn test_pipeline_errors_when_the_compiler_writes_no_entry_file() {
        let dir = tempdir().expect("tempdir");
        let mut executor = FakeExecutor::writing(None);

        let error = compile_wasm(
            &mut executor,
            &test_compiler_env(),
            WasmTarget::WasmJs,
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
    fn test_pipeline_errors_when_the_compiler_lacks_the_target_stdlib() {
        let dist = tempdir().expect("tempdir");
        let lib = dist.path().join("lib");
        fs::create_dir_all(&lib).expect("create lib");
        fs::write(lib.join("kotlin-compiler.jar"), "").expect("write jar");
        fs::write(lib.join("kotlin-stdlib-js.klib"), "").expect("write js stdlib");
        let env = CompilerEnvironment::from_dist(dist.path().to_path_buf()).expect("pre-2.4 dist");

        for (target, message) in [
            (WasmTarget::WasmJs, "wasm-js target needs Kotlin 2.4.0"),
            (WasmTarget::WasmWasi, "wasm-wasi target needs Kotlin 2.4.20"),
        ] {
            let out = tempdir().expect("tempdir");
            let mut executor = FakeExecutor::new(&[]);

            let error = compile_wasm(
                &mut executor,
                &env,
                target,
                "fun main() {}",
                out.path(),
                &BTreeMap::new(),
            )
            .expect_err("missing stdlib must fail the pipeline");

            assert!(error.to_string().contains(message), "{error}");
            assert!(executor.requests.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn test_pipeline_rejects_a_compiler_below_the_supported_range() {
        let dir = tempdir().expect("tempdir");
        let env = test_compiler_env().with_build_version("2.3.21-release-298");
        let mut executor = FakeExecutor::new(&[]);

        let error = compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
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
    fn wasm_pipeline_lists_the_wasm_stages_in_execution_order() {
        assert_eq!(
            wasm_pipeline(&WasmTarget::WasmJs),
            &[CompilerPhase::Klib, CompilerPhase::WasmJs]
        );
        assert_eq!(
            wasm_pipeline(&WasmTarget::WasmWasi),
            &[CompilerPhase::Klib, CompilerPhase::WasmWasi]
        );
    }

    #[test]
    fn wasm_entry_file_prefers_mjs_over_js() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("main.js"), "").expect("js");
        fs::write(dir.path().join("main.mjs"), "").expect("mjs");

        assert_eq!(
            wasm_entry_file(dir.path()).unwrap(),
            dir.path().join("main.mjs")
        );
    }

    #[test]
    fn wasm_entry_file_is_an_error_without_output() {
        let dir = tempdir().expect("tempdir");

        assert!(wasm_entry_file(dir.path()).is_err());
    }

    #[test]
    fn test_pipeline_skips_wasm_stage_after_failed_klib() {
        let dir = tempdir().expect("tempdir");
        let out = dir.path();
        let env = test_compiler_env();
        let mut executor = FakeExecutor::new(&[1]);

        let result = compile_wasm(
            &mut executor,
            &env,
            WasmTarget::WasmJs,
            "fun main( {",
            out,
            &BTreeMap::new(),
        )
        .expect("pipeline itself should not fail");

        assert_eq!(result.reports.len(), 1);
        assert_eq!(result.reports[0].phase, CompilerPhase::Klib);
        assert_eq!(exit_codes(&result.reports[0]), [("main", 1)]);
        assert_eq!(result.output, None);
        let requests = executor.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].compiler_target, CompilerTarget::WasmJs);
    }

    /// Whether `compile_wasm_klibs` passes `-Xir-produce-klib-file` to a compiler of `version`.
    fn passes_klib_flag(version: Option<&str>) -> bool {
        let dir = tempdir().expect("tempdir");
        let saved = save_program(parse_program("fun main() {}").unwrap(), dir.path()).unwrap();
        let version = version.map(|build| KotlinVersion::from_build(build).expect("version"));
        let mut executor = FakeExecutor::new(&[0]);

        compile_wasm_klibs(
            &mut executor,
            &WasmTarget::WasmJs,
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
