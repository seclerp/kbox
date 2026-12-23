//! Installs kbox's process-wide `log` backend and the panic hook.
//!
//! Records go to two sinks: stderr (colored when it is a terminal) and an
//! append-mode file at [`kbox_log_path`], so diagnostics
//! survive GUI launches where stderr is lost. Panics are logged through the
//! same sinks before the default hook runs, which keeps them visible after a
//! `catch_unwind` inside GPUI.

use crate::paths::kbox_log_path;
use simplelog::{
    ColorChoice, CombinedLogger, Config, ConfigBuilder, LevelFilter, SharedLogger, TermLogger,
    TerminalMode, WriteLogger,
};
use std::fs::{File, OpenOptions};
use std::panic::{self, PanicHookInfo};
use std::str::FromStr;

/// Installs the global logger and panic hook. Never panics or fails the app.
///
/// Failures (an unwritable log file, a logger installed twice) are reported on
/// stderr and leave the remaining sinks in place.
pub fn init() {
    if let Err(error) = try_init(level_filter()) {
        eprintln!("kbox: failed to install the logger: {error}");
    }
    init_panic_hook();
}

fn try_init(level: LevelFilter) -> Result<(), log::SetLoggerError> {
    let mut sinks: Vec<Box<dyn SharedLogger>> = vec![TermLogger::new(
        level,
        config(),
        TerminalMode::Stderr,
        ColorChoice::Auto,
    )];

    match open_log_file() {
        Ok(file) => sinks.push(WriteLogger::new(level, config(), file)),
        Err(error) => eprintln!(
            "kbox: will not write to {}: {error}",
            kbox_log_path().display()
        ),
    }

    CombinedLogger::init(sinks)
}

fn open_log_file() -> std::io::Result<File> {
    let path = kbox_log_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    OpenOptions::new().create(true).append(true).open(path)
}

/// The record layout shared by both sinks: every record gets an RFC 3339
/// timestamp, level, target, and source location; thread ids are off.
///
/// simplelog shows a component when its filter is numerically `<=` the record
/// level, so `Error` (the lowest) means "on every record".
fn config() -> Config {
    ConfigBuilder::new()
        .set_time_format_rfc3339()
        .set_time_level(LevelFilter::Error)
        .set_target_level(LevelFilter::Error)
        .set_location_level(LevelFilter::Error)
        .set_thread_level(LevelFilter::Off)
        .build()
}

/// The level filter from `RUST_LOG` when it holds a bare level, `Info` otherwise.
///
/// Per-target syntax like `kbox_ui=debug` is not supported; the variable is
/// read as a single level name.
fn level_filter() -> LevelFilter {
    std::env::var("RUST_LOG")
        .ok()
        .and_then(|value| LevelFilter::from_str(value.trim()).ok())
        .unwrap_or(LevelFilter::Info)
}

/// Logs every panic through the installed logger, then runs the previous hook.
fn init_panic_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        log::error!(
            "panic at {}: {}",
            location(info),
            info.payload_as_str()
                .unwrap_or("<non-string panic payload>")
        );
        previous(info);
    }));
}

fn location(info: &PanicHookInfo<'_>) -> String {
    match info.location() {
        Some(location) => {
            format!(
                "{}:{}:{}",
                location.file(),
                location.line(),
                location.column()
            )
        }
        None => "an unknown location".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// `try_init` installs a process-global logger; only one test may call it.
    static INIT_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn level_filter_reads_a_bare_rust_log_level() {
        let _guard = INIT_LOCK.lock().unwrap();
        unsafe {
            std::env::set_var("RUST_LOG", "debug");
        }
        assert_eq!(level_filter(), LevelFilter::Debug);

        unsafe {
            std::env::set_var("RUST_LOG", "kbox_ui=debug");
        }
        assert_eq!(level_filter(), LevelFilter::Info);

        unsafe {
            std::env::remove_var("RUST_LOG");
        }
        assert_eq!(level_filter(), LevelFilter::Info);
    }

    #[test]
    fn records_and_panics_are_written_to_the_log_file() {
        let _guard = INIT_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().expect("temp dir");
        let log_path = dir.path().join("kbox.log");
        unsafe {
            std::env::set_var("KBOX_LOG", &log_path);
        }

        try_init(LevelFilter::Info).expect("logger");
        log::warn!("test marker");
        init_panic_hook();
        let panicked = std::panic::catch_unwind(|| panic!("panic marker"));
        assert!(panicked.is_err());

        let content = std::fs::read_to_string(&log_path).expect("log file");
        assert!(content.contains("test marker"), "log: {content}");
        assert!(content.contains("panic marker"), "log: {content}");

        unsafe {
            std::env::remove_var("KBOX_LOG");
        }
    }
}
