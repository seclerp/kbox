use std::path::{Path, PathBuf};

use crate::env::{KBOX_DAEMON_LOG, KBOX_LAYOUT_FILE};

/// Returns the base directory for kbox data (cache, logs, etc.).
///
/// Hierarchy:
/// 1. `~/.cache/kbox` on Unix-like systems (uses `HOME`)
/// 2. `~\.cache\kbox` on Windows (uses `USERPROFILE`)
/// 3. Falls back to `<temp_dir>/kbox` if home directory is unavailable
pub fn kbox_data_dir() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(|h| PathBuf::from(h).join(".cache").join("kbox"))
        .unwrap_or_else(|_| std::env::temp_dir().join("kbox"))
}

/// Returns the path to the daemon log file.
///
/// Hierarchy:
/// 1. `KBOX_DAEMON_LOG` environment variable (if set and non-empty)
/// 2. `<kbox_data_dir>/daemon.log`
pub fn daemon_log_path() -> PathBuf {
    if let Ok(path) = std::env::var(KBOX_DAEMON_LOG)
        && !path.trim().is_empty()
    {
        return PathBuf::from(path);
    }

    kbox_data_dir().join("daemon.log")
}

/// Returns the path to the persisted dock layout file.
///
/// Hierarchy:
/// 1. `KBOX_LAYOUT_FILE` environment variable (if set and non-empty)
/// 2. `<kbox_data_dir>/layout.json`
pub fn layout_file_path() -> PathBuf {
    if let Ok(path) = std::env::var(KBOX_LAYOUT_FILE)
        && !path.trim().is_empty()
    {
        return PathBuf::from(path);
    }

    kbox_data_dir().join("layout.json")
}

/// Returns the platform-specific daemon binary name.
///
/// - `"kbox-daemon.bat"` on Windows
/// - `"kbox-daemon"` on all other platforms
pub fn daemon_binary_name() -> &'static str {
    if cfg!(windows) {
        "kbox-daemon.bat"
    } else {
        "kbox-daemon"
    }
}

/// Returns the directory where the Gradle-installed daemon binary lives,
/// relative to the compile-time `CARGO_MANIFEST_DIR`.
///
/// This is the standard install location from `./gradlew installDist`:
/// `<manifest_dir>/../kbox-daemon/build/install/kbox-daemon/bin`
pub fn daemon_install_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../kbox-daemon/build/install/kbox-daemon/bin")
}

/// Returns the directory co-located with the current executable.
/// Returns `None` if the current executable path cannot be determined.
pub fn current_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
}
