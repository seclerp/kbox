use kbox_core::CompilerId;

use crate::store::InstalledCompiler;

/// Chooses the compiler to select when kbox starts.
///
/// Precedence: local sources, then the saved choice if it is still installed, then the newest
/// installed stable release. Returns `None` when nothing can be used.
pub fn pick_startup_compiler(
    local: bool,
    saved: Option<&CompilerId>,
    installed: &[InstalledCompiler],
) -> Option<CompilerId> {
    if local {
        return Some(CompilerId::Local);
    }

    if let Some(CompilerId::Release(saved_version)) = saved
        && installed.iter().any(|c| &c.version == saved_version)
    {
        return Some(CompilerId::Release(saved_version.clone()));
    }

    installed
        .iter()
        .filter(|c| !c.version.is_prerelease())
        .map(|c| &c.version)
        .max()
        .map(|version| CompilerId::Release(version.clone()))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kbox_core::KotlinVersion;

    use super::*;

    fn version(s: &str) -> KotlinVersion {
        KotlinVersion::parse(s).expect("valid version")
    }

    fn installed(versions: &[&str]) -> Vec<InstalledCompiler> {
        versions
            .iter()
            .map(|v| InstalledCompiler {
                version: version(v),
                root: PathBuf::from(format!("/store/release-{v}")),
            })
            .collect()
    }

    fn release(s: &str) -> CompilerId {
        CompilerId::Release(version(s))
    }

    #[test]
    fn local_sources_win_over_everything() {
        let picked = pick_startup_compiler(true, Some(&release("2.1.0")), &installed(&["2.2.0"]));

        assert_eq!(picked, Some(CompilerId::Local));
    }

    #[test]
    fn saved_installed_release_is_used_without_local_sources() {
        let picked = pick_startup_compiler(
            false,
            Some(&release("2.1.0")),
            &installed(&["2.2.0", "2.1.0"]),
        );

        assert_eq!(picked, Some(release("2.1.0")));
    }

    #[test]
    fn saved_release_that_is_no_longer_installed_falls_back_to_newest_stable() {
        let picked = pick_startup_compiler(
            false,
            Some(&release("2.0.0")),
            &installed(&["2.1.0", "2.2.0"]),
        );

        assert_eq!(picked, Some(release("2.2.0")));
    }

    #[test]
    fn saved_local_without_local_sources_falls_back_to_newest_stable() {
        let picked = pick_startup_compiler(false, Some(&CompilerId::Local), &installed(&["2.1.0"]));

        assert_eq!(picked, Some(release("2.1.0")));
    }

    #[test]
    fn prerelease_is_never_chosen_as_fallback() {
        let picked = pick_startup_compiler(false, None, &installed(&["2.2.0-RC2"]));

        assert_eq!(picked, None);
    }

    #[test]
    fn newest_stable_is_chosen_when_nothing_is_saved() {
        let picked = pick_startup_compiler(false, None, &installed(&["2.2.0", "2.2.20", "2.1.0"]));

        assert_eq!(picked, Some(release("2.2.20")));
    }

    #[test]
    fn none_when_nothing_is_available() {
        let picked = pick_startup_compiler(false, None, &[]);

        assert_eq!(picked, None);
    }
}
