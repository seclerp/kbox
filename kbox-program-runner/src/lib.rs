//! Runs compiled programs and streams their output.
//!
//! [`run`] is the one place that picks how a program runs: Node.js for JS and Wasm, Java for
//! the JVM.

mod java;
mod node;
mod process;

use std::fmt;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use async_channel::Sender;
use kbox_core::OutputProgram;

/// One piece of a running program's output, in arrival order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutput {
    Stdout(String),
    Stderr(String),
    /// The program ended; `None` when it was terminated by a signal.
    Exited(Option<i32>),
}

/// Why a program didn't start, ready for the run-failure notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    pub title: String,
    pub message: String,
}

impl RunError {
    fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.title, self.message)
    }
}

impl std::error::Error for RunError {}

/// Handle to a started program: feeds its stdin and stops it.
pub trait RunControl: Send {
    fn write_stdin(&mut self, text: &str) -> std::io::Result<()>;

    /// Hands over the program's stdin, or `None` when it is already taken.
    ///
    /// Dropping it closes the program's stdin, so a program that reads to the end can finish.
    /// Writes block while the program doesn't read; [`Self::kill`] ends them.
    /// [`Self::write_stdin`] fails from then on.
    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>>;

    /// Stops the program. Its [`RunOutput::Exited`] still arrives afterwards.
    fn kill(&mut self);
}

/// A started program: its control handle and how the console names it.
pub struct Running {
    pub control: Box<dyn RunControl>,
    /// Short name for messages: the tool and its last argument, e.g. `node main.mjs`.
    pub label: String,
    /// The full command line, e.g. `node --enable-source-maps main.mjs`.
    pub command_line: String,
}

impl fmt::Debug for Running {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Running")
            .field("label", &self.label)
            .field("command_line", &self.command_line)
            .finish_non_exhaustive()
    }
}

/// Starts a compiled program: [`run`], or a fake in tests.
pub type RunFn = Arc<
    dyn Fn(&OutputProgram, Option<&Path>, Sender<RunOutput>) -> Result<Running, RunError>
        + Send
        + Sync,
>;

/// Starts `output`, streaming what it prints and its exit to `out`.
///
/// `jvm_stdlib` is the compiler's `kotlin-stdlib.jar`, which JVM programs run against.
///
/// # Errors
///
/// Returns why the program didn't start.
pub fn run(
    output: &OutputProgram,
    jvm_stdlib: Option<&Path>,
    out: Sender<RunOutput>,
) -> Result<Running, RunError> {
    match output {
        OutputProgram::Js(js) => node::run_js(js, out),
        OutputProgram::Jvm(jvm) => java::run_jvm(jvm, jvm_stdlib, out),
    }
}
