use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use async_channel::Sender;
use kbox_core::env::KBOX_NODE;

use super::{JsRunner, RunControl, RunError, RunOutput};

const NODE: &str = "node";
const CHUNK_SIZE: usize = 4096;
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Runs entries with Node.js: the `node` on PATH, or the executable named by `KBOX_NODE`.
pub struct NodeRunner {
    binary: PathBuf,
}

impl NodeRunner {
    pub fn from_env() -> Self {
        let binary = std::env::var_os(KBOX_NODE).map_or_else(|| PathBuf::from(NODE), PathBuf::from);
        Self::with_binary(binary)
    }

    pub fn with_binary(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }
}

impl JsRunner for NodeRunner {
    fn label(&self, entry: &Path) -> String {
        format!("{NODE} {}", file_name(entry))
    }

    fn command_line(&self, entry: &Path) -> String {
        format!("{NODE} --enable-source-maps {}", file_name(entry))
    }

    fn start(
        &self,
        entry: &Path,
        output: Sender<RunOutput>,
    ) -> Result<Box<dyn RunControl>, RunError> {
        let dir = entry.parent().unwrap_or_else(|| Path::new("."));
        let mut child = Command::new(&self.binary)
            .arg("--enable-source-maps")
            .arg(file_name(entry))
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| match err.kind() {
                ErrorKind::NotFound => RunError::NodeNotFound,
                _ => RunError::Spawn(err),
            })?;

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

        Ok(Box::new(NodeControl { child, stdin }))
    }
}

fn file_name(entry: &Path) -> String {
    entry.file_name().map_or_else(
        || entry.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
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

struct NodeControl {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
}

impl RunControl for NodeControl {
    fn write_stdin(&mut self, text: &str) -> io::Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::new(ErrorKind::BrokenPipe, "stdin is closed"))?;
        stdin.write_all(text.as_bytes())?;
        stdin.flush()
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;
    use std::thread;
    use std::time::Instant;

    use async_channel::{Receiver, TryRecvError};

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(20);

    fn node_available() -> bool {
        Command::new(NODE)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn write_entry(dir: &Path, source: &str) -> PathBuf {
        let entry = dir.join("main.mjs");
        fs::write(&entry, source).expect("write entry");
        entry
    }

    fn next_output(rx: &Receiver<RunOutput>) -> RunOutput {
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
    fn collect_until_exit(rx: &Receiver<RunOutput>) -> Vec<RunOutput> {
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
    fn read_stdout_until(rx: &Receiver<RunOutput>, needle: &str) -> String {
        let mut text = String::new();
        while !text.contains(needle) {
            match next_output(rx) {
                RunOutput::Stdout(chunk) => text.push_str(&chunk),
                other => panic!("unexpected output before {needle:?}: {other:?}"),
            }
        }
        text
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

    #[test]
    fn missing_binary_is_reported_as_node_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = write_entry(dir.path(), "");
        let (tx, _rx) = async_channel::unbounded();
        let runner = NodeRunner::with_binary("/nonexistent/kbox-node-binary");

        assert!(matches!(
            runner.start(&entry, tx),
            Err(RunError::NodeNotFound)
        ));
    }

    #[test]
    fn labels_use_the_entry_file_name() {
        let runner = NodeRunner::with_binary("node");
        let entry = Path::new("/tmp/build/js/main.mjs");

        assert_eq!(runner.label(entry), "node main.mjs");
        assert_eq!(
            runner.command_line(entry),
            "node --enable-source-maps main.mjs"
        );
    }

    #[test]
    fn exit_code_is_reported() {
        if !node_available() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = write_entry(dir.path(), "process.exit(3);");
        let (tx, rx) = async_channel::unbounded();
        let _control = NodeRunner::with_binary(NODE)
            .start(&entry, tx)
            .expect("start node");

        let outputs = collect_until_exit(&rx);

        assert_eq!(outputs.last(), Some(&RunOutput::Exited(Some(3))));
    }

    #[test]
    fn stderr_is_reported_separately() {
        if !node_available() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = write_entry(dir.path(), "process.stderr.write('boom\\n');");
        let (tx, rx) = async_channel::unbounded();
        let _control = NodeRunner::with_binary(NODE)
            .start(&entry, tx)
            .expect("start node");

        let outputs = collect_until_exit(&rx);

        assert!(outputs.contains(&RunOutput::Stderr("boom\n".to_string())));
    }

    #[test]
    fn stdin_is_echoed_back() {
        if !node_available() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = write_entry(
            dir.path(),
            "process.stdin.on('data', d => process.stdout.write(d));",
        );
        let (tx, rx) = async_channel::unbounded();
        let mut control = NodeRunner::with_binary(NODE)
            .start(&entry, tx)
            .expect("start node");

        control.write_stdin("ping\n").expect("write stdin");
        read_stdout_until(&rx, "ping\n");
        control.kill();
        let outputs = collect_until_exit(&rx);

        assert!(matches!(outputs.last(), Some(RunOutput::Exited(_))));
    }

    #[test]
    fn prompt_without_newline_arrives_before_input() {
        if !node_available() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = write_entry(
            dir.path(),
            "process.stdout.write('Name: ');\nprocess.stdin.once('data', () => process.exit(0));",
        );
        let (tx, rx) = async_channel::unbounded();
        let mut control = NodeRunner::with_binary(NODE)
            .start(&entry, tx)
            .expect("start node");

        assert_eq!(read_stdout_until(&rx, "Name: "), "Name: ");
        control.write_stdin("kbox\n").expect("write stdin");
        let outputs = collect_until_exit(&rx);

        assert_eq!(outputs.last(), Some(&RunOutput::Exited(Some(0))));
    }

    #[test]
    fn kill_stops_a_running_program() {
        if !node_available() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = write_entry(dir.path(), "setInterval(() => {}, 1000);");
        let (tx, rx) = async_channel::unbounded();
        let mut control = NodeRunner::with_binary(NODE)
            .start(&entry, tx)
            .expect("start node");

        control.kill();
        let outputs = collect_until_exit(&rx);

        assert!(matches!(outputs.last(), Some(RunOutput::Exited(_))));
    }
}
