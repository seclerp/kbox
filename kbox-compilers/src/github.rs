use std::io::Read;
use std::time::Duration;

use kbox_core::KotlinVersion;
use serde::Deserialize;

use crate::error::CompilersError;

const GITHUB_API: &str = "https://api.github.com";
const REPO: &str = "JetBrains/kotlin";
const PAGE_SIZE: u32 = 100;
const MAX_PAGES: u32 = 5;

/// A Kotlin compiler release published on GitHub that can be downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRelease {
    pub version: KotlinVersion,
    pub prerelease: bool,
    pub zip_url: String,
    pub sha256_url: Option<String>,
    pub size: Option<u64>,
}

/// Source of Kotlin compiler releases. GitHub is the real implementation; tests inject a fake.
pub trait ReleaseSource: Send + Sync {
    fn list_releases(&self) -> Result<Vec<RemoteRelease>, CompilersError>;

    /// Opens a download stream and returns it with the content length when the server reports one.
    fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), CompilersError>;
}

/// Reads releases from the `JetBrains/kotlin` GitHub repository.
pub struct GitHubReleases {
    agent: ureq::Agent,
}

impl Default for GitHubReleases {
    fn default() -> Self {
        Self::new()
    }
}

impl GitHubReleases {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(600)))
            .user_agent(concat!("kbox/", env!("CARGO_PKG_VERSION")))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
        }
    }

    fn get_text(&self, url: &str) -> Result<String, CompilersError> {
        self.agent
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|error| CompilersError::network(error.to_string()))?
            .body_mut()
            .read_to_string()
            .map_err(|error| CompilersError::network(error.to_string()))
    }
}

impl ReleaseSource for GitHubReleases {
    fn list_releases(&self) -> Result<Vec<RemoteRelease>, CompilersError> {
        let mut releases = Vec::new();
        for page in 1..=MAX_PAGES {
            let url =
                format!("{GITHUB_API}/repos/{REPO}/releases?per_page={PAGE_SIZE}&page={page}");
            let body = self.get_text(&url)?;
            let entries: Vec<GitHubRelease> = serde_json::from_str(&body).map_err(|error| {
                CompilersError::network(format!("Unexpected response: {error}"))
            })?;

            let entry_count = entries.len();
            let parsed = parse_releases(entries);
            let page_has_supported = !parsed.is_empty();
            releases.extend(parsed);

            if entry_count < PAGE_SIZE as usize || !page_has_supported {
                break;
            }
        }
        releases.sort_by(|a, b| b.version.cmp(&a.version));
        Ok(releases)
    }

    fn open(&self, url: &str) -> Result<(Box<dyn Read + Send>, Option<u64>), CompilersError> {
        let response = self
            .agent
            .get(url)
            .call()
            .map_err(|error| CompilersError::network(error.to_string()))?;
        let length = response
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok());
        let reader = response.into_body().into_reader();
        Ok((Box::new(reader), length))
    }
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
}

/// Turns a page of GitHub releases into downloadable compiler releases.
///
/// Drafts, versions below 2.0 and releases without a `kotlin-compiler-<ver>.zip` asset are skipped.
fn parse_releases(entries: Vec<GitHubRelease>) -> Vec<RemoteRelease> {
    entries
        .into_iter()
        .filter(|entry| !entry.draft)
        .filter_map(|entry| {
            let version = KotlinVersion::parse(&entry.tag_name)?;
            if !version.is_supported() {
                return None;
            }

            let zip_name = format!("kotlin-compiler-{version}.zip");
            let zip = entry.assets.iter().find(|asset| asset.name == zip_name)?;
            let sha256_name = format!("{zip_name}.sha256");
            let sha256 = entry.assets.iter().find(|asset| asset.name == sha256_name);

            Some(RemoteRelease {
                prerelease: entry.prerelease || version.is_prerelease(),
                version,
                zip_url: zip.browser_download_url.clone(),
                sha256_url: sha256.map(|asset| asset.browser_download_url.clone()),
                size: zip.size,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/releases-page.json");

    fn parse_fixture() -> Vec<RemoteRelease> {
        let entries: Vec<GitHubRelease> = serde_json::from_str(FIXTURE).expect("fixture json");
        let mut releases = parse_releases(entries);
        releases.sort_by(|a, b| b.version.cmp(&a.version));
        releases
    }

    #[test]
    fn keeps_supported_releases_with_compiler_zip() {
        let versions: Vec<String> = parse_fixture()
            .iter()
            .map(|release| release.version.to_string())
            .collect();

        assert_eq!(versions, vec!["2.2.20", "2.2.0", "2.2.0-RC2", "2.0.0"]);
    }

    #[test]
    fn excludes_drafts_old_versions_and_missing_zip() {
        let releases = parse_fixture();

        assert!(releases.iter().all(|r| r.version.is_supported()));
        assert!(releases.iter().all(|r| r.version.to_string() != "1.9.25"));
        assert!(releases.iter().all(|r| r.version.to_string() != "2.3.0"));
        assert!(releases.iter().all(|r| r.version.to_string() != "2.1.0"));
    }

    #[test]
    fn keeps_prerelease_flag_and_checksum_url() {
        let releases = parse_fixture();

        let rc = releases
            .iter()
            .find(|r| r.version.to_string() == "2.2.0-RC2")
            .expect("rc release");
        assert!(rc.prerelease);
        assert!(rc.sha256_url.is_some());

        let stable = releases
            .iter()
            .find(|r| r.version.to_string() == "2.2.0")
            .expect("stable release");
        assert!(!stable.prerelease);
        assert_eq!(stable.size, Some(81_000_000));
    }
}
