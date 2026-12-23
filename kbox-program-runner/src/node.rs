use std::ffi::OsString;
use std::path::{Path, PathBuf};

use async_channel::Sender;
use kbox_core::JsOutput;
use kbox_core::env::KBOX_NODE;

use super::process::{file_name, parent_dir, spawn, start_failed};
use super::{RunError, RunOutput, Running};

const NODE_REQUIRED: &str = "Node.js is required to run Kotlin/JS programs. Install it from https://nodejs.org and make sure `node` is on PATH (or set KBOX_NODE).";

/// Runs a JS or Wasm entry file with Node.js, from the entry's directory.
pub(super) fn run_js(js: &JsOutput, out: Sender<RunOutput>) -> Result<Running, RunError> {
    let args = ["--enable-source-maps".into(), file_name(&js.entry).into()];
    run_node(&args, parent_dir(&js.entry), out)
}

/// Starts Node.js: the executable named by `KBOX_NODE`, else `node` on PATH.
fn run_node(args: &[OsString], cwd: &Path, out: Sender<RunOutput>) -> Result<Running, RunError> {
    let node = std::env::var_os(KBOX_NODE).map_or_else(|| PathBuf::from("node"), PathBuf::from);
    spawn("node", &node, args, cwd, out).map_err(|error| {
        start_failed(
            error,
            "node",
            RunError::new("Node.js not found", NODE_REQUIRED),
        )
    })
}

/// Process tests on a real `node`; each is skipped when `node` isn't on PATH.
#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write as _;
    use std::process::Command;

    use async_channel::Receiver;

    use super::*;
    use crate::process::test_support::{collect_until_exit, read_stdout_until};

    /// Starts `source` as `main.mjs` with `node`, or `None` when `node` isn't on PATH.
    fn start_node(dir: &Path, source: &str) -> Option<(Running, Receiver<RunOutput>)> {
        let available = Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success());
        if !available {
            return None;
        }
        fs::write(dir.join("main.mjs"), source).expect("write entry");
        let (tx, rx) = async_channel::unbounded();
        let running =
            spawn("node", Path::new("node"), &["main.mjs".into()], dir, tx).expect("start node");
        Some((running, rx))
    }

    #[test]
    fn exit_code_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let Some((_running, rx)) = start_node(dir.path(), "process.exit(3);") else {
            return;
        };

        let outputs = collect_until_exit(&rx);

        assert_eq!(outputs.last(), Some(&RunOutput::Exited(Some(3))));
    }

    #[test]
    fn stderr_is_reported_separately() {
        let dir = tempfile::tempdir().expect("tempdir");
        let Some((_running, rx)) = start_node(dir.path(), "process.stderr.write('boom\\n');")
        else {
            return;
        };

        let outputs = collect_until_exit(&rx);

        assert!(outputs.contains(&RunOutput::Stderr("boom\n".to_string())));
    }

    #[test]
    fn stdin_is_echoed_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let Some((mut running, rx)) = start_node(
            dir.path(),
            "process.stdin.on('data', d => process.stdout.write(d));",
        ) else {
            return;
        };

        running.control.write_stdin("ping\n").expect("write stdin");
        read_stdout_until(&rx, "ping\n");
        running.control.kill();
        let outputs = collect_until_exit(&rx);

        assert!(matches!(outputs.last(), Some(RunOutput::Exited(_))));
    }

    #[test]
    fn dropping_the_taken_stdin_lets_a_reader_finish() {
        let dir = tempfile::tempdir().expect("tempdir");
        let Some((mut running, rx)) = start_node(
            dir.path(),
            "let n = 0;\nprocess.stdin.on('data', d => n += d.length);\nprocess.stdin.on('end', () => process.exit(n));",
        ) else {
            return;
        };

        let mut stdin = running.control.take_stdin().expect("stdin is available");
        stdin.write_all(b"12345").expect("write stdin");
        drop(stdin);
        let outputs = collect_until_exit(&rx);

        assert_eq!(outputs.last(), Some(&RunOutput::Exited(Some(5))));
        assert!(running.control.take_stdin().is_none());
        assert!(running.control.write_stdin("late").is_err());
    }

    #[test]
    fn prompt_without_newline_arrives_before_input() {
        let dir = tempfile::tempdir().expect("tempdir");
        let Some((mut running, rx)) = start_node(
            dir.path(),
            "process.stdout.write('Name: ');\nprocess.stdin.once('data', () => process.exit(0));",
        ) else {
            return;
        };

        assert_eq!(read_stdout_until(&rx, "Name: "), "Name: ");
        running.control.write_stdin("kbox\n").expect("write stdin");
        let outputs = collect_until_exit(&rx);

        assert_eq!(outputs.last(), Some(&RunOutput::Exited(Some(0))));
    }

    #[test]
    fn kill_stops_a_running_program() {
        let dir = tempfile::tempdir().expect("tempdir");
        let Some((mut running, rx)) = start_node(dir.path(), "setInterval(() => {}, 1000);") else {
            return;
        };

        running.control.kill();
        let outputs = collect_until_exit(&rx);

        assert!(matches!(outputs.last(), Some(RunOutput::Exited(_))));
    }
}
