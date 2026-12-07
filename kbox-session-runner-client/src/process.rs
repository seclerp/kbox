//! Helpers for locating the runner executable and reading its log.

use kbox_core::env::KBOX_SESSION_RUNNER_BIN;
use kbox_core::paths::{current_exe_dir, session_runner_binary_name, session_runner_install_dir};
use std::io;
use std::path::{Path, PathBuf};

/// Locates the runner executable.
pub(crate) fn resolve_binary() -> io::Result<PathBuf> {
    // 1. Explicit environment override
    if let Ok(env_path) = std::env::var(KBOX_SESSION_RUNNER_BIN)
        .or_else(|_| std::env::var("KBOX_SESSION_RUNNER_PATH"))
    {
        let path = PathBuf::from(env_path);
        if path.exists() {
            return Ok(path);
        }
    }

    // 2. Compile-time discovered development binary from build.rs
    if let Some(compiled_bin) = option_env!("KBOX_COMPILED_SESSION_RUNNER_BIN") {
        let path = PathBuf::from(compiled_bin);
        if path.exists() {
            return Ok(path);
        }
    }

    // 3. Fallback relative to compile-time manifest dir
    let bin_name = session_runner_binary_name();
    let manifest_relative = session_runner_install_dir().join(bin_name);
    if manifest_relative.exists() {
        return Ok(manifest_relative);
    }

    // 4. Co-located with current executable (for production packaging)
    if let Some(exe_dir) = current_exe_dir() {
        let local_bin = exe_dir.join(bin_name);
        if local_bin.exists() {
            return Ok(local_bin);
        }
    }

    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "kbox-session-runner binary not found. Set {} or run 'cargo build' / './gradlew installDist' in kbox-session-runner.",
            KBOX_SESSION_RUNNER_BIN
        ),
    ))
}

/// Reads the last lines of the log file for diagnostic messages when startup fails.
pub(crate) fn read_log_tail(log_path: &Path) -> String {
    match std::fs::read_to_string(log_path) {
        Ok(content) if !content.trim().is_empty() => {
            let lines: Vec<&str> = content.lines().collect();
            let start = lines.len().saturating_sub(25);
            lines[start..].join("\n")
        }
        Ok(_) => "<log file is empty>".to_string(),
        Err(e) => format!("<could not read log file: {}>", e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_binary() {
        let binary_res = resolve_binary();
        assert!(
            binary_res.is_ok(),
            "resolve_binary should succeed in workspace: {:?}",
            binary_res
        );
        let binary_path = binary_res.unwrap();
        assert!(binary_path.exists(), "binary must exist");
    }
}
