//! Downloads compiler releases in the background, one download per version.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Error, anyhow};
use kbox_compilers::{
    CompilerStore, DownloadProgress, ReleaseSource, RemoteRelease, install_release,
};
use kbox_core::KotlinVersion;
use tokio::sync::watch;

#[derive(Debug, Clone)]
enum State {
    Running(DownloadProgress),
    Installed,
    Failed(String),
}

/// How far an install got while the caller waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Install {
    Finished,
    Running(DownloadProgress),
}

/// The running downloads. Dropping it stops them.
pub(crate) struct Installs {
    source: Arc<dyn ReleaseSource>,
    store: CompilerStore,
    /// An entry stays until a caller has seen how its download ended.
    downloads: Mutex<HashMap<KotlinVersion, watch::Receiver<State>>>,
    cancel: Arc<AtomicBool>,
}

impl Installs {
    pub(crate) fn new(source: Arc<dyn ReleaseSource>, store: CompilerStore) -> Self {
        Self {
            source,
            store,
            downloads: Mutex::default(),
            cancel: Arc::default(),
        }
    }

    /// Whether a download of `version` was started and its end not yet reported.
    pub(crate) fn is_started(&self, version: &KotlinVersion) -> bool {
        self.downloads().contains_key(version)
    }

    /// Starts installing `release`, or joins its running download, and waits up to `wait`.
    ///
    /// The download goes on when the wait ends or the caller goes away.
    ///
    /// # Errors
    ///
    /// Returns why the install failed. The next call starts it again.
    pub(crate) async fn install(
        &self,
        release: RemoteRelease,
        wait: Duration,
    ) -> Result<Install, Error> {
        let version = release.version.clone();
        let mut state = self.join(release);
        let ended = tokio::time::timeout(
            wait,
            state.wait_for(|state| !matches!(state, State::Running(_))),
        )
        .await
        .map(|result| result.map(|state| state.clone()));

        let result = match ended {
            Err(_elapsed) => match &*state.borrow() {
                State::Running(progress) => return Ok(Install::Running(*progress)),
                State::Installed => Ok(Install::Finished),
                State::Failed(message) => Err(anyhow!("{message}")),
            },
            Ok(Ok(State::Failed(message))) => Err(anyhow!("{message}")),
            Ok(Ok(_)) => Ok(Install::Finished),
            Ok(Err(_closed)) => Err(anyhow!("the download stopped unexpectedly")),
        };
        // Another caller may have forgotten this download and started a new one already.
        let mut downloads = self.downloads();
        if downloads
            .get(&version)
            .is_some_and(|current| current.same_channel(&state))
        {
            downloads.remove(&version);
        }
        result.map_err(|error| error.context(format!("Could not install Kotlin {version}")))
    }

    fn join(&self, release: RemoteRelease) -> watch::Receiver<State> {
        let mut downloads = self.downloads();
        if let Some(state) = downloads.get(&release.version) {
            return state.clone();
        }
        let (sender, state) = watch::channel(State::Running(DownloadProgress {
            downloaded: 0,
            total: release.size,
        }));
        downloads.insert(release.version.clone(), state.clone());

        let source = self.source.clone();
        let store = self.store.clone();
        let cancel = self.cancel.clone();
        tokio::task::spawn_blocking(move || {
            log::info!("installing Kotlin {}", release.version);
            let mut on_progress = |progress| {
                sender.send_replace(State::Running(progress));
            };
            let result =
                install_release(source.as_ref(), &store, &release, &mut on_progress, &cancel);
            sender.send_replace(match result {
                Ok(_) => State::Installed,
                Err(error) => {
                    log::warn!("failed to install Kotlin {}: {error}", release.version);
                    State::Failed(error.to_string())
                }
            });
        });
        state
    }

    fn downloads(&self) -> MutexGuard<'_, HashMap<KotlinVersion, watch::Receiver<State>>> {
        self.downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Installs {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeReleases;

    /// Long enough for a fake download, short enough to fail fast.
    const WAIT: Duration = Duration::from_secs(20);

    fn setup(source: FakeReleases) -> (tempfile::TempDir, Arc<FakeReleases>, Installs) {
        let dir = tempfile::tempdir().unwrap();
        let source = Arc::new(source);
        let store = CompilerStore::new(dir.path().to_path_buf());
        let installs = Installs::new(source.clone(), store);
        (dir, source, installs)
    }

    #[tokio::test]
    async fn concurrent_callers_share_one_download() {
        let (dir, source, installs) = setup(FakeReleases::listing(&["2.2.0"]));
        let release = source.release("2.2.0");

        let (first, second) = tokio::join!(
            installs.install(release.clone(), WAIT),
            installs.install(release, WAIT),
        );

        assert_eq!(first.unwrap(), Install::Finished);
        assert_eq!(second.unwrap(), Install::Finished);
        assert_eq!(source.downloads(), 1);
        assert!(dir.path().join("release-2.2.0/kbox.json").is_file());
    }

    #[tokio::test]
    async fn a_slow_download_goes_on_after_the_wait() {
        let (_dir, source, installs) = setup(FakeReleases::listing(&["2.2.0"]).gated());
        let release = source.release("2.2.0");

        let first = installs.install(release.clone(), Duration::ZERO).await;
        assert!(matches!(first, Ok(Install::Running(_))), "{first:?}");
        assert!(installs.is_started(&release.version));

        source.open_gate();
        let second = installs.install(release.clone(), WAIT).await;

        assert_eq!(second.unwrap(), Install::Finished);
        assert_eq!(source.downloads(), 1);
        assert!(!installs.is_started(&release.version));
    }

    #[tokio::test]
    async fn a_failure_is_reported_once_then_retried() {
        let (_dir, source, installs) = setup(FakeReleases::listing(&["2.2.0"]).broken());
        let release = source.release("2.2.0");

        for attempt in 1..=2 {
            let error = installs
                .install(release.clone(), WAIT)
                .await
                .expect_err("the download is broken");
            assert!(format!("{error:#}").contains("Could not install Kotlin 2.2.0"));
            assert_eq!(source.downloads(), attempt);
        }
    }
}
