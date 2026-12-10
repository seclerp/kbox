//! Helpers shared by the crate's unit tests.

use std::future::Future as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;

use gpui_kit::App;
use kbox_compilers::{CompilerStore, CompilersError, ReleaseSource, RemoteRelease};

use crate::AppState;
use crate::app_state::AppConfig;
use crate::runner::JsRunner;

/// A release source that never reaches the network and lists nothing.
struct OfflineReleases;

impl ReleaseSource for OfflineReleases {
    fn list_releases(&self) -> Result<Vec<RemoteRelease>, CompilersError> {
        Ok(Vec::new())
    }

    fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), CompilersError> {
        Err(CompilersError::network(format!(
            "offline test source: {url}"
        )))
    }
}

/// A release source that lists fixed releases but cannot download them.
struct ListedReleases(Vec<RemoteRelease>);

impl ReleaseSource for ListedReleases {
    fn list_releases(&self) -> Result<Vec<RemoteRelease>, CompilersError> {
        Ok(self.0.clone())
    }

    fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), CompilersError> {
        Err(CompilersError::network(format!(
            "listed test source: {url}"
        )))
    }
}

/// Initializes [`AppState`] offline, with a temporary compiler store and no saved selection.
pub(crate) fn init_app_state(kotlinc_sources: Option<PathBuf>, cx: &mut App) {
    let root = tempfile::tempdir().expect("temp store").keep();
    init_app_state_in(kotlinc_sources, root, cx);
}

/// Like [`init_app_state`], with the compiler store rooted at `store_root`.
pub(crate) fn init_app_state_in(
    kotlinc_sources: Option<PathBuf>,
    store_root: PathBuf,
    cx: &mut App,
) {
    init_app_state_with_source(
        kotlinc_sources,
        Arc::new(OfflineReleases),
        store_root,
        None,
        cx,
    );
}

/// Like [`init_app_state_in`], with GitHub listing `releases`; downloading them fails.
pub(crate) fn init_app_state_with_releases(
    releases: Vec<RemoteRelease>,
    store_root: PathBuf,
    cx: &mut App,
) {
    init_app_state_with_source(
        None,
        Arc::new(ListedReleases(releases)),
        store_root,
        None,
        cx,
    );
}

/// Like [`init_app_state`], with an injected runner for compiled programs.
pub(crate) fn init_app_state_with_runner(
    kotlinc_sources: Option<PathBuf>,
    runner: Arc<dyn JsRunner>,
    cx: &mut App,
) {
    let root = tempfile::tempdir().expect("temp store").keep();
    init_app_state_with_source(
        kotlinc_sources,
        Arc::new(OfflineReleases),
        root,
        Some(runner),
        cx,
    );
}

fn init_app_state_with_source(
    kotlinc_sources: Option<PathBuf>,
    release_source: Arc<dyn ReleaseSource>,
    store_root: PathBuf,
    runner: Option<Arc<dyn JsRunner>>,
    cx: &mut App,
) {
    AppState::init_with(
        AppConfig {
            kotlinc_sources,
            release_source,
            store: CompilerStore::new(store_root),
            persist_selection: false,
            runner,
        },
        cx,
    );
}

/// Writes an installed release with a resolvable `kotlinc/lib` layout under `store_root`.
pub(crate) fn install_fake_release(store_root: &Path, version: &str) -> PathBuf {
    let dir = store_root.join(format!("release-{version}"));
    let lib = dir.join("kotlinc/lib");
    std::fs::create_dir_all(&lib).expect("create lib");
    std::fs::write(lib.join("kotlin-compiler.jar"), "").expect("write jar");
    std::fs::write(lib.join("kotlin-stdlib.klib"), "").expect("write stdlib");
    std::fs::write(dir.join("kbox.json"), "{}").expect("write marker");
    dir
}

/// Takes the output of a task the test has already run to completion, e.g.
/// an `open_window` request after `run_until_parked`.
///
/// Opening a window is asynchronous, and the obvious blocking helper is
/// broken in the gpui-kit version we pin, so this polls the task once
/// instead. A pending result means the test forgot to run the executor
/// first, so it panics rather than waits.
pub(crate) fn ready<T: 'static>(task: gpui_kit::Task<T>) -> T {
    let mut task = pin!(task);
    match task
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the task has not finished; run the executor first"),
    }
}
