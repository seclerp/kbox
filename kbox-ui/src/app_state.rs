use gpui_kit::{App, AppContext as _, AsyncApp, Entity, Global, Task};
use kbox_compilers::{
    CompilerStore, GitHubReleases, InstalledCompiler, ReleaseSource, pick_startup_compiler,
};
use kbox_core::paths::compilers_dir;
use kbox_core::{
    CompilerId, CompilerTarget, KotlinVersion, load_selected_compiler_target,
    load_selected_compiler_version,
};
use kbox_program_runner::RunFn;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::model::CompilerModel;
use crate::model::FileSystemModel;
use crate::model::OpenDocumentsModel;
use crate::model::compiler_catalog::{CompilerCatalogModel, display_name};
use crate::model::log::LogModel;
use crate::model::session::SessionModel;

pub struct AppState {
    pub logs: Entity<LogModel>,
    pub file_system: Entity<FileSystemModel>,
    pub open_documents: Entity<OpenDocumentsModel>,
    pub compiler: Entity<CompilerModel>,
    pub catalog: Entity<CompilerCatalogModel>,
    pub session: Entity<SessionModel>,
}

/// Configures compiler discovery, selection persistence and how programs run.
pub struct AppConfig {
    pub kotlinc_sources: Option<PathBuf>,
    pub release_source: Arc<dyn ReleaseSource>,
    pub store: CompilerStore,
    pub persist_selection: bool,
    /// Starts compiled programs; `None` runs them for real with [`kbox_program_runner::run`].
    pub run: Option<RunFn>,
}

impl Global for AppState {}

impl AppState {
    pub fn init(kotlinc_sources: Option<PathBuf>, cx: &mut App) {
        Self::init_with(
            AppConfig {
                kotlinc_sources,
                release_source: Arc::new(GitHubReleases::new()),
                store: CompilerStore::new(compilers_dir()),
                persist_selection: true,
                run: None,
            },
            cx,
        );
    }

    pub fn init_with(config: AppConfig, cx: &mut App) {
        let logs = cx.new(|_| LogModel::new());
        let file_system = cx.new(FileSystemModel::new);
        let open_documents = cx.new(|_| OpenDocumentsModel::new());
        let run = config
            .run
            .clone()
            .unwrap_or_else(|| Arc::new(kbox_program_runner::run));
        let session = cx.new(|_| SessionModel::new(run));
        let local_sources = config.kotlinc_sources.clone();
        let catalog = cx.new(|cx| {
            CompilerCatalogModel::new(
                config.release_source,
                config.store,
                local_sources.clone(),
                cx,
            )
        });
        let compiler = cx.new(|_| CompilerModel::new(config.persist_selection));

        // The saved target, or the default one. Activated before the compiler pick so the
        // first flag load already follows the target. The startup pick is not persisted.
        let saved_target = if config.persist_selection {
            load_selected_compiler_target().ok().flatten()
        } else {
            None
        };
        let target = saved_target.unwrap_or(CompilerTarget::Js);
        compiler.update(cx, |compiler, cx| compiler.activate_target(target, cx));

        let saved = if config.persist_selection {
            load_selected_compiler_version().ok().flatten()
        } else {
            None
        };
        let startup = pick_startup_compiler(
            local_sources.is_some(),
            saved.as_ref(),
            catalog.read(cx).installed(),
        );
        if let Some(id) = startup {
            let catalog_ref = catalog.read(cx);
            match catalog_ref.environment_for(&id) {
                Ok(environment) => {
                    let label = catalog_ref.label_for(&id, &environment);
                    compiler.update(cx, |compiler, cx| {
                        compiler.activate_version(id, label, environment, cx)
                    })
                }
                Err(error) => log::warn!("failed to load startup compiler: {error:#}"),
            }
        }

        cx.set_global(Self {
            logs,
            file_system,
            open_documents,
            compiler,
            catalog,
            session,
        });
    }

    /// Makes a catalog entry the active compiler. On failure the previous selection is kept and an error is reported.
    pub fn select_compiler(id: CompilerId, cx: &mut App) {
        let catalog = Self::global(cx).catalog.clone();
        let compiler = Self::global(cx).compiler.clone();
        match catalog.read(cx).environment_for(&id) {
            Ok(environment) => {
                let label = catalog.read(cx).label_for(&id, &environment);
                compiler.update(cx, |compiler, cx| {
                    compiler.select_version(id, label, environment, cx)
                })
            }
            Err(error) => catalog.update(cx, |catalog, cx| {
                catalog.report_error("Failed to select Kotlin compiler", format!("{error:#}"), cx)
            }),
        }
    }

    /// Makes `target` the active compile target.
    pub fn select_target(target: CompilerTarget, cx: &mut App) {
        Self::global(cx)
            .compiler
            .clone()
            .update(cx, |compiler, cx| compiler.select_target(target, cx));
    }

    /// Deletes an installed release. Deleting the active compiler switches to a fallback.
    pub fn delete_compiler(version: KotlinVersion, cx: &mut App) {
        let catalog = Self::global(cx).catalog.clone();
        let compiler = Self::global(cx).compiler.clone();
        catalog.update(cx, |catalog, cx| catalog.delete(&version, cx));
        let id = CompilerId::Release(version);
        if compiler.read(cx).selected_version() == Some(&id) {
            Self::fall_back_from(&id, cx);
        }
    }

    /// Rescans the installed compilers. When the active compiler's files are gone, switches to a
    /// fallback and reports it.
    pub fn refresh_compilers(cx: &mut App) -> Task<()> {
        let catalog = Self::global(cx).catalog.clone();
        let compiler = Self::global(cx).compiler.clone();
        let rescan = catalog.update(cx, |catalog, cx| catalog.rescan(cx));
        let active = {
            let compiler = compiler.read(cx);
            compiler
                .selected_version()
                .cloned()
                .zip(compiler.environment().ok().cloned())
        };
        cx.spawn(async move |cx: &mut AsyncApp| {
            rescan.await;
            let Some((id, environment)) = active else {
                return;
            };
            let missing = cx
                .background_spawn(async move { environment.missing_file().map(Path::to_path_buf) })
                .await;
            if let Some(missing) = missing {
                cx.update(|cx| Self::report_vanished_compiler(id, &missing, cx));
            }
        })
    }

    fn report_vanished_compiler(id: CompilerId, missing: &Path, cx: &mut App) {
        let catalog = Self::global(cx).catalog.clone();
        let compiler = Self::global(cx).compiler.clone();
        if compiler.read(cx).selected_version() != Some(&id) {
            return;
        }
        let outcome = match Self::fall_back_from(&id, cx) {
            Some(fallback) => format!("Switched to {}.", display_name(&fallback)),
            None => "No compiler is selected.".to_string(),
        };
        catalog.update(cx, |catalog, cx| {
            catalog.report_error(
                format!("{} is no longer on disk", display_name(&id)),
                format!("Missing {}. {outcome}", missing.display()),
                cx,
            )
        });
    }

    /// Activates the startup choice that is not `gone`: local sources, then the newest installed
    /// stable release, otherwise no compiler. The fallback is not persisted.
    fn fall_back_from(gone: &CompilerId, cx: &mut App) -> Option<CompilerId> {
        let catalog = Self::global(cx).catalog.clone();
        let compiler = Self::global(cx).compiler.clone();
        let (pick, resolved) = {
            let catalog = catalog.read(cx);
            let local = catalog.local_sources().is_some() && *gone != CompilerId::Local;
            let installed: Vec<InstalledCompiler> = catalog
                .installed()
                .iter()
                .filter(|c| !matches!(gone, CompilerId::Release(version) if *version == c.version))
                .cloned()
                .collect();
            let pick = pick_startup_compiler(local, None, &installed);
            let resolved = pick.as_ref().map(|id| {
                catalog
                    .environment_for(id)
                    .map(|environment| (catalog.label_for(id, &environment), environment))
            });
            (pick, resolved)
        };

        match (pick, resolved) {
            (Some(id), Some(Ok((label, environment)))) => {
                compiler.update(cx, |compiler, cx| {
                    compiler.activate_version(id.clone(), label, environment, cx)
                });
                Some(id)
            }
            (Some(id), Some(Err(error))) => {
                compiler.update(cx, |compiler, cx| compiler.clear_version(cx));
                catalog.update(cx, |catalog, cx| {
                    catalog.report_error(
                        format!("Failed to switch to {}", display_name(&id)),
                        format!("{error:#}"),
                        cx,
                    )
                });
                None
            }
            _ => {
                compiler.update(cx, |compiler, cx| compiler.clear_version(cx));
                None
            }
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::TestAppContext;
    use kbox_core::{CompilerId, CompilerTarget, KotlinVersion};
    use tempfile::TempDir;

    use super::AppState;
    use crate::model::compiler_catalog::CompilerCatalogEvent;
    use crate::test_support::{init_app_state_in, install_fake_release};

    fn release(version: &str) -> CompilerId {
        CompilerId::Release(KotlinVersion::parse(version).expect("valid version"))
    }

    fn selected(cx: &mut TestAppContext) -> Option<CompilerId> {
        cx.update(|cx| {
            AppState::global(cx)
                .compiler
                .read(cx)
                .selected_version()
                .cloned()
        })
    }

    /// Records the titles of catalog errors through a self-subscription; cross-entity ones never deliver in tests.
    fn record_errors(cx: &mut TestAppContext) -> Rc<RefCell<Vec<String>>> {
        let errors = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let catalog = AppState::global(cx).catalog.clone();
            catalog.update(cx, |_, cx| {
                let errors = errors.clone();
                cx.subscribe(&catalog, move |_, _, event: &CompilerCatalogEvent, _| {
                    if let CompilerCatalogEvent::Error { title, .. } = event {
                        errors.borrow_mut().push(title.to_string());
                    }
                })
                .detach();
            });
        });
        errors
    }

    #[gpui_kit::test]
    fn startup_picks_the_newest_installed_stable_release(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.1.0");
        install_fake_release(store.path(), "2.2.0");
        install_fake_release(store.path(), "2.3.0-RC");

        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();

        assert_eq!(selected(cx), Some(release("2.2.0")));
        let label = cx.update(|cx| AppState::global(cx).compiler.read(cx).active_label());
        assert_eq!(label.as_deref(), Some("Kotlin 2.2.0 (release:2.2.0)"));
    }

    #[gpui_kit::test]
    fn startup_without_installed_compilers_selects_nothing(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");

        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();

        assert_eq!(selected(cx), None);
        cx.update(|cx| {
            let compiler = AppState::global(cx).compiler.read(cx);
            assert!(compiler.environment().is_err());
            assert_eq!(compiler.active_label(), None);
        });
    }

    #[gpui_kit::test]
    fn startup_selects_the_js_target_by_default(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");

        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();

        let target = cx.update(|cx| {
            AppState::global(cx)
                .compiler
                .read(cx)
                .selected_target()
                .copied()
        });
        assert_eq!(target, Some(CompilerTarget::Js));
    }

    #[gpui_kit::test]
    fn select_compiler_switches_to_another_installed_release(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        let older = install_fake_release(store.path(), "2.1.0");
        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();

        cx.update(|cx| AppState::select_compiler(release("2.1.0"), cx));
        cx.run_until_parked();

        assert_eq!(selected(cx), Some(release("2.1.0")));
        cx.update(|cx| {
            let compiler = AppState::global(cx).compiler.read(cx);
            let environment = compiler.environment().expect("resolved environment");
            assert!(environment.jar_files()[0].starts_with(&older));
            assert_eq!(
                compiler.active_label().as_deref(),
                Some("Kotlin 2.1.0 (release:2.1.0)")
            );
        });
    }

    #[gpui_kit::test]
    fn select_compiler_with_broken_files_keeps_the_previous_selection(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        let broken = store.path().join("release-2.1.0");
        std::fs::create_dir_all(&broken).expect("create broken release");
        std::fs::write(broken.join("kbox.json"), "{}").expect("write marker");
        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();
        let errors = record_errors(cx);

        cx.update(|cx| AppState::select_compiler(release("2.1.0"), cx));
        cx.run_until_parked();

        assert_eq!(selected(cx), Some(release("2.2.0")));
        assert_eq!(*errors.borrow(), vec!["Failed to select Kotlin compiler"]);
    }

    /// Kotlin sources whose `dist/lib` resolves.
    fn fake_sources(root: &std::path::Path) -> std::path::PathBuf {
        let lib = root.join("dist/lib");
        std::fs::create_dir_all(&lib).expect("create lib");
        std::fs::write(lib.join("kotlin-compiler.jar"), "").expect("write jar");
        std::fs::write(lib.join("kotlin-stdlib.klib"), "").expect("write stdlib");
        root.to_path_buf()
    }

    fn refresh(cx: &mut TestAppContext) {
        let refreshing = cx.update(AppState::refresh_compilers);
        cx.run_until_parked();
        drop(refreshing);
    }

    #[gpui_kit::test]
    fn deleting_the_active_release_falls_back_to_the_newest_stable_one(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        install_fake_release(store.path(), "2.1.0");
        install_fake_release(store.path(), "2.3.0-RC");
        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();
        let errors = record_errors(cx);

        cx.update(|cx| AppState::delete_compiler(version("2.2.0"), cx));
        assert_eq!(selected(cx), Some(release("2.1.0")));
        cx.run_until_parked();

        assert!(!store.path().join("release-2.2.0").exists());
        assert!(errors.borrow().is_empty(), "{:?}", errors.borrow());
    }

    #[gpui_kit::test]
    fn deleting_the_active_release_prefers_local_sources(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");
        let sources = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        install_fake_release(store.path(), "2.1.0");
        let sources = fake_sources(sources.path());
        cx.update(|cx| init_app_state_in(Some(sources), store.path().to_path_buf(), cx));
        cx.run_until_parked();
        cx.update(|cx| AppState::select_compiler(release("2.2.0"), cx));

        cx.update(|cx| AppState::delete_compiler(version("2.2.0"), cx));
        cx.run_until_parked();

        assert_eq!(selected(cx), Some(CompilerId::Local));
    }

    #[gpui_kit::test]
    fn deleting_the_last_release_leaves_no_compiler(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();

        cx.update(|cx| AppState::delete_compiler(version("2.2.0"), cx));
        cx.run_until_parked();

        assert_eq!(selected(cx), None);
        cx.update(|cx| {
            let compiler = AppState::global(cx).compiler.read(cx);
            assert!(compiler.environment().is_err());
            assert_eq!(compiler.active_label(), None);
        });
    }

    #[gpui_kit::test]
    fn deleting_another_release_keeps_the_selection(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        install_fake_release(store.path(), "2.1.0");
        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();

        cx.update(|cx| AppState::delete_compiler(version("2.1.0"), cx));
        cx.run_until_parked();

        assert_eq!(selected(cx), Some(release("2.2.0")));
        assert!(!store.path().join("release-2.1.0").exists());
    }

    #[gpui_kit::test]
    fn refresh_falls_back_and_reports_an_active_release_removed_outside_kbox(
        cx: &mut TestAppContext,
    ) {
        let store = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        install_fake_release(store.path(), "2.1.0");
        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();
        let errors = record_errors(cx);

        std::fs::remove_dir_all(store.path().join("release-2.2.0")).expect("remove outside kbox");
        refresh(cx);

        assert_eq!(selected(cx), Some(release("2.1.0")));
        assert_eq!(*errors.borrow(), vec!["Kotlin 2.2.0 is no longer on disk"]);
        let installed: Vec<String> = cx.update(|cx| {
            let catalog = AppState::global(cx).catalog.read(cx);
            catalog
                .installed()
                .iter()
                .map(|c| c.version.to_string())
                .collect()
        });
        assert_eq!(installed, vec!["2.1.0"]);
    }

    #[gpui_kit::test]
    fn refresh_leaves_an_intact_compiler_alone(cx: &mut TestAppContext) {
        let store = TempDir::new().expect("tempdir");
        install_fake_release(store.path(), "2.2.0");
        install_fake_release(store.path(), "2.1.0");
        cx.update(|cx| init_app_state_in(None, store.path().to_path_buf(), cx));
        cx.run_until_parked();
        let errors = record_errors(cx);

        std::fs::remove_dir_all(store.path().join("release-2.1.0")).expect("remove outside kbox");
        refresh(cx);

        assert_eq!(selected(cx), Some(release("2.2.0")));
        assert!(errors.borrow().is_empty(), "{:?}", errors.borrow());
    }

    fn version(text: &str) -> KotlinVersion {
        KotlinVersion::parse(text).expect("valid version")
    }
}
