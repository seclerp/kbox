mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use kbox_core::env::{KBOX_DAEMON_PORT, KOTLINC_SOURCES};

#[derive(Parser, Debug)]
#[command(
    name = "kbox",
    version,
    about = "Local Kotlin/JS compiler lab. Opens the kbox desktop workbench."
)]
struct Cli {
    #[arg(
        short,
        long,
        env = KBOX_DAEMON_PORT,
        help = "Port of the kbox-daemon gRPC server"
    )]
    port: Option<u16>,

    #[arg(
        long,
        env = KOTLINC_SOURCES,
        help = "Path to the Kotlin monorepo root directory containing compiler sources/dist"
    )]
    kotlinc_sources: Option<PathBuf>,

    /// Reserved: run a headless server for UI agents instead of opening a window (not implemented yet)
    #[arg(long)]
    headless: bool,
}

// Not `#[tokio::main]`: the GPUI application loop must own the main thread.
fn main() -> ExitCode {
    let cli = Cli::parse();

    if cli.headless {
        eprintln!(
            "error: `--headless` is reserved for a future headless server mode and is not implemented yet"
        );
        return ExitCode::from(2);
    }

    ui::run(cli.port, cli.kotlinc_sources);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::{CommandFactory, Parser};
    use std::path::PathBuf;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn cli_is_valid() {
        let _guard = ENV_LOCK.lock().unwrap();
        Cli::command().debug_assert();
    }

    #[test]
    fn no_arguments_opens_the_ui() {
        let _guard = ENV_LOCK.lock().unwrap();
        unsafe {
            std::env::remove_var(kbox_core::env::KOTLINC_SOURCES);
        }
        let cli = Cli::try_parse_from(["kbox"]).unwrap();
        assert!(!cli.headless);
        assert_eq!(cli.kotlinc_sources, None);
    }

    #[test]
    fn headless_flag_is_accepted() {
        let _guard = ENV_LOCK.lock().unwrap();
        let cli = Cli::try_parse_from(["kbox", "--headless"]).unwrap();
        assert!(cli.headless);
    }

    #[test]
    fn kotlinc_sources_flag_is_accepted() {
        let _guard = ENV_LOCK.lock().unwrap();
        unsafe {
            std::env::remove_var(kbox_core::env::KOTLINC_SOURCES);
        }
        let cli = Cli::try_parse_from(["kbox", "--kotlinc-sources", "/path/to/kotlin"]).unwrap();
        assert_eq!(cli.kotlinc_sources, Some(PathBuf::from("/path/to/kotlin")));
    }

    #[test]
    fn kotlinc_sources_env_is_accepted() {
        let _guard = ENV_LOCK.lock().unwrap();
        unsafe {
            std::env::set_var(kbox_core::env::KOTLINC_SOURCES, "/env/path/to/kotlin");
        }
        let cli = Cli::try_parse_from(["kbox"]).unwrap();
        unsafe {
            std::env::remove_var(kbox_core::env::KOTLINC_SOURCES);
        }
        assert_eq!(
            cli.kotlinc_sources,
            Some(PathBuf::from("/env/path/to/kotlin"))
        );
    }

    #[test]
    fn kotlinc_sources_flag_overrides_env() {
        let _guard = ENV_LOCK.lock().unwrap();
        unsafe {
            std::env::set_var(kbox_core::env::KOTLINC_SOURCES, "/env/path/to/kotlin");
        }
        let cli =
            Cli::try_parse_from(["kbox", "--kotlinc-sources", "/flag/path/to/kotlin"]).unwrap();
        unsafe {
            std::env::remove_var(kbox_core::env::KOTLINC_SOURCES);
        }
        assert_eq!(
            cli.kotlinc_sources,
            Some(PathBuf::from("/flag/path/to/kotlin"))
        );
    }

    #[test]
    fn subcommands_are_rejected() {
        let _guard = ENV_LOCK.lock().unwrap();
        for removed in ["ui", "daemon-status", "js"] {
            assert!(Cli::try_parse_from(["kbox", removed]).is_err(), "{removed}");
        }
    }
}
