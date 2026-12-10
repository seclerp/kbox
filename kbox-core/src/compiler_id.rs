use std::fmt;
use std::str::FromStr;

use anyhow::{Error, anyhow};
use semver::Version;

/// A Kotlin compiler version such as `2.2.0` or `2.2.0-RC2`, ordered by the semver rules.
///
/// Pre-releases sort before the matching release: `2.2.0-RC2 < 2.2.0 < 2.2.10`. Pre-release
/// labels compare as text, so a tenth candidate `RC10` would sort before `RC2`; no Kotlin release
/// has had that many Betas or RCs so far.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KotlinVersion(Version);

impl KotlinVersion {
    /// Parses `2.2.0`, `v2.2.0` or `2.2.0-RC2`. Returns `None` for anything else, including
    /// versions with build metadata (`+...`).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let version = Version::parse(s.strip_prefix('v').unwrap_or(s)).ok()?;
        version.build.is_empty().then_some(Self(version))
    }

    /// Returns `true` for versions 2.0 and newer, the minimum supported by kbox.
    pub fn is_supported(&self) -> bool {
        self.0.major >= 2
    }

    pub fn is_prerelease(&self) -> bool {
        !self.0.pre.is_empty()
    }
}

impl fmt::Display for KotlinVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Identifies a compiler kbox can compile with: local sources or a release.
///
/// Displayed and parsed as `local` or `release:<version>`, for example `release:2.2.0`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CompilerId {
    Local,
    Release(KotlinVersion),
}

impl fmt::Display for CompilerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompilerId::Local => write!(f, "local"),
            CompilerId::Release(version) => write!(f, "release:{version}"),
        }
    }
}

impl FromStr for CompilerId {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "local" {
            return Ok(CompilerId::Local);
        }

        let version = s
            .strip_prefix("release:")
            .ok_or_else(|| anyhow!("Unknown compiler id: {s}"))?;
        let version = KotlinVersion::parse(version)
            .ok_or_else(|| anyhow!("Invalid Kotlin version in compiler id: {s}"))?;
        Ok(CompilerId::Release(version))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(s: &str) -> KotlinVersion {
        KotlinVersion::parse(s).expect("valid version")
    }

    #[test]
    fn parses_release_and_prerelease_versions() {
        assert_eq!(version("2.2.0").to_string(), "2.2.0");
        assert_eq!(version("v2.2.20").to_string(), "2.2.20");
        assert_eq!(version("2.2.0-RC2").to_string(), "2.2.0-RC2");
        assert!(version("2.2.0-RC2").is_prerelease());
        assert!(!version("2.2.0").is_prerelease());
    }

    #[test]
    fn rejects_malformed_versions() {
        for s in [
            "", "2", "2.2", "2.x.0", "2.2.0.1", "2.2.0-", "2.2.0+1", "latest",
        ] {
            assert_eq!(KotlinVersion::parse(s), None, "input: {s}");
        }
    }

    #[test]
    fn gates_versions_below_2_0() {
        assert!(!version("1.9.25").is_supported());
        assert!(version("2.0.0").is_supported());
        assert!(version("2.0.0-RC").is_supported());
    }

    #[test]
    fn orders_prereleases_before_release() {
        assert!(version("2.2.0-RC2") < version("2.2.0"));
        assert!(version("2.2.0") < version("2.2.10"));
        assert!(version("2.2.0-Beta2") < version("2.2.0-RC"));
        assert!(version("2.2.0-RC") < version("2.2.0-RC2"));
        assert!(version("2.1.0-Beta1") < version("2.2.0-RC"));
        assert!(version("2.0.0") < version("2.0.1"));

        let mut versions = vec![version("2.2.10"), version("2.2.0"), version("2.2.0-RC2")];
        versions.sort();
        assert_eq!(
            versions,
            vec![version("2.2.0-RC2"), version("2.2.0"), version("2.2.10")]
        );
    }

    /// Semver compares labels that contain letters as text, so `RC10` sorts before `RC2`.
    #[test]
    fn compares_prerelease_labels_as_text() {
        assert!(version("2.2.0-RC10") < version("2.2.0-RC2"));
    }

    #[test]
    fn compiler_id_round_trips_through_string() {
        let ids = [
            CompilerId::Local,
            CompilerId::Release(version("2.2.0")),
            CompilerId::Release(version("2.3.0-RC")),
        ];
        for id in ids {
            let text = id.to_string();
            assert_eq!(text.parse::<CompilerId>().expect("parse id"), id);
        }
        assert_eq!(
            CompilerId::Release(version("2.2.0")).to_string(),
            "release:2.2.0"
        );
    }

    #[test]
    fn compiler_id_rejects_unknown_forms() {
        assert!("remote".parse::<CompilerId>().is_err());
        assert!("release:".parse::<CompilerId>().is_err());
        assert!("release:not-a-version".parse::<CompilerId>().is_err());
    }
}
