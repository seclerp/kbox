//! Client side of the compiler runner: starts a short-lived runner JVM per session and talks to
//! it over stdin/stdout JSON lines.

pub mod args_reader;
pub mod jar;
mod java;
mod process;
pub mod session;
pub mod wire;
