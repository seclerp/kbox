use gpui_kit::{AppContext as _, AsyncApp, Context, Task, WeakEntity};
use kbox_core::CompilerArg;
use kbox_core::CompilerEnvironment;
use kbox_core::CompilerId;
use kbox_core::CompilerTarget;
use kbox_core::save_selected_compiler_target;
use kbox_core::save_selected_compiler_version;
use kbox_session_runner_client::args_reader::read_compiler_args;
use std::path::PathBuf;

const NO_COMPILER_VERSION_MESSAGE: &str = "No Kotlin compiler version is selected. Pick or download one from the compiler selector in the toolbar.";

/// The single compiler entity of the UI: the selected compiler, its resolved environment and its CLI flags.
pub struct CompilerModel {
    persist_selection: bool,
    selected_version: Option<CompilerId>,
    selected_target: Option<CompilerTarget>,
    label: Option<String>,
    environment: Result<CompilerEnvironment, String>,
    args: Vec<CompilerArg>,
    _args_task: Task<()>,
}

impl CompilerModel {
    /// `persist_selection` controls whether manual selections are written to the selection file.
    pub fn new(persist_version_selection: bool) -> Self {
        Self {
            persist_selection: persist_version_selection,
            selected_version: None,
            selected_target: None,
            label: None,
            environment: Err(NO_COMPILER_VERSION_MESSAGE.to_string()),
            args: Vec::new(),
            _args_task: Task::ready(()),
        }
    }

    /// Reads the flags of `target`'s compiler arguments class, e.g. `K2JSCompilerArguments`.
    fn load_args(
        jar_files: Vec<PathBuf>,
        target: CompilerTarget,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |entity: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_spawn(async move { read_compiler_args(target, &jar_files) })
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

    pub fn selected_version(&self) -> Option<&CompilerId> {
        self.selected_version.as_ref()
    }

    pub fn selected_target(&self) -> Option<&CompilerTarget> {
        self.selected_target.as_ref()
    }

    /// Description of the selected compiler for the compile log, e.g. `Kotlin 2.2.0 (release:2.2.0)`.
    pub fn active_label(&self) -> Option<String> {
        self.label.clone()
    }

    /// Makes `id` the active compiler version without persisting it. Used for the startup pick.
    pub fn activate_version(
        &mut self,
        id: CompilerId,
        label: String,
        environment: CompilerEnvironment,
        cx: &mut Context<Self>,
    ) {
        self.selected_version = Some(id);
        self.label = Some(label);
        self.set_environment(environment, cx);
    }

    /// Makes `id` the active compiler version and remembers it for the next start.
    pub fn select_version(
        &mut self,
        id: CompilerId,
        label: String,
        environment: CompilerEnvironment,
        cx: &mut Context<Self>,
    ) {
        if self.persist_selection
            && let Err(error) = save_selected_compiler_version(&id)
        {
            log::warn!("failed to save selected compiler version: {error}");
        }
        self.activate_version(id, label, environment, cx);
    }

    /// Leaves no compiler selected; compiling then asks to pick or download one.
    pub fn clear_version(&mut self, cx: &mut Context<Self>) {
        self.selected_version = None;
        self.label = None;
        self.environment = Err(NO_COMPILER_VERSION_MESSAGE.to_string());
        self.args.clear();
        self._args_task = Task::ready(());
        cx.notify();
    }

    /// Makes `target` the active target without persisting it. Used for the startup pick.
    ///
    /// Switching targets also reloads the flag suggestions, which follow the target's
    /// compiler arguments class.
    pub fn activate_target(&mut self, target: CompilerTarget, cx: &mut Context<Self>) {
        let changed = self.selected_target != Some(target);
        self.selected_target = Some(target);
        if changed && let Ok(environment) = self.environment.as_ref().cloned() {
            self.set_environment(environment, cx);
        }
        cx.notify();
    }

    /// Makes `target` the active target and remembers it for the next start.
    pub fn select_target(&mut self, target: CompilerTarget, cx: &mut Context<Self>) {
        if self.persist_selection
            && let Err(error) = save_selected_compiler_target(&target)
        {
            log::warn!("failed to save selected compiler target: {error}");
        }
        self.activate_target(target, cx);
    }

    /// Replaces the environment, clears the args and reloads them in the background.
    pub fn set_environment(&mut self, environment: CompilerEnvironment, cx: &mut Context<Self>) {
        self.args.clear();
        let target = self.selected_target.unwrap_or(CompilerTarget::Js);
        self._args_task = Self::load_args(environment.jar_files().to_vec(), target, cx);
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
        let model = cx.update(|cx| cx.new(|_| CompilerModel::new(false)));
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
        let model = cx.update(|cx| cx.new(|_| CompilerModel::new(false)));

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
    fn select_sets_selected_compiler_and_reloads_args(cx: &mut TestAppContext) {
        let dist = fake_dist();
        let environment =
            CompilerEnvironment::from_sources(dist.path().to_path_buf()).expect("fake dist");
        let model = cx.update(|cx| cx.new(|_| CompilerModel::new(false)));

        model.update(cx, |model, cx| {
            model.select_version(
                CompilerId::Local,
                "local Kotlin sources".to_string(),
                environment,
                cx,
            )
        });
        cx.run_until_parked();

        model.read_with(cx, |model, _| {
            assert_eq!(model.selected_version(), Some(&CompilerId::Local));
            assert!(model.environment().is_ok());
            assert_eq!(model.args().len(), 14);
        });
    }

    /// The only test that sets `KBOX_SELECTED_COMPILER_FILE`; nothing else in the crate reads it.
    #[gpui_kit::test]
    fn select_persists_the_selection_but_activate_does_not(cx: &mut TestAppContext) {
        let dist = fake_dist();
        let environment =
            || CompilerEnvironment::from_sources(dist.path().to_path_buf()).expect("fake dist");
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("selected-compiler");
        unsafe {
            std::env::set_var(kbox_core::env::KBOX_SELECTED_COMPILER_VERSION_FILE, &file);
        }
        let persisting = cx.update(|cx| cx.new(|_| CompilerModel::new(true)));
        let transient = cx.update(|cx| cx.new(|_| CompilerModel::new(false)));

        persisting.update(cx, |model, cx| {
            model.activate_version(CompilerId::Local, "local".to_string(), environment(), cx)
        });
        let saved_after_activate = file.exists();
        transient.update(cx, |model, cx| {
            model.select_version(CompilerId::Local, "local".to_string(), environment(), cx)
        });
        let saved_without_persistence = file.exists();
        persisting.update(cx, |model, cx| {
            model.select_version(CompilerId::Local, "local".to_string(), environment(), cx)
        });
        let saved = std::fs::read_to_string(&file);
        unsafe {
            std::env::remove_var(kbox_core::env::KBOX_SELECTED_COMPILER_VERSION_FILE);
        }
        cx.run_until_parked();

        assert!(!saved_after_activate, "the startup pick is not persisted");
        assert!(!saved_without_persistence, "persistence is off");
        assert_eq!(saved.expect("selection saved"), "local");
    }

    /// The only test that sets `KBOX_SELECTED_COMPILER_TARGET_FILE`; nothing else in the crate reads it.
    #[gpui_kit::test]
    fn select_target_persists_the_target_but_activate_does_not(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("selected-target");
        unsafe {
            std::env::set_var(kbox_core::env::KBOX_SELECTED_COMPILER_TARGET_FILE, &file);
        }
        let persisting = cx.update(|cx| cx.new(|_| CompilerModel::new(true)));
        let transient = cx.update(|cx| cx.new(|_| CompilerModel::new(false)));

        persisting.update(cx, |model, cx| {
            model.activate_target(CompilerTarget::Js, cx)
        });
        let saved_after_activate = file.exists();
        transient.update(cx, |model, cx| model.select_target(CompilerTarget::Js, cx));
        let saved_without_persistence = file.exists();
        persisting.update(cx, |model, cx| model.select_target(CompilerTarget::Js, cx));
        let saved = std::fs::read_to_string(&file);
        unsafe {
            std::env::remove_var(kbox_core::env::KBOX_SELECTED_COMPILER_TARGET_FILE);
        }
        cx.run_until_parked();

        assert!(!saved_after_activate, "the startup pick is not persisted");
        assert!(!saved_without_persistence, "persistence is off");
        assert_eq!(saved.expect("selection saved"), "js");
        persisting.read_with(cx, |model, _| {
            assert_eq!(model.selected_target(), Some(&CompilerTarget::Js));
        });
    }
}
