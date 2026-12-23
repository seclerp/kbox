//! Runs a compiled program to its end, a timeout, or the end of the call.

use std::path::Path;
use std::time::Duration;

use kbox_core::OutputProgram;
use kbox_program_runner::{RunControl, RunError, RunFn, RunOutput};
use schemars::JsonSchema;
use serde::Serialize;

/// How much of each output stream a result carries.
///
/// Agents read results into their context, where more than this crowds out everything else.
const MAX_OUTPUT_BYTES: usize = 64 * 1024;

/// How long to wait for a killed program's exit.
///
/// A child process it started can hold its pipes open, which delays the exit event for as long
/// as that child lives.
const KILL_GRACE: Duration = Duration::from_secs(2);

/// What a program did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct ProgramReport {
    /// The command that ran the program.
    pub(crate) command: String,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    /// Absent when the program was stopped or killed by a signal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) exit_code: Option<i32>,
    /// The program was still running after `timeout_secs` and was stopped.
    pub(crate) timed_out: bool,
    /// stdout or stderr was longer than 64 KB and lost its end.
    pub(crate) truncated: bool,
}

/// Text kept up to [`MAX_OUTPUT_BYTES`].
#[derive(Debug, Default)]
struct Capped {
    text: String,
    truncated: bool,
}

impl Capped {
    fn push(&mut self, text: &str) {
        let room = MAX_OUTPUT_BYTES - self.text.len();
        if self.truncated || text.len() > room {
            let end = if self.truncated {
                0
            } else {
                text.floor_char_boundary(room)
            };
            self.text.push_str(&text[..end]);
            self.truncated = true;
        } else {
            self.text.push_str(text);
        }
    }

    /// The kept text, and whether some was dropped.
    fn into_parts(self) -> (String, bool) {
        (self.text, self.truncated)
    }
}

/// Kills the program when the call that waits for it goes away.
struct KillOnDrop(Box<dyn RunControl>);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        self.0.kill();
    }
}

/// Runs `output` with `stdin` as its whole input. Dropping the future kills the program.
///
/// # Errors
///
/// Returns why the program didn't start.
pub(crate) async fn run(
    start: &RunFn,
    output: &OutputProgram,
    jvm_stdlib: Option<&Path>,
    stdin: String,
    timeout: Duration,
) -> Result<ProgramReport, RunError> {
    let (sender, events) = async_channel::unbounded();
    let running = start(output, jvm_stdlib, sender)?;
    let mut program = KillOnDrop(running.control);

    if let Some(mut pipe) = program.0.take_stdin() {
        // Blocks while the program doesn't read; killing the program ends it.
        tokio::task::spawn_blocking(move || {
            // A program may exit without reading its input, which breaks the pipe.
            let _ = pipe.write_all(stdin.as_bytes());
        });
    }

    let mut stdout = Capped::default();
    let mut stderr = Capped::default();
    let mut collect = async || loop {
        match events.recv().await {
            Ok(RunOutput::Stdout(text)) => stdout.push(&text),
            Ok(RunOutput::Stderr(text)) => stderr.push(&text),
            Ok(RunOutput::Exited(code)) => return code,
            Err(_closed) => return None,
        }
    };
    let ended = tokio::time::timeout(timeout, collect()).await;
    let timed_out = ended.is_err();
    if timed_out {
        program.0.kill();
        let _ = tokio::time::timeout(KILL_GRACE, collect()).await;
    }

    let (stdout, stdout_truncated) = stdout.into_parts();
    let (stderr, stderr_truncated) = stderr.into_parts();
    Ok(ProgramReport {
        command: running.command_line,
        stdout,
        stderr,
        exit_code: ended.unwrap_or(None),
        timed_out,
        truncated: stdout_truncated || stderr_truncated,
    })
}

/// Tests on a real `node`; each is skipped when `node` isn't on PATH.
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use kbox_core::JsOutput;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(20);

    async fn run_js(source: &str, stdin: &str, timeout: Duration) -> Option<ProgramReport> {
        let available = std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success());
        if !available {
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("main.mjs");
        std::fs::write(&entry, source).unwrap();
        let start: RunFn = Arc::new(kbox_program_runner::run);
        let output = OutputProgram::Js(JsOutput { entry });
        Some(
            run(&start, &output, None, stdin.to_owned(), timeout)
                .await
                .expect("node starts"),
        )
    }

    #[tokio::test]
    async fn reports_streams_exit_code_and_input() {
        let source = "let n = 0;\nprocess.stdin.on('data', d => n += d.length);\nprocess.stdin.on('end', () => { console.log(n); console.error('bye'); process.exitCode = 3; });";
        let Some(report) = run_js(source, "12345", TIMEOUT).await else {
            return;
        };

        assert_eq!(report.stdout, "5\n");
        assert_eq!(report.stderr, "bye\n");
        assert_eq!(report.exit_code, Some(3));
        assert!(!report.timed_out && !report.truncated);
    }

    #[tokio::test]
    async fn a_program_past_its_timeout_is_stopped_with_its_output_kept() {
        let started = Instant::now();
        let source = "console.log('started'); setInterval(() => {}, 1000);";
        // Long enough for node to boot and print.
        let Some(report) = run_js(source, "", Duration::from_secs(3)).await else {
            return;
        };

        assert!(report.timed_out);
        assert_eq!(report.exit_code, None);
        assert_eq!(report.stdout, "started\n");
        assert!(started.elapsed() < TIMEOUT);
    }

    #[tokio::test]
    async fn unread_input_does_not_block_the_run() {
        // More than any pipe buffer holds.
        let input = "x".repeat(4 * 1024 * 1024);
        let Some(report) = run_js("process.exit(0)", &input, TIMEOUT).await else {
            return;
        };

        assert_eq!(report.exit_code, Some(0));
    }

    #[test]
    fn capped_text_is_cut_at_a_character() {
        let mut capped = Capped::default();
        capped.push(&"a".repeat(MAX_OUTPUT_BYTES - 1));
        capped.push("é");
        capped.push("b");

        let (text, truncated) = capped.into_parts();

        assert_eq!(text.len(), MAX_OUTPUT_BYTES - 1);
        assert!(truncated);
        assert!(!text.contains('b'));
    }
}
