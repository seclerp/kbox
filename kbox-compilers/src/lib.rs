//! Discovers, downloads and installs Kotlin compiler releases.
//!
//! This crate is UI-agnostic: all operations are blocking and report progress through callbacks,
//! with a shared cancel flag. Callers run them on background threads.

mod environment;
mod error;
mod github;
mod install;
mod startup;
mod store;

pub use environment::resolve_environment;
pub use error::CompilersError;
pub use github::{GitHubReleases, ReleaseSource, RemoteRelease};
pub use install::{DownloadProgress, install_release};
pub use startup::pick_startup_compiler;
pub use store::{CompilerStore, InstalledCompiler};
