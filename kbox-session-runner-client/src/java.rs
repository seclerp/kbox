//! The Java runtime that runs the compiler session runner.
//!
//! The runner is compiled for Java 21 (class file version 65). The Gradle start script launches
//! it with `$JAVA_HOME/bin/java` when `JAVA_HOME` is set, and with `java` from `PATH` otherwise.
//! If that runtime is older, the JVM fails to load the runner with a raw
//! `UnsupportedClassVersionError`; [`too_old_java`] detects it first so the session can report
//! what is wrong and how to fix it.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The Win32 `CREATE_NO_WINDOW` process-creation flag: the child runs with a hidden
/// console instead of flashing a terminal window next to the GUI.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The oldest Java major version that can load the session runner classes.
pub(crate) const MIN_RUNNER_JAVA_MAJOR: u32 = 21;

/// A Java runtime found by running `java -version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JavaRuntime {
    /// Full path of the `java` executable when it could be resolved.
    pub path: PathBuf,
    /// The version string as printed by `java -version`, for example `21.0.13.1`.
    pub version: String,
    /// The feature (major) version, for example `21`.
    pub major: u32,
}

/// The `java` executable the runner start script will launch the runner with.
///
/// This follows the start script: `$JAVA_HOME/bin/java` when `JAVA_HOME` is set to a non-empty
/// value, otherwise `java` found on `PATH` (left as `java` when no candidate exists, so the
/// start script reports its own missing-Java error).
pub(crate) fn runner_java_path() -> PathBuf {
    match std::env::var_os("JAVA_HOME").filter(|home| !home.is_empty()) {
        Some(home) => java_in_home(Path::new(&home)),
        None => find_on_path(java_exe_name()).unwrap_or_else(|| PathBuf::from(java_exe_name())),
    }
}

/// Returns the `java` runtime the runner launcher uses when it is older than
/// [`MIN_RUNNER_JAVA_MAJOR`].
///
/// Returns `None` when the runtime is new enough, or when it cannot be inspected: a missing or
/// invalid Java installation is reported by the start script itself.
pub(crate) fn too_old_java(java: &Path) -> Option<JavaRuntime> {
    detect_java(java).filter(|runtime| runtime.major < MIN_RUNNER_JAVA_MAJOR)
}

fn java_exe_name() -> &'static str {
    if cfg!(windows) { "java.exe" } else { "java" }
}

fn java_in_home(home: &Path) -> PathBuf {
    let bin = home.join("bin").join(java_exe_name());
    if bin.exists() {
        return bin;
    }
    // IBM's JDK on AIX keeps `java` in `jre/sh`; the start script checks that layout too.
    let aix = home.join("jre").join("sh").join("java");
    if !cfg!(windows) && aix.exists() {
        return aix;
    }
    bin
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn detect_java(java: &Path) -> Option<JavaRuntime> {
    let mut command = Command::new(java);
    command.arg("-version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;

        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().ok()?;
    let mut text = String::from_utf8_lossy(&output.stderr).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    let version = parse_java_version(&text)?;
    let major = java_major(&version)?;
    Some(JavaRuntime {
        path: java.to_path_buf(),
        version,
        major,
    })
}

/// Reads the version string from `java -version` output, for example `21.0.13.1` from
/// `openjdk version "21.0.13.1" 2026-11-17 LTS`.
fn parse_java_version(text: &str) -> Option<String> {
    let marker = "version \"";
    let start = text.find(marker)? + marker.len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    let version = &rest[..end];
    if version.is_empty() {
        return None;
    }
    Some(version.to_string())
}

/// The feature version of a Java version string: `1.8.0_392` is Java 8, `17.0.12` is Java 17,
/// and `21-ea` is Java 21.
fn java_major(version: &str) -> Option<u32> {
    let mut parts = version.split(['.', '-', '_', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modern_java_versions() {
        assert_eq!(java_major("21.0.13.1"), Some(21));
        assert_eq!(java_major("17.0.12"), Some(17));
        assert_eq!(java_major("25"), Some(25));
    }

    #[test]
    fn parses_java_8_version() {
        assert_eq!(java_major("1.8.0_392"), Some(8));
        assert_eq!(java_major("1.7.0_80"), Some(7));
    }

    #[test]
    fn parses_early_access_version() {
        assert_eq!(java_major("21-ea"), Some(21));
    }

    #[test]
    fn rejects_unrecognised_versions() {
        assert_eq!(java_major(""), None);
        assert_eq!(java_major("ea"), None);
        assert_eq!(java_major("1"), None);
    }

    #[test]
    fn reads_version_from_java_version_output() {
        let output = "openjdk version \"21.0.13.1\" 2026-11-17 LTS\nOpenJDK Runtime Environment\n";
        assert_eq!(parse_java_version(output).as_deref(), Some("21.0.13.1"));
        assert_eq!(
            parse_java_version("java version \"1.8.0_392\"\n").as_deref(),
            Some("1.8.0_392")
        );
        assert_eq!(parse_java_version("no version here"), None);
        assert_eq!(parse_java_version("version \"\""), None);
    }

    #[test]
    fn java_in_home_prefers_the_bin_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let java = bin.join(java_exe_name());
        std::fs::write(&java, "").expect("java");
        assert_eq!(java_in_home(dir.path()), java);
    }

    #[cfg(unix)]
    fn fake_java(dir: &Path, output: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let java = bin.join("java");
        std::fs::write(&java, format!("#!/bin/sh\necho '{output}' >&2\n")).expect("write java");
        let mut permissions = std::fs::metadata(&java).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&java, permissions).expect("chmod");
        java
    }

    #[cfg(unix)]
    #[test]
    fn old_java_is_detected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let java = fake_java(dir.path(), "openjdk version \"17.0.12\" 2024-07-16");

        let runtime = too_old_java(&java).expect("Java 17 is older than Java 21");

        assert_eq!(runtime.path, java);
        assert_eq!(runtime.version, "17.0.12");
        assert_eq!(runtime.major, 17);
    }

    #[cfg(unix)]
    #[test]
    fn supported_java_is_accepted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let java = fake_java(dir.path(), "openjdk version \"21.0.13.1\" 2026-11-17 LTS");

        assert_eq!(too_old_java(&java), None);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_java_output_is_ignored() {
        let dir = tempfile::tempdir().expect("tempdir");
        let java = fake_java(dir.path(), "not a version");

        assert_eq!(too_old_java(&java), None);
    }
}
