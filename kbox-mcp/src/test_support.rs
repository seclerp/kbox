//! Helpers shared by the crate's unit tests.

use std::io::{Cursor, Read, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use kbox_compilers::{CompilerStore, CompilersError, ReleaseSource, RemoteRelease};
use kbox_core::KotlinVersion;

use crate::compiler::Compilers;

/// Releases that never touch the network. By default it lists nothing.
#[derive(Default)]
pub(crate) struct FakeReleases {
    versions: Vec<String>,
    offline: bool,
    broken: bool,
    downloads: AtomicUsize,
    /// Downloads wait while this is `true`.
    gate: Mutex<bool>,
    gate_opened: Condvar,
}

impl FakeReleases {
    pub(crate) fn listing(versions: &[&str]) -> Self {
        Self {
            versions: versions.iter().map(ToString::to_string).collect(),
            ..Self::default()
        }
    }

    /// Fails to list releases.
    pub(crate) fn offline() -> Self {
        Self {
            offline: true,
            ..Self::default()
        }
    }

    /// Fails every download.
    pub(crate) fn broken(mut self) -> Self {
        self.broken = true;
        self
    }

    /// Holds every download until [`Self::open_gate`].
    pub(crate) fn gated(self) -> Self {
        *self.gate.lock().unwrap() = true;
        self
    }

    pub(crate) fn open_gate(&self) {
        *self.gate.lock().unwrap() = false;
        self.gate_opened.notify_all();
    }

    /// How many downloads were started.
    pub(crate) fn downloads(&self) -> usize {
        self.downloads.load(Ordering::SeqCst)
    }

    pub(crate) fn release(&self, version: &str) -> RemoteRelease {
        let version = KotlinVersion::parse(version).expect("valid version");
        RemoteRelease {
            prerelease: version.is_prerelease(),
            zip_url: format!("https://example.invalid/{version}"),
            version,
            sha256_url: None,
            size: Some(1000),
        }
    }
}

impl ReleaseSource for FakeReleases {
    fn list_releases(&self) -> Result<Vec<RemoteRelease>, CompilersError> {
        if self.offline {
            return Err(CompilersError::network("offline"));
        }
        Ok(self.versions.iter().map(|v| self.release(v)).collect())
    }

    fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), CompilersError> {
        self.downloads.fetch_add(1, Ordering::SeqCst);
        let gate = self.gate.lock().unwrap();
        drop(self.gate_opened.wait_while(gate, |closed| *closed).unwrap());
        if self.broken {
            return Err(CompilersError::network("broken download"));
        }
        let version = url.rsplit('/').next().expect("the url ends with a version");
        let zip = dist_zip(&format!("{version}-release-1"));
        let size = zip.len() as u64;
        Ok((Box::new(Cursor::new(zip)), Some(size)))
    }
}

/// Finds compilers in `store` and `releases`, with no local checkout and no saved choice.
pub(crate) fn compilers(store: &Path, releases: FakeReleases) -> Compilers {
    compilers_from(store, Arc::new(releases))
}

/// Like [`compilers`], for a test that keeps its own handle to `releases`.
pub(crate) fn compilers_from(store: &Path, releases: Arc<FakeReleases>) -> Compilers {
    Compilers {
        source: releases,
        store: CompilerStore::new(store.to_path_buf()),
        local_sources: None,
        saved_choice: || None,
    }
}

/// The files of a compiler distribution that has nothing in its jars.
fn dist_files(build: &str) -> [(&'static str, &str); 3] {
    [
        ("kotlinc/lib/kotlin-compiler.jar", ""),
        ("kotlinc/lib/kotlin-stdlib.klib", ""),
        ("kotlinc/build.txt", build),
    ]
}

pub(crate) fn write_dist(root: &Path, build: &str) {
    for (name, content) in dist_files(build) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().expect("nested file")).expect("create dir");
        std::fs::write(path, content).expect("write file");
    }
}

/// Installs a fake release in `store`.
pub(crate) fn install_release(store: &Path, version: &str) {
    let root = store.join(format!("release-{version}"));
    write_dist(&root, &format!("{version}-release-1"));
    std::fs::write(root.join("kbox.json"), "{}").expect("write marker");
}

fn dist_zip(build: &str) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in dist_files(build) {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .expect("start file");
        writer.write_all(content.as_bytes()).expect("write entry");
    }
    writer.finish().expect("finish zip").into_inner()
}
