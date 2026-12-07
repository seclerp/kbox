use gpui_kit::{AppContext as _, AsyncApp, Context, Task, WeakEntity};
use kbox_core::CompilerTarget;
use kbox_core::compiler_args::CompilerArg;
use kbox_core::compiler_env::CompilerEnvironment;
use kbox_session_runner_client::args_reader::read_compiler_args;
use std::path::PathBuf;

/// The single compiler entity of the UI: the resolved compiler environment and its CLI flags.
pub struct CompilerModel {
    environment: Result<CompilerEnvironment, String>,
    args: Vec<CompilerArg>,
    _args_task: Task<()>,
}

impl CompilerModel {
    pub fn new(kotlinc_sources: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let environment = match kotlinc_sources {
            Some(sources) => {
                CompilerEnvironment::from_sources(sources).map_err(|error| format!("{error:#}"))
            }
            None => Err(
                "Kotlin compiler sources path is not configured (set --kotlinc-sources or KOTLINC_SOURCES)"
                    .to_string(),
            ),
        };

        let args_task = match &environment {
            Ok(env) => Self::load_args(env.jar_files().to_vec(), cx),
            Err(_) => Task::ready(()),
        };

        Self {
            environment,
            args: Vec::new(),
            _args_task: args_task,
        }
    }

    fn load_args(jar_files: Vec<PathBuf>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |entity: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_spawn(async move { read_compiler_args(CompilerTarget::Js, &jar_files) })
                .await;

            match result {
                Ok(args) => {
                    let _ = entity.update(cx, |model, cx| {
                        model.args = args;
                        cx.notify();
                    });
                }
                Err(error) => log::warn!("failed to read compiler args: {error}"),
            }
        })
    }

    /// The resolved environment, or the resolution error message.
    pub fn environment(&self) -> Result<&CompilerEnvironment, &str> {
        self.environment.as_ref().map_err(String::as_str)
    }

    pub fn args(&self) -> &[CompilerArg] {
        &self.args
    }

    /// Replaces the environment, clears the args and reloads them in the background.
    pub fn set_environment(&mut self, environment: CompilerEnvironment, cx: &mut Context<Self>) {
        self.args.clear();
        self._args_task = Self::load_args(environment.jar_files().to_vec(), cx);
        self.environment = Ok(environment);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_args_for_test(&mut self, args: Vec<CompilerArg>, cx: &mut Context<Self>) {
        self.args = args;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn missing_sources_path_exposes_no_environment_and_no_args(cx: &mut TestAppContext) {
        let model = cx.update(|cx| cx.new(|cx| CompilerModel::new(None, cx)));
        cx.run_until_parked();

        model.read_with(cx, |model, _| {
            assert!(model.environment().is_err());
            assert!(model.args().is_empty());
        });
    }

    /// A dist whose only compiler jar is the `@Argument` fixture of `kbox-session-runner-client`.
    fn fake_dist() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        let lib = dir.path().join("dist/lib");
        std::fs::create_dir_all(&lib).expect("lib");
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../kbox-session-runner-client/tests/fixtures/fake-args.jar");
        std::fs::copy(fixture, lib.join("fake-args.jar")).expect("copy fixture jar");
        std::fs::write(lib.join("kotlin-stdlib.klib"), "").expect("stdlib");
        dir
    }

    #[gpui_kit::test]
    fn set_environment_replaces_environment_and_reloads_args(cx: &mut TestAppContext) {
        let dist = fake_dist();
        let environment =
            CompilerEnvironment::from_sources(dist.path().to_path_buf()).expect("fake dist");
        let stale = CompilerArg {
            name: "-stale".to_string(),
            description: String::new(),
            is_obsolete: false,
        };
        let model = cx.update(|cx| cx.new(|cx| CompilerModel::new(None, cx)));

        model.update(cx, |model, cx| {
            model.set_args_for_test(vec![stale], cx);
            model.set_environment(environment, cx);
            assert!(model.args().is_empty(), "old args are dropped right away");
        });
        cx.run_until_parked();

        model.read_with(cx, |model, _| {
            assert!(model.environment().is_ok());
            let names: Vec<&str> = model.args().iter().map(|arg| arg.name.as_str()).collect();
            assert_eq!(names.len(), 14, "{names:?}");
            assert!(names.contains(&"-Xir-per-module"), "{names:?}");
        });
    }

    #[gpui_kit::test]
    fn invalid_sources_path_exposes_error_and_no_args(cx: &mut TestAppContext) {
        let missing = PathBuf::from("/nonexistent/kbox-test-kotlin-sources");
        let model = cx.update(|cx| cx.new(|cx| CompilerModel::new(Some(missing), cx)));
        cx.run_until_parked();

        model.read_with(cx, |model, _| {
            let message = model.environment().expect_err("path is invalid");
            assert!(message.contains("does not exist or is not a directory"));
            assert!(model.args().is_empty());
        });
    }
}
