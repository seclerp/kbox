//! Shared process plumbing for running programs: spawning, decoding, supervision.

use std::borrow::Cow;
use std::ffi::OsString;
use std::io::{self, ErrorKind, Read, Write};
use std::iter;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use async_channel::Sender;

use super::{RunControl, RunError, RunOutput, Running};

/// Bytes read from a pipe per chunk.
const CHUNK_SIZE: usize = 4096;

/// How often the supervisor polls the child for its exit status.
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Starts `binary` with `args` in `cwd`, streaming its output to `out`.
///
/// `tool` names the program in the console, in place of the binary's full path.
///
/// # Errors
///
/// Returns the spawn error when the process can't be started.
pub(super) fn spawn(
    tool: &str,
    binary: &Path,
    args: &[OsString],
    cwd: &Path,
    out: Sender<RunOutput>,
) -> io::Result<Running> {
    let mut command = kbox_core::process::command(binary);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(Running {
        control: spawn_streaming(command, out)?,
        label: label(tool, args),
        command_line: command_line(tool, args),
    })
}

/// Why `tool` didn't start: `not_found` when its executable is missing.
pub(super) fn start_failed(error: io::Error, tool: &str, not_found: RunError) -> RunError {
    match error.kind() {
        ErrorKind::NotFound => not_found,
        _ => RunError::new(
            format!("Could not run {tool}"),
            format!("Could not start {tool}: {error}"),
        ),
    }
}

/// `tool` and its last argument, e.g. `node main.mjs`.
fn label(tool: &str, args: &[OsString]) -> String {
    match args.last() {
        Some(last) => format!("{tool} {}", last.to_string_lossy()),
        None => tool.to_string(),
    }
}

/// `tool` and every argument, e.g. `node --enable-source-maps main.mjs`.
fn command_line(tool: &str, args: &[OsString]) -> String {
    iter::once(Cow::Borrowed(tool))
        .chain(args.iter().map(|arg| arg.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The final component of `path`, or the whole path when it has none.
pub(super) fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The directory containing `path`: where a program runs from.
pub(super) fn parent_dir(path: &Path) -> &Path {
    path.parent().unwrap_or_else(|| Path::new("."))
}

/// Spawns `command` and wires its pipes to `output`.
///
/// Reader threads forward decoded stdout and stderr as it arrives; a supervisor thread
/// reports the exit code after both pipes close.
fn spawn_streaming(
    mut command: Command,
    output: Sender<RunOutput>,
) -> io::Result<Box<dyn RunControl>> {
    let mut child = command.spawn()?;
    let stdin = child.stdin.take();
    let readers: Vec<JoinHandle<()>> = [
        child
            .stdout
            .take()
            .map(|pipe| spawn_reader(pipe, output.clone(), RunOutput::Stdout)),
        child
            .stderr
            .take()
            .map(|pipe| spawn_reader(pipe, output.clone(), RunOutput::Stderr)),
    ]
    .into_iter()
    .flatten()
    .collect();

    let child = Arc::new(Mutex::new(child));
    let supervisor_child = Arc::clone(&child);
    thread::spawn(move || supervise(&supervisor_child, readers, &output));

    Ok(Box::new(ProcessControl { child, stdin }))
}

/// Reads one pipe until EOF, sending decoded text as it arrives.
fn spawn_reader<R: Read + Send + 'static>(
    mut pipe: R,
    output: Sender<RunOutput>,
    wrap: fn(String) -> RunOutput,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut decoder = Utf8Decoder::default();
        let mut stripper = AnsiStripper::default();
        let mut buffer = [0; CHUNK_SIZE];
        loop {
            let read = match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let text = stripper.strip(&decoder.push(&buffer[..read]));
            if !text.is_empty() {
                let _ = output.send_blocking(wrap(text));
            }
        }
    })
}

/// Waits for both pipes to close, then for the process to exit, and reports the exit code.
fn supervise(child: &Mutex<Child>, readers: Vec<JoinHandle<()>>, output: &Sender<RunOutput>) {
    for reader in readers {
        let _ = reader.join();
    }
    let code = loop {
        let status = child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_wait();
        match status {
            Ok(Some(status)) => break status.code(),
            Ok(None) => thread::sleep(EXIT_POLL_INTERVAL),
            Err(_) => break None,
        }
    };
    let _ = output.send_blocking(RunOutput::Exited(code));
}

struct ProcessControl {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
}

impl RunControl for ProcessControl {
    fn write_stdin(&mut self, text: &str) -> io::Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::new(ErrorKind::BrokenPipe, "stdin is closed"))?;
        stdin.write_all(text.as_bytes())?;
        stdin.flush()
    }

    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        let stdin = self.stdin.take()?;
        Some(Box::new(stdin))
    }

    fn kill(&mut self) {
        let _ = self
            .child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kill();
    }
}

/// Decodes UTF-8 across chunk boundaries; a sequence split between reads is held until complete.
#[derive(Default)]
struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut text = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(valid) => {
                    text.push_str(valid);
                    self.pending.clear();
                    break;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    text.push_str(&String::from_utf8_lossy(&self.pending[..valid]));
                    match err.error_len() {
                        Some(len) => {
                            text.push(char::REPLACEMENT_CHARACTER);
                            self.pending.drain(..valid + len);
                        }
                        None => {
                            self.pending.drain(..valid);
                            break;
                        }
                    }
                }
            }
        }
        text
    }
}

#[derive(Clone, Copy, Default)]
enum AnsiState {
    #[default]
    Text,
    Escape,
    Charset,
    Csi,
    Osc,
}

/// Removes ANSI escape sequences (colors, cursor moves, titles) from output, across chunks.
#[derive(Default)]
struct AnsiStripper {
    state: AnsiState,
}

impl AnsiStripper {
    fn strip(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            self.state = match (self.state, c) {
                (AnsiState::Text, '\u{1b}') => AnsiState::Escape,
                (AnsiState::Text, _) => {
                    out.push(c);
                    AnsiState::Text
                }
                (AnsiState::Escape, '[') => AnsiState::Csi,
                (AnsiState::Escape, ']') => AnsiState::Osc,
                (AnsiState::Escape, '(' | ')') => AnsiState::Charset,
                (AnsiState::Escape, _) => AnsiState::Text,
                (AnsiState::Charset, _) => AnsiState::Text,
                (AnsiState::Csi, '\u{40}'..='\u{7e}') => AnsiState::Text,
                (AnsiState::Csi, _) => AnsiState::Csi,
                (AnsiState::Osc, '\u{7}') => AnsiState::Text,
                (AnsiState::Osc, '\u{1b}') => AnsiState::Escape,
                (AnsiState::Osc, _) => AnsiState::Osc,
            };
        }
        out
    }
}

/// Test helpers for the runners: waiting on output channels, writing fixture jars.
#[cfg(test)]
pub(super) mod test_support {
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::thread;
    use std::time::{Duration, Instant};

    use async_channel::{Receiver, TryRecvError};
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use crate::RunOutput;

    /// How long to wait for one output event before giving up.
    const TIMEOUT: Duration = Duration::from_secs(20);

    /// Writes a jar with a `Main-Class: <main_class>` manifest, or without the attribute.
    pub(crate) fn manifest_jar(dir: &Path, main_class: Option<&str>) -> PathBuf {
        let jar = dir.join("main.jar");
        let manifest = main_class.map_or_else(
            || "Manifest-Version: 1.0\n".to_string(),
            |class| format!("Manifest-Version: 1.0\nMain-Class: {class}\n"),
        );
        let mut writer = ZipWriter::new(std::fs::File::create(&jar).expect("create jar"));
        writer
            .start_file("META-INF/MANIFEST.MF", SimpleFileOptions::default())
            .expect("start manifest entry");
        writer
            .write_all(manifest.as_bytes())
            .expect("write manifest");
        writer.finish().expect("finish jar");
        jar
    }

    pub(crate) fn next_output(rx: &Receiver<RunOutput>) -> RunOutput {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match rx.try_recv() {
                Ok(output) => return output,
                Err(TryRecvError::Empty) => {
                    assert!(Instant::now() < deadline, "timed out waiting for output");
                    thread::sleep(Duration::from_millis(10));
                }
                Err(TryRecvError::Closed) => panic!("output closed before the exit was reported"),
            }
        }
    }

    /// Collects outputs until the process exit, returning them with the exit last.
    pub(crate) fn collect_until_exit(rx: &Receiver<RunOutput>) -> Vec<RunOutput> {
        let mut outputs = Vec::new();
        loop {
            let output = next_output(rx);
            let exited = matches!(output, RunOutput::Exited(_));
            outputs.push(output);
            if exited {
                return outputs;
            }
        }
    }

    /// Reads stdout until it contains `needle`, returning everything read.
    pub(crate) fn read_stdout_until(rx: &Receiver<RunOutput>, needle: &str) -> String {
        let mut text = String::new();
        while !text.contains(needle) {
            match next_output(rx) {
                RunOutput::Stdout(chunk) => text.push_str(&chunk),
                other => panic!("unexpected output before {needle:?}: {other:?}"),
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn names_use_the_tool_and_its_arguments() {
        let args = args(&["--enable-source-maps", "main.mjs"]);

        assert_eq!(label("node", &args), "node main.mjs");
        assert_eq!(
            command_line("node", &args),
            "node --enable-source-maps main.mjs"
        );
        assert_eq!(label("node", &[]), "node");
    }

    #[test]
    fn a_missing_binary_does_not_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (tx, _rx) = async_channel::unbounded();

        let error = spawn(
            "tool",
            &dir.path().join("missing-binary"),
            &[],
            dir.path(),
            tx,
        )
        .expect_err("a missing binary can't start");

        assert_eq!(error.kind(), ErrorKind::NotFound);
    }

    #[test]
    fn start_failed_reports_a_missing_binary_as_not_found() {
        let not_found = RunError::new("Tool not found", "Install the tool.");
        let missing = io::Error::from(ErrorKind::NotFound);
        let denied = io::Error::new(ErrorKind::PermissionDenied, "denied");

        assert_eq!(start_failed(missing, "tool", not_found.clone()), not_found);
        assert_eq!(
            start_failed(denied, "tool", not_found),
            RunError::new("Could not run tool", "Could not start tool: denied")
        );
    }

    #[test]
    fn decoder_joins_utf8_split_across_chunks() {
        let mut decoder = Utf8Decoder::default();
        let (head, tail) = "héllo".as_bytes().split_at(2);

        assert_eq!(decoder.push(head), "h");
        assert_eq!(decoder.push(tail), "éllo");
    }

    #[test]
    fn decoder_replaces_invalid_bytes() {
        let mut decoder = Utf8Decoder::default();

        assert_eq!(decoder.push(&[b'a', 0xFF, b'b']), "a\u{FFFD}b");
    }

    #[test]
    fn stripper_removes_escape_sequences_across_chunks() {
        let mut stripper = AnsiStripper::default();

        assert_eq!(stripper.strip("\u{1b}[31mred\u{1b}[0m"), "red");
        assert_eq!(stripper.strip("\u{1b}["), "");
        assert_eq!(stripper.strip("2Kdone"), "done");
    }
}
