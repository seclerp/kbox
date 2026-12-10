use gpui_kit::{App, AppContext as _, Entity, Global};
use kbox_compilers::{CompilerStore, GitHubReleases, ReleaseSource, pick_startup_compiler};
use kbox_core::paths::compilers_dir;
use kbox_core::{CompilerId, load_selected_compiler};
use std::path::PathBuf;
use std::sync::Arc;

use crate::model::CompilerModel;
use crate::model::FileSystemModel;
use crate::model::OpenDocumentsModel;
use crate::model::compiler_catalog::CompilerCatalogModel;
use crate::model::log::LogModel;

pub struct AppState {
    pub logs: Entity<LogModel>,
    pub file_system: Entity<FileSystemModel>,
    pub open_documents: Entity<OpenDocumentsModel>,
    pub compiler: Entity<CompilerModel>,
    pub catalog: Entity<CompilerCatalogModel>,
}

/// Where the compiler catalog gets its releases and stores downloads, and whether selections persist.
pub struct AppConfig {
    pub kotlinc_sources: Option<PathBuf>,
    pub release_source: Arc<dyn ReleaseSource>,
    pub store: CompilerStore,
    pub persist_selection: bool,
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
            },
            cx,
        );
    }

    pub fn init_with(config: AppConfig, cx: &mut App) {
        let logs = cx.new(|_| LogModel::new());
        let file_system = cx.new(FileSystemModel::new);
        let open_documents = cx.new(|_| OpenDocumentsModel::new());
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

        let saved = if config.persist_selection {
            load_selected_compiler().ok().flatten()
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
                        compiler.activate(id, label, environment, cx)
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
                    compiler.select(id, label, environment, cx)
                })
            }
            Err(error) => catalog.update(cx, |catalog, cx| {
                catalog.report_error("Failed to select Kotlin compiler", format!("{error:#}"), cx)
            }),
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
    use kbox_core::{CompilerId, KotlinVersion};
    use tempfile::TempDir;

    use super::AppState;
    use crate::model::compiler_catalog::CompilerCatalogEvent;
    use crate::test_support::{init_app_state_in, install_fake_release};

    fn release(version: &str) -> CompilerId {
        CompilerId::Release(KotlinVersion::parse(version).expect("valid version"))
    }

    fn selected(cx: &mut TestAppContext) -> Option<CompilerId> {
        cx.update(|cx| AppState::global(cx).compiler.read(cx).selected().cloned())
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
}
