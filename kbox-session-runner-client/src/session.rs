//! A compiler session: one short-lived runner JVM that serves JSON-line requests over its
//! stdin/stdout (see [`crate::wire`]).
//!
//! [`CompilerSession::start`] spawns the runner and returns immediately: requests are buffered
//! by the pipe while the JVM boots. [`CompilerSession::close`] drops stdin, which makes the
//! runner exit, and waits for it. Dropping the session instead kills the runner.

use crate::java::{MIN_RUNNER_JAVA_MAJOR, too_old_java};
use crate::process::{read_log_tail, resolve_binary};
use crate::wire::{Compile, CompileParams, ReplyEnvelope, RequestEnvelope, RunnerMethod};
use kbox_core::CompilerEnvironment;
use kbox_core::compiler::{CompileRequest, CompilerExecutionResponse, CompilerExecutor};
use kbox_core::paths;
use kbox_core::process::{command, java_path};
use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Longest quote of an offending reply line in a [`RunnerError::Protocol`] reason.
const MAX_QUOTED_CHARS: usize = 200;

/// Why a runner call failed.
#[derive(Debug)]
pub enum RunnerError {
    /// The runner process could not be started (including "binary not found").
    Spawn(io::Error),
    /// Reading from or writing to the runner failed.
    Io(io::Error),
    /// The runner closed its stdout before replying.
    Exited { log_tail: String },
    /// The runner replied with something that is not a valid reply to the request.
    Protocol { reason: String, log_tail: String },
    /// The runner replied with an `error` reply: it couldn't run the step.
    Failed { message: String },
    /// The Java runtime that would start the runner is older than the runner classes need.
    UnsupportedJava { java: PathBuf, version: String },
}

impl fmt::Display for RunnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(error) => write!(f, "Failed to start the compiler runner: {error}"),
            Self::Io(error) => write!(f, "I/O error talking to the compiler runner: {error}"),
            Self::Exited { log_tail } => write!(
                f,
                "The compiler runner exited before replying. Runner log:\n{log_tail}"
            ),
            Self::Protocol { reason, log_tail } => write!(
                f,
                "The compiler runner sent an invalid reply: {reason}. Runner log:\n{log_tail}"
            ),
            Self::Failed { message } => write!(f, "The compiler runner failed: {message}"),
            Self::UnsupportedJava { java, version } => write!(
                f,
                "The compiler runner requires Java {MIN_RUNNER_JAVA_MAJOR} or newer, but {} is \
                 Java {version}. Install Java {MIN_RUNNER_JAVA_MAJOR} or newer and set JAVA_HOME to \
                 its installation directory, or put its bin directory before the current Java on PATH.",
                java.display()
            ),
        }
    }
}

impl std::error::Error for RunnerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn(error) | Self::Io(error) => Some(error),
            Self::Exited { .. }
            | Self::Protocol { .. }
            | Self::Failed { .. }
            | Self::UnsupportedJava { .. } => None,
        }
    }
}

/// The request/reply exchange: strictly one request line, then one reply line.
struct Exchange<R, W> {
    reader: R,
    writer: W,
    next_id: u32,
    log_path: PathBuf,
}

impl<R, W> fmt::Debug for Exchange<R, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Exchange")
            .field("next_id", &self.next_id)
            .field("log_path", &self.log_path)
            .finish_non_exhaustive()
    }
}

impl<R: BufRead, W: Write> Exchange<R, W> {
    fn new(reader: R, writer: W, log_path: PathBuf) -> Self {
        Self {
            reader,
            writer,
            next_id: 1,
            log_path,
        }
    }

    fn exited(&self) -> RunnerError {
        RunnerError::Exited {
            log_tail: read_log_tail(&self.log_path),
        }
    }

    fn protocol(&self, reason: String) -> RunnerError {
        RunnerError::Protocol {
            reason,
            log_tail: read_log_tail(&self.log_path),
        }
    }

    fn call<M: RunnerMethod>(&mut self, params: &M::Params) -> Result<M::Result, RunnerError> {
        let id = self.next_id;
        self.next_id += 1;

        let mut line = serde_json::to_string(&RequestEnvelope {
            id,
            method: M::METHOD,
            params,
        })
        .map_err(|error| RunnerError::Io(io::Error::new(io::ErrorKind::InvalidData, error)))?;
        line.push('\n');

        if let Err(error) = self.write_line(&line) {
            // A runner that already died closes its stdin; its log says why.
            return Err(match error.kind() {
                io::ErrorKind::BrokenPipe => self.exited(),
                _ => RunnerError::Io(error),
            });
        }

        let mut reply_bytes = Vec::new();
        let read = self
            .reader
            .read_until(b'\n', &mut reply_bytes)
            .map_err(RunnerError::Io)?;
        if read == 0 {
            return Err(self.exited());
        }
        let Ok(reply_line) = std::str::from_utf8(&reply_bytes) else {
            return Err(self.protocol(format!(
                "reply is not valid UTF-8, line starts with: {}",
                quote(&String::from_utf8_lossy(&reply_bytes))
            )));
        };
        let reply_line = reply_line.trim_end_matches(['\n', '\r']);

        let reply: ReplyEnvelope<M::Result> =
            serde_json::from_str(reply_line).map_err(|error| {
                self.protocol(format!(
                    "undecodable reply ({error}), line starts with: {}",
                    quote(reply_line)
                ))
            })?;

        if reply.id != id {
            return Err(self.protocol(format!(
                "reply id {} does not match request id {id}, line starts with: {}",
                reply.id,
                quote(reply_line)
            )));
        }

        match (reply.result, reply.error) {
            (Some(result), None) => Ok(result),
            (None, Some(error)) => Err(RunnerError::Failed {
                message: error.message,
            }),
            (Some(_), Some(_)) => Err(self.protocol(format!(
                "reply carries both result and error, line starts with: {}",
                quote(reply_line)
            ))),
            (None, None) => Err(self.protocol(format!(
                "reply carries neither result nor error, line starts with: {}",
                quote(reply_line)
            ))),
        }
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.writer.write_all(line.as_bytes())?;
        self.writer.flush()
    }
}

/// The first [`MAX_QUOTED_CHARS`] characters of `line`, quoted; cut at a char boundary.
fn quote(line: &str) -> String {
    match line.char_indices().nth(MAX_QUOTED_CHARS) {
        Some((end, _)) => format!("\"{}…\"", &line[..end]),
        None => format!("\"{line}\""),
    }
}

/// Kills the runner on drop, so a dropped session never leaves a JVM behind.
///
/// The child is shared, so a [`SessionKillHandle`] can kill it from another thread.
#[derive(Debug)]
struct ChildGuard {
    child: Arc<Mutex<Option<Child>>>,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self {
            child: Arc::new(Mutex::new(Some(child))),
        }
    }

    /// Waits for the runner; taking the child first keeps this guard's drop from killing it.
    fn wait(self) -> io::Result<ExitStatus> {
        let child = lock_child(&self.child).take();
        child.expect("runner child present").wait()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = lock_child(&self.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn lock_child(child: &Mutex<Option<Child>>) -> MutexGuard<'_, Option<Child>> {
    child.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Kills a session's runner from another thread, e.g. to stop a compile that waits for a reply.
///
/// The pending call then fails with [`RunnerError::Exited`].
#[derive(Clone, Debug)]
pub struct SessionKillHandle {
    child: Arc<Mutex<Option<Child>>>,
}

impl SessionKillHandle {
    /// Kills the runner if it is still running; does nothing once the session has closed.
    pub fn kill(&self) {
        if let Some(child) = lock_child(&self.child).as_mut() {
            let _ = child.kill();
        }
    }
}

/// Stops the compiler even if it wasn't yet started when Stop was pressed.
#[derive(Debug, Default)]
pub struct CompileCancel {
    cancelled: AtomicBool,
    killer: Mutex<Option<SessionKillHandle>>,
}

impl CompileCancel {
    /// Whether [`Self::cancel`] was called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Makes `handle` the runner to kill; kills it at once when already cancelled.
    pub fn attach(&self, handle: SessionKillHandle) {
        let mut killer = self.killer.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_cancelled() {
            handle.kill();
        } else {
            *killer = Some(handle);
        }
    }

    /// Kills the attached runner, or the one attached later.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let handle = self
            .killer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            handle.kill();
        }
    }
}

/// A running compiler runner process and the exchange over its stdin/stdout.
#[derive(Debug)]
pub struct CompilerSession {
    child: ChildGuard,
    exchange: Exchange<BufReader<ChildStdout>, ChildStdin>,
}

impl CompilerSession {
    /// Starts a runner for `env`'s compiler jars; its stderr is appended to the session runner log.
    ///
    /// Doesn't wait for the runner to boot: requests queue in the pipe until it reads them.
    pub fn start(env: &CompilerEnvironment) -> Result<Self, RunnerError> {
        Self::start_with_log(env, &paths::session_runner_log_path())
    }

    fn start_with_log(env: &CompilerEnvironment, log_path: &Path) -> Result<Self, RunnerError> {
        let binary = resolve_binary().map_err(RunnerError::Spawn)?;
        if let Some(runtime) = too_old_java(&java_path()) {
            return Err(RunnerError::UnsupportedJava {
                java: runtime.path,
                version: runtime.version,
            });
        }
        let classpath = std::env::join_paths(env.jar_files()).map_err(|error| {
            RunnerError::Spawn(io::Error::new(io::ErrorKind::InvalidInput, error))
        })?;

        if let Some(parent) = log_path.parent() {
            std::fs::create_dir_all(parent).map_err(RunnerError::Spawn)?;
        }
        let log_file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
            .map_err(RunnerError::Spawn)?;

        // The runner is a `.bat` on Windows (cmd.exe, then the JVM): `command` keeps it from
        // flashing a console window on every compile.
        let mut child = command(binary)
            .arg("--compiler-classpath")
            .arg(classpath)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(log_file))
            .spawn()
            .map_err(RunnerError::Spawn)?;

        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunnerError::Spawn(io::Error::other(
                "runner stdin/stdout were not piped",
            )));
        };

        Ok(Self {
            child: ChildGuard::new(child),
            exchange: Exchange::new(BufReader::new(stdout), stdin, log_path.to_path_buf()),
        })
    }

    /// Sends one request and waits for its reply.
    pub fn call<M: RunnerMethod>(&mut self, params: &M::Params) -> Result<M::Result, RunnerError> {
        self.exchange.call::<M>(params)
    }

    /// A handle that kills this session's runner from another thread.
    pub fn kill_handle(&self) -> SessionKillHandle {
        SessionKillHandle {
            child: self.child.child.clone(),
        }
    }

    /// Closes the runner's stdin, which makes it exit, and waits for it.
    pub fn close(self) -> Result<ExitStatus, RunnerError> {
        let Self { child, exchange } = self;
        drop(exchange);
        child.wait().map_err(RunnerError::Io)
    }
}

impl CompilerExecutor for CompilerSession {
    fn compile(
        &mut self,
        request: CompileRequest,
    ) -> Result<CompilerExecutionResponse, anyhow::Error> {
        let params = CompileParams::from(&request);
        let result = self.call::<Compile>(&params)?;
        Ok(CompilerExecutionResponse::from(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::WireSeverity;
    use kbox_core::compiler::{CompilerTarget, DiagnosticSeverity, OutputProgram, compile_js};
    use std::collections::BTreeMap;
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    type TestExchange<'a> = Exchange<&'a [u8], RecordingWriter>;

    const RESULT_BODY: &str = r#"{"exitCode":0,"diagnostics":[],"stdout":"ok","timeMs":5}"#;

    /// Records every byte written, so tests can assert on the request lines.
    #[derive(Clone, Default)]
    struct RecordingWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for RecordingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A writer whose reader end is gone, like a pipe to a runner that already exited.
    struct BrokenWriter;

    impl Write for BrokenWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }
    }

    /// An exchange that reads the pre-scripted `replies` and records the requests it writes.
    fn exchange_with<'a>(
        replies: &'a [u8],
        log_path: PathBuf,
    ) -> (TestExchange<'a>, Arc<Mutex<Vec<u8>>>) {
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let exchange = Exchange::new(replies, RecordingWriter(recorded.clone()), log_path);
        (exchange, recorded)
    }

    fn recorded_requests(recorded: &Arc<Mutex<Vec<u8>>>) -> Vec<String> {
        let bytes = recorded.lock().unwrap().clone();
        String::from_utf8(bytes)
            .expect("requests are valid UTF-8")
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn result_line(id: u32) -> String {
        format!(r#"{{"id":{id},"result":{RESULT_BODY}}}"#)
    }

    fn params() -> CompileParams {
        CompileParams::from(&CompileRequest {
            compiler_target: CompilerTarget::Js,
            args: vec!["a.kt".to_string()],
        })
    }

    fn log_with(text: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("runner.log");
        std::fs::write(&path, text).expect("write log");
        (dir, path)
    }

    #[test]
    fn sequential_calls_use_ids_one_and_two() {
        let (_dir, log) = log_with("log\n");
        let replies = format!("{}\n{}\n", result_line(1), result_line(2));
        let (mut exchange, recorded) = exchange_with(replies.as_bytes(), log);

        let first = exchange.call::<Compile>(&params()).expect("first");
        let second = exchange.call::<Compile>(&params()).expect("second");

        assert_eq!(first.stdout, "ok");
        assert_eq!(first.time_ms, 5);
        assert_eq!(second.exit_code, 0);
        assert_eq!(
            recorded_requests(&recorded),
            [
                r#"{"id":1,"method":"compile","params":{"target":"JS","args":["a.kt"]}}"#,
                r#"{"id":2,"method":"compile","params":{"target":"JS","args":["a.kt"]}}"#,
            ]
        );
    }

    #[test]
    fn error_reply_is_failed() {
        let (_dir, log) = log_with("");
        let (mut exchange, _recorded) =
            exchange_with(b"{\"id\":1,\"error\":{\"message\":\"boom\"}}\n", log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        assert!(matches!(&error, RunnerError::Failed { message } if message == "boom"));
        assert!(error.to_string().contains("boom"));
    }

    #[test]
    fn mismatched_id_is_protocol_error() {
        let (_dir, log) = log_with("");
        let scripted = format!("{}\n", result_line(7));
        let (mut exchange, _recorded) = exchange_with(scripted.as_bytes(), log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        assert!(matches!(error, RunnerError::Protocol { .. }), "{error}");
    }

    #[test]
    fn invalid_utf8_reply_is_protocol_error() {
        let (_dir, log) = log_with("");
        let mut exchange = Exchange::new(b"stray \xff bytes\n".as_slice(), Vec::new(), log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        assert!(
            matches!(&error, RunnerError::Protocol { reason, .. } if reason.contains("stray")),
            "{error}"
        );
    }

    #[test]
    fn result_and_error_together_is_protocol_error() {
        let (_dir, log) = log_with("");
        let reply = format!(r#"{{"id":1,"result":{RESULT_BODY},"error":{{"message":"x"}}}}"#);
        let scripted = format!("{reply}\n");
        let (mut exchange, _recorded) = exchange_with(scripted.as_bytes(), log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        assert!(matches!(error, RunnerError::Protocol { .. }), "{error}");
    }

    #[test]
    fn neither_result_nor_error_is_protocol_error() {
        let (_dir, log) = log_with("");
        let (mut exchange, _recorded) = exchange_with(b"{\"id\":1}\n", log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        assert!(matches!(error, RunnerError::Protocol { .. }), "{error}");
    }

    #[test]
    fn garbage_line_is_protocol_error_quoting_it() {
        let (_dir, log) = log_with("runner log line\n");
        let (mut exchange, _recorded) = exchange_with(b"hello from a stray println\n", log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        match &error {
            RunnerError::Protocol { reason, log_tail } => {
                assert!(reason.contains("hello from a stray println"), "{reason}");
                assert!(log_tail.contains("runner log line"));
            }
            other => panic!("expected Protocol, got {other}"),
        }
        assert!(error.to_string().contains("runner log line"));
    }

    #[test]
    fn long_garbage_quote_is_truncated_at_200_chars() {
        let (_dir, log) = log_with("");
        let garbage = "é".repeat(1000);
        let scripted = format!("{garbage}\n");
        let (mut exchange, _recorded) = exchange_with(scripted.as_bytes(), log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        match error {
            RunnerError::Protocol { reason, .. } => {
                assert_eq!(reason.matches('é').count(), 200, "{reason}");
            }
            other => panic!("expected Protocol, got {other}"),
        }
    }

    #[test]
    fn eof_before_reply_is_exited_with_log_tail() {
        let (_dir, log) = log_with("died: out of memory\n");
        let (mut exchange, _recorded) = exchange_with(b"", log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        match error {
            RunnerError::Exited { log_tail } => assert!(log_tail.contains("out of memory")),
            other => panic!("expected Exited, got {other}"),
        }
    }

    #[test]
    fn broken_pipe_on_write_is_exited() {
        let (_dir, log) = log_with("");
        let mut exchange = Exchange::new(b"".as_slice(), BrokenWriter, log);

        let error = exchange.call::<Compile>(&params()).expect_err("error");

        assert!(matches!(error, RunnerError::Exited { .. }), "{error}");
    }

    #[test]
    fn executor_maps_result_into_response() {
        let (_dir, log) = log_with("");
        let reply = r#"{"id":1,"result":{"exitCode":1,"diagnostics":[{"severity":"ERROR","message":"bad","location":{"path":"main.kt","line":2,"column":3,"lineEnd":2,"columnEnd":4}}],"stdout":"out","timeMs":42}}"#;
        let scripted = format!("{reply}\n");
        let (exchange, _recorded) = exchange_with(scripted.as_bytes(), log);
        let mut executor = ExchangeExecutor(exchange);

        let response = executor
            .compile(CompileRequest {
                compiler_target: CompilerTarget::Js,
                args: vec!["a.kt".to_string()],
            })
            .expect("compile");

        assert_eq!(response.exit_code, 1);
        assert_eq!(response.stdout, "out");
        assert_eq!(response.time_ms, 42);
        assert_eq!(response.diagnostics.len(), 1);
        assert_eq!(response.diagnostics[0].severity, DiagnosticSeverity::Error);
        assert_eq!(response.diagnostics[0].message, "bad");
        let location = response.diagnostics[0].location.as_ref().expect("location");
        assert_eq!(location.path, PathBuf::from("main.kt"));
        assert_eq!((location.line, location.column), (2, 3));
        assert_eq!(WireSeverity::Error, WireSeverity::Error);
    }

    /// Runs the same `compile` logic as [`CompilerSession`] over an in-memory exchange.
    struct ExchangeExecutor<'a>(TestExchange<'a>);

    impl CompilerExecutor for ExchangeExecutor<'_> {
        fn compile(
            &mut self,
            request: CompileRequest,
        ) -> Result<CompilerExecutionResponse, anyhow::Error> {
            let result = self.0.call::<Compile>(&CompileParams::from(&request))?;
            Ok(CompilerExecutionResponse::from(result))
        }
    }

    #[test]
    fn runner_error_converts_into_anyhow_and_is_thread_safe() {
        fn assert_bounds<T: Send + Sync + 'static>() {}
        assert_bounds::<RunnerError>();

        let error = anyhow::Error::from(RunnerError::Failed {
            message: "boom".to_string(),
        });
        assert_eq!(error.to_string(), "The compiler runner failed: boom");
    }

    #[test]
    fn unsupported_java_error_names_the_runtime_and_how_to_fix_it() {
        let error = RunnerError::UnsupportedJava {
            java: PathBuf::from("/opt/jdk-17/bin/java"),
            version: "17.0.12".to_string(),
        };

        let message = error.to_string();

        assert!(message.contains("/opt/jdk-17/bin/java"), "{message}");
        assert!(message.contains("17.0.12"), "{message}");
        assert!(message.contains("Java 21"), "{message}");
        assert!(message.contains("JAVA_HOME"), "{message}");
    }

    #[test]
    fn quote_cuts_at_char_boundary() {
        assert_eq!(quote("abc"), "\"abc\"");
        assert_eq!(quote(&"a".repeat(201)), format!("\"{}…\"", "a".repeat(200)));
    }

    #[test]
    fn runner_with_missing_jar_exits_and_log_tail_has_reason() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lib = dir.path().join("dist/lib");
        std::fs::create_dir_all(&lib).expect("lib");
        std::fs::write(lib.join("kotlin-stdlib.klib"), "").expect("klib");
        let jar = lib.join("missing.jar");
        std::fs::write(&jar, "").expect("jar");
        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf()).expect("env");
        std::fs::remove_file(&jar).expect("remove jar");
        let log = dir.path().join("logs/runner.log");

        let mut session = CompilerSession::start_with_log(&env, &log).expect("start");
        let error = session
            .call::<Compile>(&params())
            .expect_err("runner must exit");

        match error {
            RunnerError::Exited { log_tail } => assert!(
                log_tail.contains("Invalid --compiler-classpath: not a file:"),
                "{log_tail}"
            ),
            other => panic!("expected Exited, got {other}"),
        }
        let _ = session.close();
    }

    #[test]
    fn kill_handle_ends_a_pending_call_with_exited() {
        let (_dir, log) = log_with("runner died\n");
        let mut child = Command::new("sleep")
            .arg("60")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn sleep");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let mut session = CompilerSession {
            child: ChildGuard::new(child),
            exchange: Exchange::new(BufReader::new(stdout), stdin, log),
        };
        let handle = session.kill_handle();
        let killer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            handle.kill();
        });

        let error = session.call::<Compile>(&params()).expect_err("killed");
        killer.join().expect("killer thread");

        assert!(matches!(error, RunnerError::Exited { .. }), "{error}");
    }

    #[test]
    fn end_to_end_compiles_js_when_kotlinc_sources_is_set() {
        let Some(sources) = std::env::var_os("KOTLINC_SOURCES") else {
            return;
        };
        let env = CompilerEnvironment::from_sources(PathBuf::from(sources)).expect("env");
        let out = tempfile::tempdir().expect("tempdir");
        let log_dir = tempfile::tempdir().expect("log dir");

        let started = Instant::now();
        let mut session = CompilerSession::start_with_log(&env, &log_dir.path().join("runner.log"))
            .expect("start");
        let result = compile_js(
            &mut session,
            &env,
            "fun main() {}",
            out.path(),
            &BTreeMap::new(),
        )
        .expect("pipeline");
        eprintln!("Run wall time: {:?}", started.elapsed());

        assert!(
            result.reports.iter().all(|report| !report.failed()),
            "{:?}",
            result.reports
        );
        // Without `-Xes-modules` among the args the compiler emits `main.js`, not `main.mjs`.
        let Some(OutputProgram::Js(js)) = result.output else {
            panic!("no JS output: {:?}", result.output);
        };
        assert!(js.entry.ends_with("build/js/main.js"), "{js:?}");

        let status = session.close().expect("close");
        assert!(status.success(), "{status}");
    }
}
