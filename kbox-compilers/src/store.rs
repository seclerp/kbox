use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kbox_core::KotlinVersion;
use serde::{Deserialize, Serialize};

use crate::error::CompilersError;
use crate::github::RemoteRelease;

pub(crate) const PARTIAL_DIR: &str = ".partial";
pub(crate) const MARKER_FILE: &str = "kbox.json";
const RELEASE_DIR_PREFIX: &str = "release-";
const RELEASES_CACHE_FILE: &str = "releases.json";

static UNIQUE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// How old a partial install must be before it counts as abandoned.
///
/// Longer than any real install: the download's network timeout is 10 minutes, unpacking takes
/// seconds.
const PARTIAL_MAX_AGE: Duration = Duration::from_secs(60 * 60);

/// A compiler release that is fully installed and can be selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledCompiler {
    pub version: KotlinVersion,
    pub root: PathBuf,
}

/// Owns the on-disk compiler cache, normally `~/.cache/kbox/compilers`.
#[derive(Debug, Clone)]
pub struct CompilerStore {
    root: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedRelease {
    version: String,
    prerelease: bool,
    zip_url: String,
    sha256_url: Option<String>,
    size: Option<u64>,
}

impl CompilerStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn partial_dir(&self) -> PathBuf {
        self.root.join(PARTIAL_DIR)
    }

    /// A fresh directory path under `.partial/`, unique across threads and processes.
    pub(crate) fn unique_partial_dir(&self) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let counter = UNIQUE_COUNTER.fetch_add(1, Ordering::Relaxed);
        self.partial_dir()
            .join(format!("{}-{nanos}-{counter}", std::process::id()))
    }

    pub(crate) fn release_dir(&self, version: &KotlinVersion) -> PathBuf {
        self.root.join(format!("{RELEASE_DIR_PREFIX}{version}"))
    }

    /// Uninstalls a release. Removing one that is not installed is not an error.
    ///
    /// The release directory is first renamed into `.partial/`, which uninstalls it in one step
    /// and frees its name for a new install; the files are deleted after that. Leftovers of an
    /// interrupted delete are removed by [`Self::clean_partials`].
    pub fn remove(&self, version: &KotlinVersion) -> Result<(), CompilersError> {
        let dir = self.release_dir(version);
        if !dir.exists() {
            return Ok(());
        }
        fs::create_dir_all(self.partial_dir())?;
        let doomed = self.unique_partial_dir();
        fs::rename(&dir, &doomed)?;
        fs::remove_dir_all(&doomed)?;
        Ok(())
    }

    /// Lists installed releases. Only directories that contain the `kbox.json` marker count.
    pub fn installed(&self) -> Result<Vec<InstalledCompiler>, CompilersError> {
        if !self.root.is_dir() {
            return Ok(Vec::new());
        }

        let mut installed = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(version) = name
                .strip_prefix(RELEASE_DIR_PREFIX)
                .and_then(KotlinVersion::parse)
            else {
                continue;
            };
            let path = entry.path();
            if !path.join(MARKER_FILE).is_file() {
                continue;
            }
            installed.push(InstalledCompiler {
                version,
                root: path,
            });
        }
        installed.sort_by(|a, b| b.version.cmp(&a.version));
        Ok(installed)
    }

    /// Removes leftover partial installs from interrupted or cancelled downloads.
    ///
    /// Partial installs younger than [`PARTIAL_MAX_AGE`] are kept: another kbox process may still
    /// be writing them.
    pub fn clean_partials(&self) {
        self.remove_partials_older_than(PARTIAL_MAX_AGE);
        self.remove_unmarked_release_dirs();
    }

    fn remove_partials_older_than(&self, max_age: Duration) {
        let Ok(entries) = fs::read_dir(self.partial_dir()) else {
            return;
        };
        for entry in entries.flatten() {
            // A modification time in the future counts as age zero.
            let age = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .map(|modified| modified.elapsed().unwrap_or_default());
            if age.is_ok_and(|age| age >= max_age) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    fn remove_unmarked_release_dirs(&self) {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !name.starts_with(RELEASE_DIR_PREFIX) {
                continue;
            }
            let path = entry.path();
            if path.is_dir() && !path.join(MARKER_FILE).is_file() {
                let _ = fs::remove_dir_all(path);
            }
        }
    }

    /// Returns the last successfully fetched release list, if any.
    pub fn cached_releases(&self) -> Option<Vec<RemoteRelease>> {
        let text = fs::read_to_string(self.root.join(RELEASES_CACHE_FILE)).ok()?;
        let cached: Vec<CachedRelease> = serde_json::from_str(&text).ok()?;
        cached
            .into_iter()
            .map(|entry| {
                Some(RemoteRelease {
                    version: KotlinVersion::parse(&entry.version)?,
                    prerelease: entry.prerelease,
                    zip_url: entry.zip_url,
                    sha256_url: entry.sha256_url,
                    size: entry.size,
                })
            })
            .collect()
    }

    pub fn cache_releases(&self, releases: &[RemoteRelease]) -> Result<(), CompilersError> {
        fs::create_dir_all(&self.root)?;
        let cached: Vec<CachedRelease> = releases
            .iter()
            .map(|release| CachedRelease {
                version: release.version.to_string(),
                prerelease: release.prerelease,
                zip_url: release.zip_url.clone(),
                sha256_url: release.sha256_url.clone(),
                size: release.size,
            })
            .collect();
        let text = serde_json::to_string_pretty(&cached)
            .map_err(|error| CompilersError::archive(error.to_string()))?;
        fs::write(self.root.join(RELEASES_CACHE_FILE), text)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn version(s: &str) -> KotlinVersion {
        KotlinVersion::parse(s).expect("valid version")
    }

    fn make_installed(store: &CompilerStore, ver: &str) -> PathBuf {
        let dir = store.root().join(format!("release-{ver}"));
        fs::create_dir_all(&dir).expect("create release dir");
        fs::write(dir.join(MARKER_FILE), "{}").expect("write marker");
        dir
    }

    #[test]
    fn installed_lists_only_marked_releases_newest_first() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().to_path_buf());
        make_installed(&store, "2.1.0");
        make_installed(&store, "2.2.0");
        fs::create_dir_all(store.root().join("release-2.3.0")).expect("unmarked release");

        let installed = store.installed().expect("scan");

        let versions: Vec<String> = installed.iter().map(|c| c.version.to_string()).collect();
        assert_eq!(versions, vec!["2.2.0", "2.1.0"]);
    }

    #[test]
    fn installed_is_empty_when_root_is_missing() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().join("missing"));

        assert!(store.installed().expect("scan").is_empty());
    }

    #[test]
    fn clean_partials_removes_stale_partial_and_unmarked_release_dirs() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().to_path_buf());
        let installed = make_installed(&store, "2.2.0");
        let stale_release = store.root().join("release-2.1.0");
        fs::create_dir_all(stale_release.join("kotlinc")).expect("stale release");
        let partial = store.partial_dir().join("abc");
        fs::create_dir_all(&partial).expect("partial");

        store.clean_partials();

        assert!(installed.is_dir(), "marked release must be kept");
        assert!(!stale_release.exists(), "unmarked release must be removed");
        assert!(partial.is_dir(), "a fresh partial may still be in use");

        store.remove_partials_older_than(Duration::ZERO);

        assert!(!partial.exists(), "an old partial must be removed");
    }

    #[test]
    fn remove_uninstalls_the_release_and_leaves_no_files() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().to_path_buf());
        let removed = make_installed(&store, "2.1.0");
        fs::create_dir_all(removed.join("kotlinc/lib")).expect("lib");
        fs::write(removed.join("kotlinc/lib/kotlin-compiler.jar"), "jar").expect("jar");
        let kept = make_installed(&store, "2.2.0");

        store.remove(&version("2.1.0")).expect("remove");

        assert!(!removed.exists());
        assert!(kept.is_dir());
        let versions: Vec<String> = store
            .installed()
            .expect("scan")
            .iter()
            .map(|c| c.version.to_string())
            .collect();
        assert_eq!(versions, vec!["2.2.0"]);
        let leftovers = fs::read_dir(store.partial_dir())
            .expect("partial dir")
            .count();
        assert_eq!(leftovers, 0, "nothing is left under .partial");
    }

    #[test]
    fn remove_of_a_missing_release_succeeds() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().join("compilers"));

        store.remove(&version("2.1.0")).expect("nothing to remove");
    }

    #[test]
    fn release_cache_round_trips() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().to_path_buf());
        assert!(store.cached_releases().is_none());

        let releases = vec![RemoteRelease {
            version: version("2.2.0-RC2"),
            prerelease: true,
            zip_url: "https://example.test/rc.zip".to_string(),
            sha256_url: None,
            size: Some(42),
        }];
        store.cache_releases(&releases).expect("cache");

        assert_eq!(store.cached_releases(), Some(releases));
    }
}
