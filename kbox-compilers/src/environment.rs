use std::path::Path;

use anyhow::anyhow;
use kbox_core::{CompilerEnvironment, CompilerId};

use crate::store::InstalledCompiler;

/// Resolves the files of the compiler `id` names.
///
/// `local_sources` is the Kotlin checkout behind [`CompilerId::Local`]; releases come from
/// `installed`.
///
/// # Errors
///
/// Returns an error when no local checkout is configured, the release isn't installed, or its
/// files are incomplete.
pub fn resolve_environment(
    id: &CompilerId,
    local_sources: Option<&Path>,
    installed: &[InstalledCompiler],
) -> Result<CompilerEnvironment, anyhow::Error> {
    match id {
        CompilerId::Local => {
            let sources =
                local_sources.ok_or_else(|| anyhow!("Local Kotlin sources are not configured"))?;
            CompilerEnvironment::from_sources(sources.to_path_buf())
        }
        CompilerId::Release(version) => {
            let compiler = installed
                .iter()
                .find(|compiler| &compiler.version == version)
                .ok_or_else(|| anyhow!("Kotlin {version} is not installed"))?;
            CompilerEnvironment::from_dist(compiler.root.clone())
        }
    }
}
