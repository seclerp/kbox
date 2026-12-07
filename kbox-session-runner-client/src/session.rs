//! A compiler session: one short-lived runner JVM that serves JSON-line requests over its
//! stdin/stdout (see [`crate::wire`]).
//!
//! [`CompilerSession::start`] spawns the runner and returns immediately: requests are buffered
//! by the pipe while the JVM boots. [`CompilerSession::close`] drops stdin, which makes the
//! runner exit, and waits for it. Dropping the session instead kills the runner.

use crate::process::{read_log_tail, resolve_binary};
use crate::wire::{Compile, CompileParams, ReplyEnvelope, RequestEnvelope, RunnerMethod};
use kbox_core::compiler::{CompileRequest, CompileResponse, CompilerExecutor};
use kbox_core::compiler_env::CompilerEnvironment;
use kbox_core::paths;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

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
        }
    }
}

impl std::error::Error for RunnerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn(error) | Self::Io(error) => Some(error),
            Self::Exited { .. } | Self::Protocol { .. } | Self::Failed { .. } => None,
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

impl<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin> Exchange<R, W> {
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

    async fn call<M: RunnerMethod>(
        &mut self,
        params: &M::Params,
    ) -> Result<M::Result, RunnerError> {
        let id = self.next_id;
        self.next_id += 1;

        let mut line = serde_json::to_string(&RequestEnvelope {
            id,
            method: M::METHOD,
            params,
        })
        .map_err(|error| RunnerError::Io(io::Error::new(io::ErrorKind::InvalidData, error)))?;
        line.push('\n');

        if let Err(error) = self.write_line(&line).await {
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
            .await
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

    async fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.writer.write_all(line.as_bytes()).await?;
        self.writer.flush().await
    }
}

/// The first [`MAX_QUOTED_CHARS`] characters of `line`, quoted; cut at a char boundary.
fn quote(line: &str) -> String {
    match line.char_indices().nth(MAX_QUOTED_CHARS) {
        Some((end, _)) => format!("\"{}…\"", &line[..end]),
        None => format!("\"{line}\""),
    }
}

/// A running compiler runner process and the exchange over its stdin/stdout.
#[derive(Debug)]
pub struct CompilerSession {
    child: Child,
    exchange: Exchange<BufReader<ChildStdout>, ChildStdin>,
}

impl<R, W> fmt::Debug for Exchange<R, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Exchange")
            .field("next_id", &self.next_id)
            .field("log_path", &self.log_path)
            .finish_non_exhaustive()
    }
}

impl CompilerSession {
    /// Starts a runner for `env`'s compiler jars; its stderr is appended to the session runner log.
    ///
    /// Doesn't wait for the runner to boot: requests queue in the pipe until it reads them.
    pub async fn start(env: &CompilerEnvironment) -> Result<Self, RunnerError> {
        Self::start_with_log(env, &paths::session_runner_log_path()).await
    }

    async fn start_with_log(
        env: &CompilerEnvironment,
        log_path: &Path,
    ) -> Result<Self, RunnerError> {
        let binary = resolve_binary().map_err(RunnerError::Spawn)?;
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

        let mut child = Command::new(binary)
            .arg("--compiler-classpath")
            .arg(classpath)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(log_file))
            .kill_on_drop(true)
            .spawn()
            .map_err(RunnerError::Spawn)?;

        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(RunnerError::Spawn(io::Error::other(
                "runner stdin/stdout were not piped",
            )));
        };

        Ok(Self {
            child,
            exchange: Exchange::new(BufReader::new(stdout), stdin, log_path.to_path_buf()),
        })
    }

    /// Sends one request and waits for its reply.
    pub async fn call<M: RunnerMethod>(
        &mut self,
        params: &M::Params,
    ) -> Result<M::Result, RunnerError> {
        self.exchange.call::<M>(params).await
    }

    /// Closes the runner's stdin, which makes it exit, and waits for it.
    pub async fn close(self) -> Result<ExitStatus, RunnerError> {
        let Self {
            mut child,
            exchange,
        } = self;
        drop(exchange);
        child.wait().await.map_err(RunnerError::Io)
    }
}

impl CompilerExecutor for CompilerSession {
    async fn compile(&mut self, request: CompileRequest) -> Result<CompileResponse, anyhow::Error> {
        let params = CompileParams::from(&request);
        let result = self.call::<Compile>(&params).await?;
        Ok(CompileResponse::from(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::WireSeverity;
    use kbox_core::compiler::{CompilerTarget, DiagnosticSeverity, compile_js};
    use std::collections::BTreeMap;
    use std::time::Instant;
    use tokio::io::{DuplexStream, duplex};
    use tokio::task::JoinHandle;

    type TestExchange = Exchange<BufReader<DuplexStream>, DuplexStream>;

    const RESULT_BODY: &str = r#"{"exitCode":0,"diagnostics":[],"stdout":"ok","timeMs":5}"#;

    fn result_line(id: u32) -> String {
        format!(r#"{{"id":{id},"result":{RESULT_BODY}}}"#)
    }

    /// An exchange wired to a fake runner that answers each request line with the next
    /// scripted reply, then hangs up. The task returns the request lines it saw.
    fn fake_runner(
        replies: Vec<String>,
        log_path: PathBuf,
    ) -> (TestExchange, JoinHandle<Vec<String>>) {
        let (client_writer, runner_reader) = duplex(64 * 1024);
        let (mut runner_writer, client_reader) = duplex(64 * 1024);
        let task = tokio::spawn(async move {
            let mut reader = BufReader::new(runner_reader);
            let mut seen = Vec::new();
            for reply in replies {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                seen.push(line.trim_end().to_string());
                runner_writer
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
            }
            seen
        });
        (
            Exchange::new(BufReader::new(client_reader), client_writer, log_path),
            task,
        )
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

    #[tokio::test]
    async fn sequential_calls_use_ids_one_and_two() {
        let (_dir, log) = log_with("log\n");
        let (mut exchange, runner) = fake_runner(vec![result_line(1), result_line(2)], log);

        let first = exchange.call::<Compile>(&params()).await.expect("first");
        let second = exchange.call::<Compile>(&params()).await.expect("second");

        assert_eq!(first.stdout, "ok");
        assert_eq!(first.time_ms, 5);
        assert_eq!(second.exit_code, 0);
        let seen = runner.await.unwrap();
        assert_eq!(
            seen,
            [
                r#"{"id":1,"method":"compile","params":{"target":"JS","args":["a.kt"]}}"#,
                r#"{"id":2,"method":"compile","params":{"target":"JS","args":["a.kt"]}}"#,
            ]
        );
    }

    #[tokio::test]
    async fn error_reply_is_failed() {
        let (_dir, log) = log_with("");
        let reply = r#"{"id":1,"error":{"message":"boom"}}"#.to_string();
        let (mut exchange, _runner) = fake_runner(vec![reply], log);

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        assert!(matches!(&error, RunnerError::Failed { message } if message == "boom"));
        assert!(error.to_string().contains("boom"));
    }

    #[tokio::test]
    async fn mismatched_id_is_protocol_error() {
        let (_dir, log) = log_with("");
        let (mut exchange, _runner) = fake_runner(vec![result_line(7)], log);

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        assert!(matches!(error, RunnerError::Protocol { .. }), "{error}");
    }

    #[tokio::test]
    async fn invalid_utf8_reply_is_protocol_error() {
        let (_dir, log) = log_with("");
        let reply: &[u8] = b"stray \xff bytes\n";
        let mut exchange = Exchange::new(BufReader::new(reply), tokio::io::sink(), log);

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        assert!(
            matches!(&error, RunnerError::Protocol { reason, .. } if reason.contains("stray")),
            "{error}"
        );
    }

    #[tokio::test]
    async fn result_and_error_together_is_protocol_error() {
        let (_dir, log) = log_with("");
        let reply = format!(r#"{{"id":1,"result":{RESULT_BODY},"error":{{"message":"x"}}}}"#);
        let (mut exchange, _runner) = fake_runner(vec![reply], log);

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        assert!(matches!(error, RunnerError::Protocol { .. }), "{error}");
    }

    #[tokio::test]
    async fn neither_result_nor_error_is_protocol_error() {
        let (_dir, log) = log_with("");
        let (mut exchange, _runner) = fake_runner(vec![r#"{"id":1}"#.to_string()], log);

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        assert!(matches!(error, RunnerError::Protocol { .. }), "{error}");
    }

    #[tokio::test]
    async fn garbage_line_is_protocol_error_quoting_it() {
        let (_dir, log) = log_with("runner log line\n");
        let (mut exchange, _runner) =
            fake_runner(vec!["hello from a stray println".to_string()], log);

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        match &error {
            RunnerError::Protocol { reason, log_tail } => {
                assert!(reason.contains("hello from a stray println"), "{reason}");
                assert!(log_tail.contains("runner log line"));
            }
            other => panic!("expected Protocol, got {other}"),
        }
        assert!(error.to_string().contains("runner log line"));
    }

    #[tokio::test]
    async fn long_garbage_quote_is_truncated_at_200_chars() {
        let (_dir, log) = log_with("");
        let garbage = "é".repeat(1000);
        let (mut exchange, _runner) = fake_runner(vec![garbage], log);

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        match error {
            RunnerError::Protocol { reason, .. } => {
                assert_eq!(reason.matches('é').count(), 200, "{reason}");
            }
            other => panic!("expected Protocol, got {other}"),
        }
    }

    #[tokio::test]
    async fn eof_before_reply_is_exited_with_log_tail() {
        let (_dir, log) = log_with("died: out of memory\n");
        let (mut exchange, runner) = fake_runner(vec![], log);
        runner.await.unwrap();

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        match error {
            RunnerError::Exited { log_tail } => assert!(log_tail.contains("out of memory")),
            other => panic!("expected Exited, got {other}"),
        }
    }

    #[tokio::test]
    async fn eof_on_read_side_is_exited() {
        let (_dir, log) = log_with("");
        let (client_writer, _runner_reader) = duplex(1024);
        let (runner_writer, client_reader) = duplex(1024);
        drop(runner_writer);
        let mut exchange = Exchange::new(BufReader::new(client_reader), client_writer, log);

        let error = exchange
            .call::<Compile>(&params())
            .await
            .expect_err("error");

        assert!(matches!(error, RunnerError::Exited { .. }), "{error}");
    }

    #[tokio::test]
    async fn executor_maps_result_into_response() {
        let (_dir, log) = log_with("");
        let reply = r#"{"id":1,"result":{"exitCode":1,"diagnostics":[{"severity":"ERROR","message":"bad","location":{"path":"main.kt","line":2,"column":3,"lineEnd":2,"columnEnd":4}}],"stdout":"out","timeMs":42}}"#.to_string();
        let (exchange, _runner) = fake_runner(vec![reply], log);
        let mut executor = ExchangeExecutor(exchange);

        let response = executor
            .compile(CompileRequest {
                compiler_target: CompilerTarget::Js,
                args: vec!["a.kt".to_string()],
            })
            .await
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
    struct ExchangeExecutor(TestExchange);

    impl CompilerExecutor for ExchangeExecutor {
        async fn compile(
            &mut self,
            request: CompileRequest,
        ) -> Result<CompileResponse, anyhow::Error> {
            let result = self
                .0
                .call::<Compile>(&CompileParams::from(&request))
                .await?;
            Ok(CompileResponse::from(result))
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
    fn quote_cuts_at_char_boundary() {
        assert_eq!(quote("abc"), "\"abc\"");
        assert_eq!(quote(&"a".repeat(201)), format!("\"{}…\"", "a".repeat(200)));
    }

    #[tokio::test]
    async fn runner_with_missing_jar_exits_and_log_tail_has_reason() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lib = dir.path().join("dist/lib");
        std::fs::create_dir_all(&lib).expect("lib");
        std::fs::write(lib.join("kotlin-stdlib.klib"), "").expect("klib");
        let jar = lib.join("missing.jar");
        std::fs::write(&jar, "").expect("jar");
        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf()).expect("env");
        std::fs::remove_file(&jar).expect("remove jar");
        let log = dir.path().join("logs/runner.log");

        let mut session = CompilerSession::start_with_log(&env, &log)
            .await
            .expect("start");
        let error = session
            .call::<Compile>(&params())
            .await
            .expect_err("runner must exit");

        match error {
            RunnerError::Exited { log_tail } => assert!(
                log_tail.contains("Invalid --compiler-classpath: not a file:"),
                "{log_tail}"
            ),
            other => panic!("expected Exited, got {other}"),
        }
        let _ = session.close().await;
    }

    #[tokio::test]
    async fn end_to_end_compiles_js_when_kotlinc_sources_is_set() {
        let Some(sources) = std::env::var_os("KOTLINC_SOURCES") else {
            return;
        };
        let env = CompilerEnvironment::from_sources(PathBuf::from(sources)).expect("env");
        let out = tempfile::tempdir().expect("tempdir");
        let log_dir = tempfile::tempdir().expect("log dir");

        let started = Instant::now();
        let mut session = CompilerSession::start_with_log(&env, &log_dir.path().join("runner.log"))
            .await
            .expect("start");
        let response = compile_js(
            &mut session,
            &env,
            "fun main() {}".to_string(),
            out.path(),
            &BTreeMap::new(),
        )
        .await
        .expect("pipeline");
        eprintln!("Run wall time: {:?}", started.elapsed());

        assert_eq!(response.klib.exit_code, 0, "{:?}", response.klib);
        let js = response.js.expect("js stage ran");
        assert_eq!(js.exit_code, 0, "{js:?}");
        // Without `-Xes-modules` among the args the compiler emits `main.js`, not `main.mjs`.
        assert!(out.path().join("build/js/main.js").exists(), "{js:?}");

        let status = session.close().await.expect("close");
        assert!(status.success(), "{status}");
    }
}
