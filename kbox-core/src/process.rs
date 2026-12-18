//! How kbox starts child processes: the compiler runner, `java -version` probes and compiled
//! programs.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The Win32 `CREATE_NO_WINDOW` process-creation flag: the child runs with a hidden
/// console instead of flashing a terminal window next to the GUI.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A command whose child runs without a console window on Windows.
///
/// A GUI-subsystem kbox gives every console-subsystem child its own console window, which
/// would flash on every compile and run.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;

        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// The `java` executable the runner's start script launches the runner with.
///
/// This follows the start script: `$JAVA_HOME/bin/java` when `JAVA_HOME` is set to a non-empty
/// value, otherwise `java` found on `PATH` (left as `java` when no candidate exists, so the
/// start script reports its own missing-Java error). Compiled JVM programs run with it too.
pub fn java_path() -> PathBuf {
    match std::env::var_os("JAVA_HOME").filter(|home| !home.is_empty()) {
        Some(home) => java_in_home(Path::new(&home)),
        None => find_on_path(java_exe_name()).unwrap_or_else(|| PathBuf::from(java_exe_name())),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_in_home_prefers_the_bin_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let java = bin.join(java_exe_name());
        std::fs::write(&java, "").expect("java");
        assert_eq!(java_in_home(dir.path()), java);
    }
}
