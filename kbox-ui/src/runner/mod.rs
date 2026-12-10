//! Runs a compiled Kotlin/JS program and streams its output.
//!
//! [`JsRunner`] is the seam between a session and the running process: the desktop build runs
//! [`NodeRunner`], and a web build can implement the same trait on top of a browser worker.

mod node;

use std::path::Path;

pub use node::NodeRunner;

/// One piece of a running program's output, in arrival order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutput {
    Stdout(String),
    Stderr(String),
    /// The program ended; `None` when it was terminated by a signal.
    Exited(Option<i32>),
}

/// Why a program could not be started.
#[derive(Debug)]
pub enum RunError {
    /// The Node.js executable could not be found.
    NodeNotFound,
    /// Starting the process failed for another reason.
    Spawn(std::io::Error),
}

/// Handle to a started program: feeds its stdin and stops it.
pub trait RunControl: Send {
    fn write_stdin(&mut self, text: &str) -> std::io::Result<()>;

    /// Stops the program. Its [`RunOutput::Exited`] still arrives afterwards.
    fn kill(&mut self);
}

/// Runs compiled Kotlin/JS entry files.
pub trait JsRunner: Send + Sync {
    /// Short name for messages, e.g. `node main.mjs`.
    fn label(&self, entry: &Path) -> String;

    /// The command line shown in the console, e.g. `node --enable-source-maps main.mjs`.
    fn command_line(&self, entry: &Path) -> String;

    /// Starts `entry`. Output and the final exit are sent to `output`.
    fn start(
        &self,
        entry: &Path,
        output: async_channel::Sender<RunOutput>,
    ) -> Result<Box<dyn RunControl>, RunError>;
}
