use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use kbox_core::CompilerEnvironment;
use kbox_core::KotlinVersion;
use sha2::{Digest, Sha256};

use crate::error::CompilersError;
use crate::github::{ReleaseSource, RemoteRelease};
use crate::store::{CompilerStore, InstalledCompiler, MARKER_FILE};

const CHUNK_SIZE: usize = 64 * 1024;
const PROGRESS_MIN_INTERVAL_MS: u128 = 100;

/// Download progress of a single release. `total` is `None` when the server does not report a size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Downloads, verifies and installs a release into the store.
///
/// The release is written to a unique partial directory and only renamed into place after the
/// marker file is written, so an interrupted install never looks installed. Any error or
/// cancellation removes the partial files.
pub fn install_release(
    source: &dyn ReleaseSource,
    store: &CompilerStore,
    release: &RemoteRelease,
    on_progress: &mut dyn FnMut(DownloadProgress),
    cancel: &AtomicBool,
) -> Result<InstalledCompiler, CompilersError> {
    fs::create_dir_all(store.partial_dir())?;
    let work_dir = store.unique_partial_dir();
    let guard = PartialGuard::new(work_dir.clone());
    fs::create_dir_all(&work_dir)?;

    let zip_path = work_dir.join("compiler.zip");
    let extract_dir = work_dir.join("extracted");
    fs::create_dir_all(&extract_dir)?;

    let actual_hash = download(source, release, &zip_path, on_progress, cancel)?;
    check_not_cancelled(cancel)?;

    if let Some(sha256_url) = &release.sha256_url {
        let expected = fetch_expected_hash(source, sha256_url)?;
        if !expected.eq_ignore_ascii_case(&actual_hash) {
            return Err(CompilersError::checksum_mismatch(expected, actual_hash));
        }
    }

    extract(&zip_path, &extract_dir, cancel)?;
    let _ = fs::remove_file(&zip_path);
    check_not_cancelled(cancel)?;

    let env = CompilerEnvironment::from_dist(extract_dir.clone())
        .map_err(|error| CompilersError::invalid_release(error.to_string()))?;
    validate_version(&env, &release.version)?;

    let marker = serde_json::json!({
        "version": release.version.to_string(),
        "prerelease": release.prerelease,
    });
    fs::write(extract_dir.join(MARKER_FILE), marker.to_string())?;

    let target = store.release_dir(&release.version);
    // Another kbox process may have installed the same release meanwhile, and may be compiling
    // with it: keep that one.
    if !target.join(MARKER_FILE).is_file() {
        if target.exists() {
            fs::remove_dir_all(&target)?;
        }
        fs::rename(&extract_dir, &target)?;
    }
    guard.disarm();
    let _ = fs::remove_dir_all(&work_dir);

    Ok(InstalledCompiler {
        version: release.version.clone(),
        root: target,
    })
}

fn download(
    source: &dyn ReleaseSource,
    release: &RemoteRelease,
    zip_path: &Path,
    on_progress: &mut dyn FnMut(DownloadProgress),
    cancel: &AtomicBool,
) -> Result<String, CompilersError> {
    let (mut reader, length) = source.open(&release.zip_url)?;
    let total = length.or(release.size);
    let mut file = File::create(zip_path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; CHUNK_SIZE];
    let mut downloaded = 0u64;
    let mut last_report = Instant::now();
    on_progress(DownloadProgress { downloaded, total });

    loop {
        check_not_cancelled(cancel)?;
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        hasher.update(&buffer[..read]);
        downloaded += read as u64;

        if last_report.elapsed().as_millis() >= PROGRESS_MIN_INTERVAL_MS {
            on_progress(DownloadProgress { downloaded, total });
            last_report = Instant::now();
        }
    }

    file.flush()?;
    on_progress(DownloadProgress { downloaded, total });
    Ok(hex(&hasher.finalize()))
}

fn fetch_expected_hash(
    source: &dyn ReleaseSource,
    sha256_url: &str,
) -> Result<String, CompilersError> {
    let (mut reader, _) = source.open(sha256_url)?;
    let mut text = String::new();
    reader
        .read_to_string(&mut text)
        .map_err(|error| CompilersError::network(error.to_string()))?;
    text.split_whitespace()
        .next()
        .map(str::to_string)
        .ok_or_else(|| CompilersError::network("empty checksum file"))
}

fn extract(zip_path: &Path, target: &Path, cancel: &AtomicBool) -> Result<(), CompilersError> {
    let file = File::open(zip_path)?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| CompilersError::archive(error.to_string()))?;
    for index in 0..archive.len() {
        check_not_cancelled(cancel)?;
        let mut entry = archive
            .by_index(index)
            .map_err(|error| CompilersError::archive(error.to_string()))?;
        let Some(relative) = entry.enclosed_name() else {
            return Err(CompilersError::archive(format!(
                "unsafe path at entry {index}"
            )));
        };
        let out_path = target.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out)?;
    }
    Ok(())
}

fn validate_version(
    env: &CompilerEnvironment,
    expected: &KotlinVersion,
) -> Result<(), CompilersError> {
    let Some(build) = env.build_version() else {
        return Ok(());
    };
    let Some(actual) = KotlinVersion::from_build(build) else {
        return Ok(());
    };
    if !actual.is_supported() {
        return Err(CompilersError::invalid_release(format!(
            "build {build} is below Kotlin 2.0"
        )));
    }
    if &actual != expected {
        return Err(CompilersError::invalid_release(format!(
            "expected {expected}, archive reports {build}"
        )));
    }
    Ok(())
}

fn check_not_cancelled(cancel: &AtomicBool) -> Result<(), CompilersError> {
    if cancel.load(Ordering::Relaxed) {
        Err(CompilersError::cancelled())
    } else {
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Removes the partial directory on drop unless the install succeeded.
struct PartialGuard {
    path: PathBuf,
    armed: bool,
}

impl PartialGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for PartialGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use sha2::{Digest, Sha256};
    use tempfile::tempdir;

    use super::*;

    struct FakeSource {
        zip: Vec<u8>,
        sha256: Option<String>,
    }

    impl ReleaseSource for FakeSource {
        fn list_releases(&self) -> Result<Vec<RemoteRelease>, CompilersError> {
            Ok(Vec::new())
        }

        fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), CompilersError> {
            if url.ends_with(".sha256") {
                let text = self.sha256.clone().unwrap_or_default();
                return Ok((Box::new(Cursor::new(text.into_bytes())), None));
            }
            Ok((
                Box::new(Cursor::new(self.zip.clone())),
                Some(self.zip.len() as u64),
            ))
        }
    }

    fn build_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .expect("start file");
            writer.write_all(content.as_bytes()).expect("write entry");
        }
        writer.finish().expect("finish zip").into_inner()
    }

    fn valid_zip(build: &str) -> Vec<u8> {
        build_zip(&[
            ("kotlinc/lib/kotlin-compiler.jar", "jar"),
            ("kotlinc/lib/kotlin-stdlib.klib", "klib"),
            ("kotlinc/build.txt", build),
        ])
    }

    fn remote_release(version: &str, with_checksum: bool) -> RemoteRelease {
        RemoteRelease {
            version: KotlinVersion::parse(version).expect("version"),
            prerelease: false,
            zip_url: "https://example.test/compiler.zip".to_string(),
            sha256_url: with_checksum
                .then(|| "https://example.test/compiler.zip.sha256".to_string()),
            size: None,
        }
    }

    fn sha_hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn partial_dir_is_empty(store: &CompilerStore) -> bool {
        fs::read_dir(store.partial_dir())
            .expect("partial dir exists")
            .next()
            .is_none()
    }

    #[test]
    fn install_keeps_a_release_another_process_finished_first() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().to_path_buf());
        let theirs = store.release_dir(&KotlinVersion::parse("2.2.0").expect("version"));
        fs::create_dir_all(&theirs).expect("release dir");
        fs::write(theirs.join(MARKER_FILE), "theirs").expect("marker");
        let source = FakeSource {
            zip: valid_zip("2.2.0-release-1"),
            sha256: None,
        };

        let installed = install_release(
            &source,
            &store,
            &remote_release("2.2.0", false),
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .expect("install");

        assert_eq!(installed.root, theirs);
        let marker = fs::read_to_string(theirs.join(MARKER_FILE)).expect("marker");
        assert_eq!(marker, "theirs");
        assert!(partial_dir_is_empty(&store));
    }

    #[test]
    fn install_publishes_marked_release_with_monotonic_progress() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().join("compilers"));
        let zip = valid_zip("2.2.0");
        let source = FakeSource {
            sha256: Some(sha_hex(&zip)),
            zip: zip.clone(),
        };
        let release = remote_release("2.2.0", true);
        let mut reports = Vec::new();
        let cancel = AtomicBool::new(false);

        let installed =
            install_release(&source, &store, &release, &mut |p| reports.push(p), &cancel)
                .expect("install succeeds");

        let root = store.root().join("release-2.2.0");
        assert_eq!(installed.root, root);
        assert!(root.join("kotlinc/lib/kotlin-compiler.jar").is_file());
        assert!(root.join(MARKER_FILE).is_file());
        assert_eq!(store.installed().expect("scan").len(), 1);
        assert!(
            reports
                .windows(2)
                .all(|pair| pair[0].downloaded <= pair[1].downloaded)
        );
        assert_eq!(reports.last().map(|p| p.downloaded), Some(zip.len() as u64));
        assert!(partial_dir_is_empty(&store));
    }

    #[test]
    fn cancel_leaves_no_installed_release_and_no_partial_files() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().join("compilers"));
        let source = FakeSource {
            zip: valid_zip("2.2.0"),
            sha256: None,
        };
        let release = remote_release("2.2.0", false);
        let cancel = AtomicBool::new(false);

        let result = install_release(
            &source,
            &store,
            &release,
            &mut |_| cancel.store(true, Ordering::Relaxed),
            &cancel,
        );

        assert!(result.expect_err("cancelled").is_cancelled());
        assert!(store.installed().expect("scan").is_empty());
        assert!(!store.root().join("release-2.2.0").exists());
        assert!(partial_dir_is_empty(&store));
    }

    #[test]
    fn checksum_mismatch_is_rejected_without_install() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().join("compilers"));
        let source = FakeSource {
            zip: valid_zip("2.2.0"),
            sha256: Some("00".repeat(32)),
        };
        let release = remote_release("2.2.0", true);
        let cancel = AtomicBool::new(false);

        let error = install_release(&source, &store, &release, &mut |_| {}, &cancel)
            .expect_err("checksum must not match");

        assert!(error.is_checksum_mismatch());
        assert!(store.installed().expect("scan").is_empty());
        assert!(partial_dir_is_empty(&store));
    }

    #[test]
    fn archive_without_kotlinc_lib_is_rejected_without_install() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().join("compilers"));
        let source = FakeSource {
            zip: build_zip(&[("README.txt", "nothing to see")]),
            sha256: None,
        };
        let release = remote_release("2.2.0", false);
        let cancel = AtomicBool::new(false);

        let error = install_release(&source, &store, &release, &mut |_| {}, &cancel)
            .expect_err("layout must be rejected");

        assert!(error.to_string().contains("Invalid compiler release"));
        assert!(store.installed().expect("scan").is_empty());
        assert!(partial_dir_is_empty(&store));
    }

    #[test]
    fn build_version_mismatch_is_rejected_without_install() {
        let dir = tempdir().expect("tempdir");
        let store = CompilerStore::new(dir.path().join("compilers"));
        let source = FakeSource {
            zip: valid_zip("2.1.0"),
            sha256: None,
        };
        let release = remote_release("2.2.0", false);
        let cancel = AtomicBool::new(false);

        let error = install_release(&source, &store, &release, &mut |_| {}, &cancel)
            .expect_err("version must match");

        assert!(error.to_string().contains("expected 2.2.0"));
        assert!(store.installed().expect("scan").is_empty());
    }

    /// Real archives write e.g. `2.3.21-release-298` (no trailing newline) to `kotlinc/build.txt`.
    #[test]
    fn install_accepts_build_txt_with_release_build_number() {
        for (version, build) in [
            ("2.3.21", "2.3.21-release-298"),
            ("2.3.0-RC2", "2.3.0-RC2-release-327\n"),
        ] {
            let dir = tempdir().expect("tempdir");
            let store = CompilerStore::new(dir.path().join("compilers"));
            let source = FakeSource {
                zip: valid_zip(build),
                sha256: None,
            };
            let release = remote_release(version, false);
            let cancel = AtomicBool::new(false);

            let installed = install_release(&source, &store, &release, &mut |_| {}, &cancel)
                .unwrap_or_else(|error| panic!("{build} must install: {error}"));

            assert_eq!(installed.version, release.version);
        }
    }
}
