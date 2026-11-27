/// Port of the kbox-daemon gRPC server.
pub const KBOX_DAEMON_PORT: &str = "KBOX_DAEMON_PORT";

/// Skips building the kbox-daemon distribution during build.
pub const KBOX_SKIP_DAEMON_BUILD: &str = "KBOX_SKIP_DAEMON_BUILD";

/// Path to the kbox-daemon executable binary.
pub const KBOX_DAEMON_BIN: &str = "KBOX_DAEMON_BIN";

/// Path to the log file for kbox-daemon output.
pub const KBOX_DAEMON_LOG: &str = "KBOX_DAEMON_LOG";

/// Compile-time path to the built kbox-daemon executable.
pub const KBOX_COMPILED_DAEMON_BIN: &str = "KBOX_COMPILED_DAEMON_BIN";

/// Path to the Kotlin repository root containing compiler sources/dist.
pub const KOTLINC_SOURCES: &str = "KOTLINC_SOURCES";

/// Path to the file containing the latest edited code snippet.
pub const KBOX_SNIPPET_FILE: &str = "KBOX_SNIPPET_FILE";
