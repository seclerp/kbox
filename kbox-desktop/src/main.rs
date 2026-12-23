#![cfg_attr(windows, windows_subsystem = "windows")]

mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use kbox_core::env::KOTLINC_SOURCES;
use kbox_core::logging;

#[derive(Parser, Debug)]
#[command(
    name = "kbox",
    version,
    about = "Local Kotlin/JS compiler lab. Opens the kbox desktop workbench."
)]
struct Cli {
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

fn main() -> ExitCode {
    #[cfg(windows)]
    windows_console::attach_for_cli_output();

    logging::init();
    log::info!("kbox {} starting", env!("CARGO_PKG_VERSION"));

    let cli = Cli::parse();

    if cli.headless {
        eprintln!(
            "error: `--headless` is reserved for a future headless server mode and is not implemented yet"
        );
        return ExitCode::from(2);
    }

    ui::run(cli.kotlinc_sources);
    ExitCode::SUCCESS
}

/// Console attachment for the Windows GUI-subsystem binary.
#[cfg(windows)]
mod windows_console {
    //! `#![windows_subsystem = "windows"]` leaves kbox without a console, so a
    //! launch from a terminal would lose `--help`, `--version` and argument
    //! errors. When kbox starts with arguments, attach to the parent's console
    //! and point the standard handles at it so CLI output reaches the
    //! terminal. Double-clicked launches pass no arguments and keep opening
    //! the GUI with no console window at all.

    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE,
        SetStdHandle,
    };

    /// Attaches kbox to its parent's console when kbox was started with
    /// arguments.
    pub(crate) fn attach_for_cli_output() {
        if std::env::args_os().skip(1).next().is_none() {
            return;
        }
        // Attaching fails when the parent has no console, such as a
        // double-clicked launch or a shortcut; there is nothing to print to.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
            return;
        }
        reopen_std_handle(STD_OUTPUT_HANDLE);
        reopen_std_handle(STD_ERROR_HANDLE);
    }

    /// Points one standard handle at the attached console's output buffer.
    ///
    /// The inherited handles still lead wherever the launcher put them, which
    /// is not necessarily the attached console; rebinding lets the lazily
    /// created stdout and stderr reach the terminal.
    fn reopen_std_handle(handle: STD_HANDLE) {
        // "CONOUT$" names the attached console's output buffer; sharing the
        // handle keeps the terminal usable while kbox holds it.
        let name: Vec<u16> = "CONOUT$".encode_utf16().chain(std::iter::once(0)).collect();
        let console = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if console != INVALID_HANDLE_VALUE {
            unsafe { SetStdHandle(handle, console) };
        }
    }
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
}
