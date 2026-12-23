//! Talks to the real `kbox-mcp` process over its stdin and stdout.
//!
//! Tests that compile need `KOTLINC_SOURCES`, like the workspace's other real-compiler tests.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// How long the server may take for one reply, including a real compile.
const REPLY_TIMEOUT: Duration = Duration::from_secs(120);

/// How long the server may take to exit or to stop a child process.
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);

/// A `kbox-mcp` process after the MCP handshake.
struct Server {
    process: Child,
    stdin: Option<ChildStdin>,
    /// Every line of the server's stdout. Closed when stdout closes.
    lines: Receiver<String>,
    next_id: u64,
    _data: tempfile::TempDir,
}

impl Server {
    fn start() -> Self {
        let data = tempfile::tempdir().expect("tempdir");
        let mut process = Command::new(env!("CARGO_BIN_EXE_kbox-mcp"))
            .env("KBOX_LOG", data.path().join("kbox.log"))
            .env("KBOX_SESSION_RUNNER_LOG", data.path().join("runner.log"))
            .env("KBOX_COMPILERS_DIR", data.path().join("compilers"))
            .env(
                "KBOX_SELECTED_COMPILER_VERSION_FILE",
                data.path().join("selected"),
            )
            .env_remove("KOTLINC_SOURCES")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("kbox-mcp starts");
        let stdin = process.stdin.take();
        let stdout = BufReader::new(process.stdout.take().expect("piped stdout"));
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Self {
            process,
            stdin,
            lines,
            next_id: 0,
            _data: data,
        };
        let id = server.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            }),
        );
        let reply = server.reply(id);
        assert_eq!(reply["result"]["serverInfo"]["name"], "kbox", "{reply}");
        server.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        server
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{message}").expect("write a message");
        stdin.flush().expect("flush a message");
    }

    fn request(&mut self, method: &str, params: &Value) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// The reply to request `id`. Fails on any line that isn't JSON-RPC.
    fn reply(&self, id: u64) -> Value {
        let deadline = Instant::now() + REPLY_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(left).expect("a reply in time");
            let message: Value = serde_json::from_str(&line).expect("stdout carries only JSON");
            assert_eq!(message["jsonrpc"], "2.0", "{line}");
            if message["id"] == id {
                return message;
            }
        }
    }

    fn call(&mut self, tool: &str, args: &Value) -> Value {
        let id = self.request("tools/call", &json!({ "name": tool, "arguments": args }));
        self.reply(id)["result"].take()
    }

    /// The structured result of a call that must not fail.
    fn structured(&mut self, tool: &str, args: &Value) -> Value {
        let mut result = self.call(tool, args);
        assert_ne!(result["isError"], true, "{result}");
        result["structuredContent"].take()
    }

    fn wait_for_exit(&mut self) {
        wait_until("kbox-mcp exits", || {
            self.process.try_wait().expect("exit status").is_some()
        });
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + EXIT_TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// The checkout to compile with, or `None` to skip the test.
fn kotlin_checkout() -> Option<String> {
    let path = PathBuf::from(std::env::var_os("KOTLINC_SOURCES")?);
    Some(path.to_str().expect("UTF-8 path").to_owned())
}

#[test]
fn answers_on_stdout_only_and_exits_with_its_client() {
    let mut server = Server::start();

    let compilers = server.structured("list_compilers", &json!({}));
    assert_eq!(compilers["compilers"], json!([]));

    server.stdin = None;
    server.wait_for_exit();
    assert_eq!(
        server.lines.recv_timeout(EXIT_TIMEOUT),
        Err(RecvTimeoutError::Disconnected),
        "nothing is printed on the way out"
    );
}

#[test]
fn runs_modules_on_the_jvm_and_js_with_a_checkout_named_by_the_call() {
    let Some(compiler) = kotlin_checkout() else {
        return;
    };
    let code = "\
// MODULE: library
// FILE: Greeting.kt
fun greeting(name: String) = \"Hello, $name\"
// MODULE: main(library)
// FILE: main.kt
fun main() { println(greeting(readln())) }
";
    let mut server = Server::start();
    for target in ["jvm", "js"] {
        // Kotlin/JS has no usable `readln` on Node.js.
        let code = match target {
            "js" => code.replace("readln()", "\"kbox\""),
            _ => code.to_owned(),
        };
        let report = server.structured(
            "run",
            &json!({ "code": code, "target": target, "compiler": compiler, "stdin": "kbox\n" }),
        );

        assert_eq!(report["status"], "success", "{report}");
        assert_eq!(report["program"]["stdout"], "Hello, kbox\n", "{report}");
        assert_eq!(report["program"]["exit_code"], 0, "{report}");
        let output_dir = PathBuf::from(report["output_dir"].as_str().expect("output_dir"));
        let artifacts = report["artifacts"].as_array().expect("artifacts");
        assert!(!artifacts.is_empty(), "{report}");
        for artifact in artifacts {
            let path = output_dir.join(artifact.as_str().expect("artifact path"));
            assert!(path.is_file(), "{}", path.display());
        }
    }
}

#[test]
fn a_compile_error_is_a_result_that_points_at_the_source() {
    let Some(compiler) = kotlin_checkout() else {
        return;
    };
    let mut server = Server::start();

    let report = server.structured(
        "compile",
        &json!({
            "code": "fun main() {\n    println(missing)\n}\n",
            "target": "jvm",
            "compiler": compiler,
        }),
    );

    assert_eq!(report["status"], "compile_error", "{report}");
    let error = report["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .find(|diagnostic| diagnostic["severity"] == "error")
        .expect("an error");
    assert_eq!(error["line"], 2, "{error}");
    assert!(
        error["message"]
            .as_str()
            .expect("message")
            .contains("missing")
    );
    let file = error["file"].as_str().expect("file");
    assert!(file.starts_with("sources"), "{file}");
}

#[test]
fn compiler_args_come_from_the_named_checkout() {
    let Some(compiler) = kotlin_checkout() else {
        return;
    };
    let mut server = Server::start();

    let list = server.structured(
        "list_compiler_args",
        &json!({ "target": "jvm", "compiler": compiler, "query": "JVM-TARGET" }),
    );

    let args = list["args"].as_array().expect("args");
    assert!(
        args.iter().any(|arg| arg["name"] == "-jvm-target"),
        "{list}"
    );
}

/// Checks that no compiler or program outlives the call that started it.
#[cfg(unix)]
mod leftovers {
    use super::*;

    /// The compiler process `server` started. Its `java -version` probe doesn't count.
    fn compiler_process(server: &Server) -> Option<String> {
        let output = Command::new("pgrep")
            .args(["-P", &server.process.id().to_string()])
            .args(["-f", "compiler-classpath"])
            .output()
            .expect("pgrep runs");
        let text = String::from_utf8(output.stdout).expect("pids");
        text.lines().next().map(str::to_owned)
    }

    fn is_running(process: &str) -> bool {
        Command::new("kill")
            .args(["-0", process])
            .stderr(Stdio::null())
            .status()
            .expect("kill runs")
            .success()
    }

    #[test]
    fn a_cancelled_compile_kills_the_compiler() {
        let Some(compiler) = kotlin_checkout() else {
            return;
        };
        let mut server = Server::start();
        let id = server.request(
            "tools/call",
            &json!({
                "name": "compile",
                "arguments": { "code": "fun main() {}", "target": "js", "compiler": compiler },
            }),
        );
        let mut child = None;
        wait_until("the compiler starts", || {
            child = compiler_process(&server);
            child.is_some()
        });
        let child = child.expect("found above");

        server.send(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled",
            "params": { "requestId": id },
        }));

        wait_until("the compiler is killed", || !is_running(&child));
        // The server is still there for the next call.
        server.structured("list_compilers", &json!({}));
    }

    #[test]
    fn a_stopped_server_kills_the_running_program() {
        let Some(compiler) = kotlin_checkout() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = dir.path().join("started");
        let code = format!(
            "fun main() {{ java.io.File(\"{}\").writeText(ProcessHandle.current().pid().toString()); while (true) Thread.sleep(1000) }}",
            marker.display()
        );
        let mut server = Server::start();
        server.request(
            "tools/call",
            &json!({
                "name": "run",
                "arguments": {
                    "code": code, "target": "jvm", "compiler": compiler, "timeout_secs": 600,
                },
            }),
        );
        let deadline = Instant::now() + REPLY_TIMEOUT;
        let program = loop {
            match std::fs::read_to_string(&marker) {
                Ok(pid) if !pid.is_empty() => break pid,
                _ => assert!(Instant::now() < deadline, "the program must start"),
            }
            thread::sleep(Duration::from_millis(50));
        };
        assert!(is_running(&program));

        let server_id = server.process.id().to_string();
        Command::new("kill")
            .args(["-TERM", &server_id])
            .status()
            .expect("kill runs");

        server.wait_for_exit();
        wait_until("the program is killed", || !is_running(&program));
    }
}
