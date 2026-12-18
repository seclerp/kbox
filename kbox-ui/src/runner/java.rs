use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, iter};

use async_channel::Sender;
use kbox_core::JvmOutput;
use kbox_core::env::KBOX_JAVA;
use kbox_core::process::java_path;
use kbox_session_runner_client::jar::read_jar_main_class;

use super::process::{parent_dir, spawn, start_failed};
use super::{RunError, RunOutput, Running};

const JAVA_REQUIRED: &str = "Java is required to run Kotlin/JVM programs. Install Java 21 and set JAVA_HOME or put `java` on PATH (or set KBOX_JAVA).";
const NO_MAIN_CLASS: &str =
    "The compiled jar names no main class: the program has no unique main function.";
const NO_STDLIB: &str =
    "This compiler doesn't ship kotlin-stdlib.jar, which is required to run Kotlin/JVM programs.";

/// Runs a compiled JVM program from its jars' directory:
/// `java -cp <main.jar, the other jars, stdlib> <Main-Class>`.
///
/// `main.jar`'s manifest names the main class.
pub(super) fn run_jvm(
    jvm: &JvmOutput,
    stdlib: Option<&Path>,
    out: Sender<RunOutput>,
) -> Result<Running, RunError> {
    let main_class = read_jar_main_class(&jvm.main_jar)
        .map_err(|error| RunError::new("Could not read the compiled jar", error.to_string()))?
        .ok_or_else(|| RunError::new("Nothing to run", NO_MAIN_CLASS))?;
    let stdlib = stdlib.ok_or_else(|| RunError::new("Kotlin/JVM stdlib not found", NO_STDLIB))?;
    let jars = iter::once(jvm.main_jar.as_path())
        .chain(jvm.jars.iter().map(PathBuf::as_path))
        .chain([stdlib]);
    let classpath = env::join_paths(jars)
        .map_err(|error| RunError::new("Could not run java", error.to_string()))?;
    let args = ["-cp".into(), classpath, main_class.into()];
    run_java(&args, parent_dir(&jvm.main_jar), out)
}

/// Starts Java: the executable named by `KBOX_JAVA`, else the Java the compiler runner uses.
fn run_java(args: &[OsString], cwd: &Path, out: Sender<RunOutput>) -> Result<Running, RunError> {
    let java = env::var_os(KBOX_JAVA).map_or_else(java_path, PathBuf::from);
    spawn("java", &java, args, cwd, out).map_err(|error| {
        start_failed(
            error,
            "java",
            RunError::new("Java not found", JAVA_REQUIRED),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::process::test_support::manifest_jar;

    /// Why `run_jvm` refused to start `main_jar`.
    fn start_error(main_jar: PathBuf, stdlib: Option<&Path>) -> RunError {
        let (tx, _rx) = async_channel::unbounded();
        let jvm = JvmOutput {
            main_jar,
            jars: vec![],
        };
        run_jvm(&jvm, stdlib, tx)
            .err()
            .expect("the program must not start")
    }

    #[test]
    fn a_jar_without_a_main_class_cannot_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let jar = manifest_jar(dir.path(), None);

        assert_eq!(
            start_error(jar, Some(Path::new("/kotlin-stdlib.jar"))),
            RunError::new("Nothing to run", NO_MAIN_CLASS)
        );
    }

    #[test]
    fn an_unreadable_jar_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let jar = dir.path().join("main.jar");
        std::fs::write(&jar, b"not a zip").expect("write jar");

        let error = start_error(jar, Some(Path::new("/kotlin-stdlib.jar")));

        assert_eq!(error.title, "Could not read the compiled jar");
    }

    #[test]
    fn a_compiler_without_the_stdlib_jar_cannot_run_programs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let jar = manifest_jar(dir.path(), Some("MainKt"));

        assert_eq!(
            start_error(jar, None),
            RunError::new("Kotlin/JVM stdlib not found", NO_STDLIB)
        );
    }
}
