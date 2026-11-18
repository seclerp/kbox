/// Port of the kbox-daemon gRPC server.
pub const KBOX_DAEMON_PORT: &str = "KBOX_DAEMON_PORT";

/// Skips building the kbox-daemon distribution during build.
pub const KBOX_SKIP_DAEMON_BUILD: &str = "KBOX_SKIP_DAEMON_BUILD";

/// Path to the kbox-daemon executable binary.
pub const KBOX_DAEMON_BIN: &str = "KBOX_DAEMON_BIN";

/// Path to the log file for kbox-daemon output.
pub const KBOX_DAEMON_LOG: &str = "KBOX_DAEMON_LOG";

/// Path to the persisted dock layout file.
pub const KBOX_LAYOUT_FILE: &str = "KBOX_LAYOUT_FILE";

/// Compile-time path to the built kbox-daemon executable.
pub const KBOX_COMPILED_DAEMON_BIN: &str = "KBOX_COMPILED_DAEMON_BIN";

/// Path to the Kotlin repository root containing compiler sources/dist.
pub const KOTLINC_SOURCES: &str = "KOTLINC_SOURCES";
