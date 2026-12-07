use std::time::Duration;

pub mod args_reader;
pub mod client;
mod connection;
pub mod error;
mod process;
pub mod proto;
pub mod service;
pub mod wire;

pub const DEFAULT_PORT: u16 = 50051;
pub const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(50);
