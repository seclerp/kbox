/// Skips building the kbox-session-runner distribution during build.
pub const KBOX_SKIP_SESSION_RUNNER_BUILD: &str = "KBOX_SKIP_SESSION_RUNNER_BUILD";

/// Path to the kbox-session-runner executable binary.
pub const KBOX_SESSION_RUNNER_BIN: &str = "KBOX_SESSION_RUNNER_BIN";

/// Path to the log file for kbox-session-runner output.
pub const KBOX_SESSION_RUNNER_LOG: &str = "KBOX_SESSION_RUNNER_LOG";

/// Path to the log file for kbox's own diagnostic output.
pub const KBOX_LOG: &str = "KBOX_LOG";

/// Compile-time path to the built kbox-session-runner executable.
pub const KBOX_COMPILED_SESSION_RUNNER_BIN: &str = "KBOX_COMPILED_SESSION_RUNNER_BIN";

/// Path to the Kotlin repository root containing compiler sources/dist.
pub const KOTLINC_SOURCES: &str = "KOTLINC_SOURCES";

/// Path to the file containing the latest edited code snippet.
pub const KBOX_SNIPPET_FILE: &str = "KBOX_SNIPPET_FILE";

/// Directory holding downloaded Kotlin compiler releases.
pub const KBOX_COMPILERS_DIR: &str = "KBOX_COMPILERS_DIR";

/// Path to the file containing the last selected compiler version.
pub const KBOX_SELECTED_COMPILER_VERSION_FILE: &str = "KBOX_SELECTED_COMPILER_VERSION_FILE";

/// Path to the file containing the last selected compiler target.
pub const KBOX_SELECTED_COMPILER_TARGET_FILE: &str = "KBOX_SELECTED_COMPILER_TARGET_FILE";

/// Path to the Node.js executable used to run compiled Kotlin/JS programs; defaults to `node` on PATH.
pub const KBOX_NODE: &str = "KBOX_NODE";

/// Path to the Java executable used to run compiled Kotlin/JVM programs; defaults to
/// [`crate::process::java_path`], the Java that runs the compiler.
pub const KBOX_JAVA: &str = "KBOX_JAVA";
