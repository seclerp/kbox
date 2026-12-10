use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::anyhow;
use gpui_kit::{AppContext as _, AsyncApp, Context, EventEmitter, SharedString, Task, WeakEntity};
use kbox_compilers::{
    CompilerStore, CompilersError, DownloadProgress, InstalledCompiler, ReleaseSource,
    RemoteRelease, install_release,
};
use kbox_core::compiler_env::CompilerEnvironment;
use kbox_core::{CompilerId, KotlinVersion};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryStatus {
    Installed,
    NotInstalled,
    Downloading(DownloadProgress),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub id: CompilerId,
    pub label: SharedString,
    pub prerelease: bool,
    pub status: EntryStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompilerCatalogEvent {
    Error {
        title: SharedString,
        message: SharedString,
    },
    Installed(KotlinVersion),
}

/// A running download. Dropping it cancels the UI side; the cancel flag stops the worker thread.
struct ActiveDownload {
    cancel: Arc<AtomicBool>,
    progress: DownloadProgress,
    _progress_task: Task<()>,
    _install_task: Task<()>,
}

/// Lists local, installed and remote compilers and runs their downloads in parallel.
pub struct CompilerCatalogModel {
    source: Arc<dyn ReleaseSource>,
    store: CompilerStore,
    local_sources: Option<PathBuf>,
    remote: Vec<RemoteRelease>,
    installed: Vec<InstalledCompiler>,
    /// Bumped on every local change of `installed`, so an older rescan cannot undo it.
    installed_generation: u64,
    downloads: HashMap<KotlinVersion, ActiveDownload>,
    removals: HashMap<KotlinVersion, Task<()>>,
    _load_task: Task<()>,
}

impl EventEmitter<CompilerCatalogEvent> for CompilerCatalogModel {}

impl CompilerCatalogModel {
    pub fn new(
        source: Arc<dyn ReleaseSource>,
        store: CompilerStore,
        local_sources: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        store.clean_partials();
        let installed = match store.installed() {
            Ok(installed) => installed,
            Err(error) => {
                log::warn!("failed to scan installed compilers: {error}");
                Vec::new()
            }
        };
        let cached = store.cached_releases().unwrap_or_default();
        let load_task = Self::load_releases(source.clone(), store.clone(), cx);

        Self {
            source,
            store,
            local_sources,
            remote: cached,
            installed,
            installed_generation: 0,
            downloads: HashMap::new(),
            removals: HashMap::new(),
            _load_task: load_task,
        }
    }

    /// Fetches the release list off the UI thread. On failure the cached list stays in use.
    fn load_releases(
        source: Arc<dyn ReleaseSource>,
        store: CompilerStore,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_spawn(async move {
                    let result = source.list_releases();
                    if let Ok(releases) = &result {
                        let _ = store.cache_releases(releases);
                    }
                    result
                })
                .await;

            let _ = this.update(cx, |model, cx| {
                match result {
                    Ok(releases) => model.remote = releases,
                    Err(error) => cx.emit(CompilerCatalogEvent::Error {
                        title: "Failed to load Kotlin releases".into(),
                        message: error.to_string().into(),
                    }),
                }
                cx.notify();
            });
        })
    }

    /// Local sources first, then installed and then other Kotlin 2.0+ versions, each newest first.
    ///
    /// A downloading version stays with the not installed ones until it is installed.
    pub fn entries(&self) -> Vec<CatalogEntry> {
        let mut entries = Vec::new();
        if self.local_sources.is_some() {
            entries.push(CatalogEntry {
                id: CompilerId::Local,
                label: display_name(&CompilerId::Local),
                prerelease: false,
                status: EntryStatus::Installed,
            });
        }

        let mut versions: Vec<(KotlinVersion, bool)> = self
            .remote
            .iter()
            .map(|release| (release.version.clone(), release.prerelease))
            .collect();
        for installed in &self.installed {
            if !versions
                .iter()
                .any(|(version, _)| version == &installed.version)
            {
                versions.push((installed.version.clone(), installed.version.is_prerelease()));
            }
        }
        versions.retain(|(version, _)| version.is_supported());
        versions.sort_by(|a, b| b.0.cmp(&a.0));

        let mut releases: Vec<CatalogEntry> = versions
            .into_iter()
            .map(|(version, prerelease)| {
                let status = match self.downloads.get(&version) {
                    Some(download) => EntryStatus::Downloading(download.progress),
                    None if self.is_installed(&version) => EntryStatus::Installed,
                    None => EntryStatus::NotInstalled,
                };
                let id = CompilerId::Release(version);
                CatalogEntry {
                    label: display_name(&id),
                    id,
                    prerelease,
                    status,
                }
            })
            .collect();
        // The sort is stable, so both groups stay newest first.
        releases.sort_by_key(|entry| entry.status != EntryStatus::Installed);
        entries.extend(releases);
        entries
    }

    fn is_installed(&self, version: &KotlinVersion) -> bool {
        self.installed.iter().any(|c| &c.version == version)
    }

    pub fn local_sources(&self) -> Option<&Path> {
        self.local_sources.as_deref()
    }

    pub fn installed(&self) -> &[InstalledCompiler] {
        &self.installed
    }

    pub fn start_download(&mut self, version: KotlinVersion, cx: &mut Context<Self>) {
        if self.downloads.contains_key(&version)
            || self.removals.contains_key(&version)
            || self.is_installed(&version)
        {
            return;
        }
        let Some(release) = self.remote.iter().find(|r| r.version == version).cloned() else {
            cx.emit(CompilerCatalogEvent::Error {
                title: format!("Failed to download Kotlin {version}").into(),
                message: "the version is not in the release list".into(),
            });
            return;
        };

        // The listed size makes the bar determinate before the server answers.
        let initial_progress = DownloadProgress {
            downloaded: 0,
            total: release.size,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (progress_tx, progress_rx) = async_channel::unbounded::<DownloadProgress>();
        let source = self.source.clone();
        let store = self.store.clone();
        let worker_cancel = cancel.clone();

        let progress_version = version.clone();
        let progress_token = cancel.clone();
        let progress_task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            while let Ok(progress) = progress_rx.recv().await {
                let _ = this.update(cx, |model, cx| {
                    model.apply_progress(&progress_version, &progress_token, progress, cx);
                });
            }
        });

        let install_version = version.clone();
        let install_token = cancel.clone();
        let install_task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_spawn(async move {
                    let mut on_progress = |progress: DownloadProgress| {
                        let _ = progress_tx.try_send(progress);
                    };
                    install_release(
                        source.as_ref(),
                        &store,
                        &release,
                        &mut on_progress,
                        &worker_cancel,
                    )
                })
                .await;

            let _ = this.update(cx, |model, cx| {
                model.finish_download(&install_version, &install_token, result, cx);
            });
        });

        self.downloads.insert(
            version,
            ActiveDownload {
                cancel,
                progress: initial_progress,
                _progress_task: progress_task,
                _install_task: install_task,
            },
        );
        cx.notify();
    }

    /// Stops the download, drops its tasks and lets the worker remove the partial files.
    pub fn cancel_download(&mut self, version: &KotlinVersion, cx: &mut Context<Self>) {
        if let Some(download) = self.downloads.remove(version) {
            download.cancel.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    /// Only the download that owns `token` may update the entry, so a cancelled worker
    /// cannot touch a newer download of the same version.
    fn is_current(&self, version: &KotlinVersion, token: &Arc<AtomicBool>) -> bool {
        self.downloads
            .get(version)
            .is_some_and(|download| Arc::ptr_eq(&download.cancel, token))
    }

    fn apply_progress(
        &mut self,
        version: &KotlinVersion,
        token: &Arc<AtomicBool>,
        progress: DownloadProgress,
        cx: &mut Context<Self>,
    ) {
        if !self.is_current(version, token) {
            return;
        }
        if let Some(download) = self.downloads.get_mut(version) {
            download.progress = progress;
            cx.notify();
        }
    }

    fn finish_download(
        &mut self,
        version: &KotlinVersion,
        token: &Arc<AtomicBool>,
        result: Result<InstalledCompiler, CompilersError>,
        cx: &mut Context<Self>,
    ) {
        if !self.is_current(version, token) {
            return;
        }
        self.downloads.remove(version);
        match result {
            Ok(installed) => {
                self.installed.retain(|c| c.version != installed.version);
                self.installed.push(installed);
                self.installed_generation += 1;
                cx.emit(CompilerCatalogEvent::Installed(version.clone()));
            }
            Err(error) if error.is_cancelled() => {}
            Err(error) => cx.emit(CompilerCatalogEvent::Error {
                title: format!("Failed to install Kotlin {version}").into(),
                message: error.to_string().into(),
            }),
        }
        cx.notify();
    }

    /// Uninstalls a release: it leaves the installed list at once, and its files are removed in
    /// the background. Releases that are not installed or still downloading are left alone.
    pub fn delete(&mut self, version: &KotlinVersion, cx: &mut Context<Self>) {
        if !self.is_installed(version)
            || self.downloads.contains_key(version)
            || self.removals.contains_key(version)
        {
            return;
        }
        self.installed.retain(|c| &c.version != version);
        self.installed_generation += 1;

        let store = self.store.clone();
        let worker_version = version.clone();
        let removal_version = version.clone();
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (result, installed) = cx
                .background_spawn(async move {
                    let result = store.remove(&worker_version);
                    (result, store.installed())
                })
                .await;
            let _ = this.update(cx, |model, cx| {
                model.finish_removal(&removal_version, result, installed, cx);
            });
        });
        self.removals.insert(version.clone(), task);
        cx.notify();
    }

    /// On failure the installed list is re-read, so a release whose files are still there is
    /// listed again.
    fn finish_removal(
        &mut self,
        version: &KotlinVersion,
        result: Result<(), CompilersError>,
        installed: Result<Vec<InstalledCompiler>, CompilersError>,
        cx: &mut Context<Self>,
    ) {
        self.removals.remove(version);
        if let Err(error) = result {
            cx.emit(CompilerCatalogEvent::Error {
                title: format!("Failed to delete Kotlin {version}").into(),
                message: error.to_string().into(),
            });
            if let Ok(installed) = installed {
                self.installed = installed;
                self.installed_generation += 1;
            }
        }
        cx.notify();
    }

    /// Re-reads the installed releases off the UI thread, e.g. after files were removed
    /// outside kbox. A scan that overlaps an install or a delete is dropped.
    pub fn rescan(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let store = self.store.clone();
        let generation = self.installed_generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let installed = cx.background_spawn(async move { store.installed() }).await;
            let _ = this.update(cx, |model, cx| match installed {
                Ok(mut installed) if model.installed_generation == generation => {
                    installed.retain(|c| !model.removals.contains_key(&c.version));
                    model.installed = installed;
                    cx.notify();
                }
                Ok(_) => {}
                Err(error) => log::warn!("failed to scan installed compilers: {error}"),
            });
        })
    }

    /// Reports an error from outside the catalog, such as a failed selection.
    pub fn report_error(
        &mut self,
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        cx.emit(CompilerCatalogEvent::Error {
            title: title.into(),
            message: message.into(),
        });
    }

    /// Describes a resolved compiler for the compile log, e.g. `Kotlin 2.2.0 (release:2.2.0)`.
    pub fn label_for(&self, id: &CompilerId, environment: &CompilerEnvironment) -> String {
        match id {
            CompilerId::Local => {
                let version = environment.build_version().unwrap_or("unknown version");
                let path = self
                    .local_sources
                    .as_deref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default();
                format!("local Kotlin sources {version} ({path})")
            }
            CompilerId::Release(version) => format!("Kotlin {version} ({id})"),
        }
    }

    /// Resolves the compiler environment for a catalog entry.
    pub fn environment_for(&self, id: &CompilerId) -> Result<CompilerEnvironment, anyhow::Error> {
        match id {
            CompilerId::Local => {
                let sources = self
                    .local_sources
                    .clone()
                    .ok_or_else(|| anyhow!("Local Kotlin sources are not configured"))?;
                CompilerEnvironment::from_sources(sources)
            }
            CompilerId::Release(version) => {
                let installed = self
                    .installed
                    .iter()
                    .find(|c| &c.version == version)
                    .ok_or_else(|| anyhow!("Kotlin {version} is not installed"))?;
                CompilerEnvironment::from_dist(installed.root.clone())
            }
        }
    }
}

/// The user-facing name of a compiler: `Local sources` or `Kotlin 2.2.0`.
pub fn display_name(id: &CompilerId) -> SharedString {
    match id {
        CompilerId::Local => "Local sources".into(),
        CompilerId::Release(version) => format!("Kotlin {version}").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Entity, TestAppContext};
    use std::fs;
    use std::io::Read;
    use tempfile::TempDir;

    struct FakeReleases {
        releases: Vec<RemoteRelease>,
        fail_list: bool,
    }

    impl ReleaseSource for FakeReleases {
        fn list_releases(&self) -> Result<Vec<RemoteRelease>, CompilersError> {
            if self.fail_list {
                return Err(CompilersError::network("GitHub is unreachable"));
            }
            Ok(self.releases.clone())
        }

        fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), CompilersError> {
            Err(CompilersError::network(format!(
                "offline test source: {url}"
            )))
        }
    }

    fn release(version: &str, prerelease: bool) -> RemoteRelease {
        RemoteRelease {
            version: KotlinVersion::parse(version).expect("valid version"),
            prerelease,
            zip_url: format!("https://example.invalid/{version}.zip"),
            sha256_url: None,
            size: None,
        }
    }

    fn install_marker(root: &Path, version: &str) {
        let dir = root.join(format!("release-{version}"));
        fs::create_dir_all(&dir).expect("create release dir");
        fs::write(dir.join("kbox.json"), "{}").expect("write marker");
    }

    fn catalog(
        cx: &mut TestAppContext,
        source: FakeReleases,
        root: &Path,
        with_local_sources: bool,
    ) -> Entity<CompilerCatalogModel> {
        let store = CompilerStore::new(root.to_path_buf());
        let local_sources = with_local_sources.then(|| PathBuf::from("/sources/kotlin"));
        cx.update(|cx| {
            cx.new(|cx| CompilerCatalogModel::new(Arc::new(source), store, local_sources, cx))
        })
    }

    fn snapshot(
        cx: &mut TestAppContext,
        model: &Entity<CompilerCatalogModel>,
    ) -> Vec<CatalogEntry> {
        cx.update(|cx| model.read(cx).entries())
    }

    fn labels(entries: &[CatalogEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| entry.label.to_string())
            .collect()
    }

    fn status(entries: &[CatalogEntry], label: &str) -> EntryStatus {
        entries
            .iter()
            .find(|entry| entry.label.as_ref() == label)
            .expect("entry exists")
            .status
    }

    fn version(text: &str) -> KotlinVersion {
        KotlinVersion::parse(text).expect("valid version")
    }

    #[gpui_kit::test]
    fn lists_local_then_installed_then_remote_versions_newest_first(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        install_marker(dir.path(), "2.1.0");
        install_marker(dir.path(), "2.0.0");
        let source = FakeReleases {
            releases: vec![
                release("2.0.5", false),
                release("2.1.0", false),
                release("2.2.0", false),
                release("1.9.0", false),
            ],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), true);
        cx.run_until_parked();

        let entries = snapshot(cx, &model);
        assert_eq!(
            labels(&entries),
            vec![
                "Local sources",
                "Kotlin 2.1.0",
                "Kotlin 2.0.0",
                "Kotlin 2.2.0",
                "Kotlin 2.0.5"
            ]
        );
        assert_eq!(status(&entries, "Local sources"), EntryStatus::Installed);
        assert_eq!(status(&entries, "Kotlin 2.1.0"), EntryStatus::Installed);
        assert_eq!(status(&entries, "Kotlin 2.0.0"), EntryStatus::Installed);
        assert_eq!(status(&entries, "Kotlin 2.2.0"), EntryStatus::NotInstalled);
        assert_eq!(status(&entries, "Kotlin 2.0.5"), EntryStatus::NotInstalled);
    }

    #[gpui_kit::test]
    fn downloading_version_stays_with_the_not_installed_ones(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        install_marker(dir.path(), "2.0.0");
        let source = FakeReleases {
            releases: vec![release("2.2.0", false), release("2.1.0", false)],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        cx.update(|cx| {
            model.update(cx, |model, cx| model.start_download(version("2.1.0"), cx));
        });
        let entries = snapshot(cx, &model);

        assert_eq!(
            labels(&entries),
            vec!["Kotlin 2.0.0", "Kotlin 2.2.0", "Kotlin 2.1.0"]
        );
        assert!(matches!(
            status(&entries, "Kotlin 2.1.0"),
            EntryStatus::Downloading(_)
        ));
        cx.run_until_parked();
    }

    /// A known size shows a determinate bar at once, before the server answers.
    #[gpui_kit::test]
    fn download_starts_at_zero_of_the_listed_size(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        let source = FakeReleases {
            releases: vec![
                RemoteRelease {
                    size: Some(1_000),
                    ..release("2.1.0", false)
                },
                release("2.0.5", false),
            ],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.start_download(version("2.1.0"), cx);
                model.start_download(version("2.0.5"), cx);
            });
        });
        let entries = snapshot(cx, &model);

        let progress = |total| {
            EntryStatus::Downloading(DownloadProgress {
                downloaded: 0,
                total,
            })
        };
        assert_eq!(status(&entries, "Kotlin 2.1.0"), progress(Some(1_000)));
        assert_eq!(status(&entries, "Kotlin 2.0.5"), progress(None));
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn prerelease_entries_carry_the_prerelease_flag(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        let source = FakeReleases {
            releases: vec![release("2.2.0", false), release("2.2.0-RC", true)],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        let entries = snapshot(cx, &model);
        let flags: Vec<bool> = entries.iter().map(|entry| entry.prerelease).collect();
        assert_eq!(flags, vec![false, true]);
    }

    #[gpui_kit::test]
    fn installed_versions_stay_listed_when_github_is_unreachable(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        install_marker(dir.path(), "2.2.0");
        let source = FakeReleases {
            releases: Vec::new(),
            fail_list: true,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        let entries = snapshot(cx, &model);
        assert_eq!(labels(&entries), vec!["Kotlin 2.2.0"]);
        assert_eq!(status(&entries, "Kotlin 2.2.0"), EntryStatus::Installed);
    }

    #[gpui_kit::test]
    fn failed_download_returns_row_to_not_installed(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        let source = FakeReleases {
            releases: vec![release("2.1.0", false)],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        cx.update(|cx| {
            model.update(cx, |model, cx| model.start_download(version("2.1.0"), cx));
        });
        let downloading = snapshot(cx, &model);
        assert!(matches!(
            status(&downloading, "Kotlin 2.1.0"),
            EntryStatus::Downloading(_)
        ));

        cx.run_until_parked();
        let entries = snapshot(cx, &model);
        assert_eq!(status(&entries, "Kotlin 2.1.0"), EntryStatus::NotInstalled);
        cx.update(|cx| assert!(model.read(cx).downloads.is_empty()));
    }

    #[gpui_kit::test]
    fn two_versions_download_at_once_and_one_version_is_not_started_twice(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        let source = FakeReleases {
            releases: vec![release("2.1.0", false), release("2.0.5", false)],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.start_download(version("2.1.0"), cx);
                model.start_download(version("2.0.5"), cx);
                model.start_download(version("2.1.0"), cx);
            });
        });
        cx.update(|cx| assert_eq!(model.read(cx).downloads.len(), 2));

        let entries = snapshot(cx, &model);
        assert!(matches!(
            status(&entries, "Kotlin 2.1.0"),
            EntryStatus::Downloading(_)
        ));
        assert!(matches!(
            status(&entries, "Kotlin 2.0.5"),
            EntryStatus::Downloading(_)
        ));

        cx.run_until_parked();
        cx.update(|cx| assert!(model.read(cx).downloads.is_empty()));
    }

    #[gpui_kit::test]
    fn cancel_returns_the_row_to_not_installed_at_once(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        let source = FakeReleases {
            releases: vec![release("2.1.0", false)],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        cx.update(|cx| {
            model.update(cx, |model, cx| model.start_download(version("2.1.0"), cx));
        });
        cx.update(|cx| {
            model.update(cx, |model, cx| model.cancel_download(&version("2.1.0"), cx));
        });
        let entries = snapshot(cx, &model);
        assert_eq!(status(&entries, "Kotlin 2.1.0"), EntryStatus::NotInstalled);

        cx.run_until_parked();
        cx.update(|cx| assert!(model.read(cx).downloads.is_empty()));
    }

    #[gpui_kit::test]
    fn delete_uninstalls_at_once_and_removes_the_files(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        install_marker(dir.path(), "2.1.0");
        install_marker(dir.path(), "2.0.0");
        let source = FakeReleases {
            releases: vec![release("2.1.0", false)],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.delete(&version("2.1.0"), cx);
                model.delete(&version("2.0.0"), cx);
            });
        });
        let entries = snapshot(cx, &model);
        assert_eq!(
            labels(&entries),
            vec!["Kotlin 2.1.0"],
            "2.0.0 is not on GitHub"
        );
        assert_eq!(status(&entries, "Kotlin 2.1.0"), EntryStatus::NotInstalled);

        cx.run_until_parked();
        assert!(!dir.path().join("release-2.1.0").exists());
        assert!(!dir.path().join("release-2.0.0").exists());
        cx.update(|cx| {
            let model = model.read(cx);
            assert!(model.removals.is_empty());
            assert!(model.installed().is_empty());
        });
    }

    #[gpui_kit::test]
    fn delete_ignores_versions_that_are_not_installed(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        let source = FakeReleases {
            releases: vec![release("2.1.0", false)],
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        cx.update(|cx| {
            model.update(cx, |model, cx| {
                model.start_download(version("2.1.0"), cx);
                model.delete(&version("2.1.0"), cx);
            });
        });

        cx.update(|cx| {
            let model = model.read(cx);
            assert!(model.removals.is_empty());
            assert_eq!(model.downloads.len(), 1, "the download keeps running");
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn rescan_picks_up_releases_removed_or_added_outside_kbox(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        install_marker(dir.path(), "2.1.0");
        let source = FakeReleases {
            releases: Vec::new(),
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        fs::remove_dir_all(dir.path().join("release-2.1.0")).expect("remove outside kbox");
        install_marker(dir.path(), "2.2.0");
        let rescan = cx.update(|cx| model.update(cx, |model, cx| model.rescan(cx)));
        cx.run_until_parked();
        drop(rescan);

        let entries = snapshot(cx, &model);
        assert_eq!(labels(&entries), vec!["Kotlin 2.2.0"]);
        assert_eq!(status(&entries, "Kotlin 2.2.0"), EntryStatus::Installed);
    }

    #[gpui_kit::test]
    fn rescan_that_overlaps_a_delete_does_not_bring_the_release_back(cx: &mut TestAppContext) {
        let dir = TempDir::new().expect("tempdir");
        install_marker(dir.path(), "2.1.0");
        let source = FakeReleases {
            releases: Vec::new(),
            fail_list: false,
        };
        let model = catalog(cx, source, dir.path(), false);
        cx.run_until_parked();

        let rescan = cx.update(|cx| {
            model.update(cx, |model, cx| {
                let rescan = model.rescan(cx);
                model.delete(&version("2.1.0"), cx);
                rescan
            })
        });
        cx.run_until_parked();
        drop(rescan);

        cx.update(|cx| assert!(model.read(cx).installed().is_empty()));
    }
}
