//! Picks the compiler a tool call asks for, and lists the ones it can ask for.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context as _, Error, anyhow, bail};
use kbox_compilers::{
    CompilerStore, ReleaseSource, RemoteRelease, pick_startup_compiler, resolve_environment,
};
use kbox_core::{CompilerEnvironment, CompilerId, CompilerTarget, KotlinVersion};
use schemars::JsonSchema;
use serde::Serialize;

use crate::report::plain_integer;

/// The `compiler` parameter of a tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Choice {
    /// The checkout kbox-mcp was started with, or a release.
    Id(CompilerId),
    /// A Kotlin checkout named by the call.
    Checkout(PathBuf),
}

impl FromStr for Choice {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let text = text.trim();
        if Path::new(text).is_absolute() {
            return Ok(Self::Checkout(PathBuf::from(text)));
        }
        if let Some(version) = KotlinVersion::parse(text) {
            return Ok(Self::Id(CompilerId::Release(version)));
        }
        if let Ok(id) = text.parse() {
            return Ok(Self::Id(id));
        }
        if text.contains(['/', '\\']) || text.starts_with(['.', '~']) {
            bail!("The compiler path must be absolute, got `{text}`");
        }
        bail!(
            "Unknown compiler `{text}`: pass a Kotlin version such as `2.2.0`, `local`, or the absolute path of a Kotlin checkout"
        );
    }
}

/// A compiler that is ready to use.
#[derive(Debug, Clone)]
pub(crate) struct Compiler {
    /// Names the compiler in results, e.g. `Kotlin 2.2.0`.
    pub(crate) label: String,
    pub(crate) environment: CompilerEnvironment,
}

/// What a [`Choice`] leads to.
#[derive(Debug)]
pub(crate) enum Lookup {
    Ready(Box<Compiler>),
    /// A release that can be downloaded but isn't installed.
    Missing(RemoteRelease),
}

/// Where a listed compiler comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Availability {
    /// The Kotlin checkout kbox-mcp was started with.
    Local,
    /// A downloaded release.
    Installed,
    /// A release that can be downloaded.
    NotInstalled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct CompilerEntry {
    /// Pass this as `compiler`.
    pub(crate) id: String,
    /// `None` when the compiler doesn't say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) version: Option<String>,
    pub(crate) availability: Availability,
    pub(crate) prerelease: bool,
    /// The targets this compiler can build.
    pub(crate) targets: Vec<String>,
    /// Download size of a release that isn't installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(transform = plain_integer)]
    pub(crate) download_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub(crate) struct CompilerList {
    /// The compiler used when a call names none. Absent when nothing is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) default: Option<String>,
    pub(crate) compilers: Vec<CompilerEntry>,
    /// Why the release list may be out of date or missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) warning: Option<String>,
}

/// Finds compilers. Every method blocks on files or the network.
#[derive(Clone)]
pub(crate) struct Compilers {
    pub(crate) source: Arc<dyn ReleaseSource>,
    pub(crate) store: CompilerStore,
    /// The checkout kbox-mcp was started with.
    pub(crate) local_sources: Option<PathBuf>,
    /// Reads the compiler last picked in the desktop app.
    pub(crate) saved_choice: fn() -> Option<CompilerId>,
}

impl Compilers {
    /// Finds the compiler for `choice`, or the default one without a choice.
    ///
    /// # Errors
    ///
    /// Returns an error when the compiler's files are incomplete or no such release exists.
    pub(crate) fn find(&self, choice: Option<Choice>) -> Result<Lookup, Error> {
        let installed = self.store.installed()?;
        let id = match choice {
            Some(Choice::Checkout(sources)) => return checkout(&sources),
            Some(Choice::Id(id)) => id,
            None => match self.default_id(&installed) {
                Some(id) => id,
                None => return Ok(Lookup::Missing(self.newest_stable()?)),
            },
        };
        match &id {
            CompilerId::Local => {
                let sources = self.local_sources.as_deref().ok_or_else(|| {
                    anyhow!(
                        "No local compiler is configured: pass the absolute path of a Kotlin checkout as `compiler`"
                    )
                })?;
                checkout(sources)
            }
            CompilerId::Release(version) => {
                if !installed.iter().any(|c| &c.version == version) {
                    return Ok(Lookup::Missing(self.release(version)?));
                }
                let environment = resolve_environment(&id, None, &installed)?;
                Ok(Lookup::Ready(Box::new(Compiler {
                    label: format!("Kotlin {version}"),
                    environment,
                })))
            }
        }
    }

    /// Lists the local checkout and installed releases, plus downloadable ones with `remote`.
    ///
    /// # Errors
    ///
    /// Returns an error when the installed releases can't be read.
    pub(crate) fn list(&self, remote: bool) -> Result<CompilerList, Error> {
        let installed = self.store.installed()?;
        let mut compilers = Vec::new();
        let mut warning = None;

        if let Some(sources) = &self.local_sources {
            match CompilerEnvironment::from_sources(sources.clone()) {
                Ok(environment) => {
                    let version = environment.version();
                    compilers.push(CompilerEntry {
                        id: CompilerId::Local.to_string(),
                        targets: supported_targets(version.as_ref()),
                        version: environment.build_version().map(str::to_owned),
                        availability: Availability::Local,
                        prerelease: false,
                        download_bytes: None,
                    });
                }
                Err(error) => warning = Some(format!("The local compiler is unusable: {error}")),
            }
        }
        compilers.extend(
            installed
                .iter()
                .map(|compiler| release_entry(&compiler.version, Availability::Installed, None)),
        );
        if remote {
            let releases = self.source.list_releases().or_else(|error| {
                let cached = self.store.cached_releases().ok_or(error)?;
                warning = Some("Could not reach GitHub: this release list may be old".to_owned());
                Ok::<_, kbox_compilers::CompilersError>(cached)
            });
            match releases {
                Ok(releases) => compilers.extend(
                    releases
                        .iter()
                        .filter(|release| !installed.iter().any(|c| c.version == release.version))
                        .map(|release| {
                            release_entry(
                                &release.version,
                                Availability::NotInstalled,
                                release.size,
                            )
                        }),
                ),
                Err(error) => {
                    warning = Some(format!("Could not load the Kotlin release list: {error}"));
                }
            }
        }

        Ok(CompilerList {
            default: self.default_id(&installed).map(|id| choice_text(&id)),
            compilers,
            warning,
        })
    }

    fn default_id(&self, installed: &[kbox_compilers::InstalledCompiler]) -> Option<CompilerId> {
        let saved = (self.saved_choice)();
        pick_startup_compiler(self.local_sources.is_some(), saved.as_ref(), installed)
    }

    /// The downloadable release `version`: from the cached list if it is there, else from GitHub.
    fn release(&self, version: &KotlinVersion) -> Result<RemoteRelease, Error> {
        let find = |releases: Vec<RemoteRelease>| {
            releases
                .into_iter()
                .find(|release| &release.version == version)
        };
        if let Some(release) = self.store.cached_releases().and_then(find) {
            return Ok(release);
        }
        let releases = self.fetch_releases().with_context(|| {
            format!("Kotlin {version} is not installed, and the release list could not be loaded")
        })?;
        find(releases).ok_or_else(|| {
            anyhow!("Kotlin {version} is not a release kbox can download: it needs a published 2.0.0 or newer")
        })
    }

    fn newest_stable(&self) -> Result<RemoteRelease, Error> {
        self.fetch_releases()
            .or_else(|error| self.store.cached_releases().ok_or(error))
            .context("No Kotlin compiler is installed, and the release list could not be loaded")?
            .into_iter()
            .filter(|release| !release.prerelease && !release.version.is_prerelease())
            .max_by(|a, b| a.version.cmp(&b.version))
            .ok_or_else(|| anyhow!("No Kotlin compiler is installed, and none can be downloaded"))
    }

    fn fetch_releases(&self) -> Result<Vec<RemoteRelease>, Error> {
        let releases = self.source.list_releases()?;
        if let Err(error) = self.store.cache_releases(&releases) {
            log::warn!("failed to cache the release list: {error}");
        }
        Ok(releases)
    }
}

/// Reads the compiler built into the `dist/` of the Kotlin checkout `sources`.
fn checkout(sources: &Path) -> Result<Lookup, Error> {
    let path = sources.display();
    if sources.is_dir() && !sources.join("dist").is_dir() {
        bail!("{path} has no built compiler: run `./gradlew dist` there first");
    }
    let environment = CompilerEnvironment::from_sources(sources.to_path_buf())
        .with_context(|| format!("Could not use the compiler in {path}"))?;
    let version = environment.build_version().unwrap_or("unknown version");
    Ok(Lookup::Ready(Box::new(Compiler {
        label: format!("local Kotlin {version} ({path})"),
        environment,
    })))
}

fn release_entry(
    version: &KotlinVersion,
    availability: Availability,
    download_bytes: Option<u64>,
) -> CompilerEntry {
    CompilerEntry {
        id: version.to_string(),
        version: Some(version.to_string()),
        availability,
        prerelease: version.is_prerelease(),
        targets: supported_targets(Some(version)),
        download_bytes,
    }
}

/// The targets a compiler of `version` can build; all of them when its version is unknown.
fn supported_targets(version: Option<&KotlinVersion>) -> Vec<String> {
    CompilerTarget::ALL
        .into_iter()
        .filter(|target| version.is_none_or(|version| version.is_at_least(target.min_version())))
        .map(|target| target.to_string())
        .collect()
}

/// How a call names the compiler `id`: `local` or a bare version.
fn choice_text(id: &CompilerId) -> String {
    match id {
        CompilerId::Local => id.to_string(),
        CompilerId::Release(version) => version.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeReleases, compilers, install_release, write_dist};

    fn error(result: Result<Lookup, Error>) -> String {
        format!("{:#}", result.expect_err("lookup must fail"))
    }

    fn missing_version(lookup: Lookup) -> String {
        match lookup {
            Lookup::Missing(release) => release.version.to_string(),
            Lookup::Ready(compiler) => panic!("expected a missing release, got {compiler:?}"),
        }
    }

    #[test]
    fn a_choice_is_a_version_an_id_or_an_absolute_path() {
        let release = |text| {
            Choice::Id(CompilerId::Release(
                KotlinVersion::parse(text).expect("version"),
            ))
        };
        assert_eq!("2.2.0".parse::<Choice>().unwrap(), release("2.2.0"));
        assert_eq!("release:2.2.0".parse::<Choice>().unwrap(), release("2.2.0"));
        assert_eq!(
            "local".parse::<Choice>().unwrap(),
            Choice::Id(CompilerId::Local)
        );
        let path = std::env::temp_dir();
        assert_eq!(
            path.to_str().unwrap().parse::<Choice>().unwrap(),
            Choice::Checkout(path)
        );
    }

    #[test]
    fn relative_paths_and_nonsense_are_rejected() {
        for text in ["kotlin/dist", "./kotlin", "~/kotlin", ".."] {
            let error = text.parse::<Choice>().expect_err(text).to_string();
            assert!(error.contains("must be absolute"), "{error}");
        }
        let error = "latest".parse::<Choice>().expect_err("nonsense");
        assert!(error.to_string().contains("Unknown compiler `latest`"));
    }

    #[test]
    fn a_checkout_is_read_from_its_dist() {
        let store = tempfile::tempdir().unwrap();
        let sources = tempfile::tempdir().unwrap();
        let compilers = compilers(store.path(), FakeReleases::default());
        let choice = Choice::Checkout(sources.path().to_path_buf());

        let message = error(compilers.find(Some(choice.clone())));
        assert!(message.contains("./gradlew dist"), "{message}");

        write_dist(&sources.path().join("dist"), "2.5.255-SNAPSHOT");
        let Lookup::Ready(compiler) = compilers.find(Some(choice)).unwrap() else {
            panic!("the checkout has a compiler");
        };
        assert!(compiler.label.contains("2.5.255-SNAPSHOT"));
    }

    #[test]
    fn local_needs_a_configured_checkout() {
        let store = tempfile::tempdir().unwrap();
        let compilers = compilers(store.path(), FakeReleases::default());

        let message = error(compilers.find(Some(Choice::Id(CompilerId::Local))));

        assert!(message.contains("No local compiler is configured"));
    }

    #[test]
    fn a_release_is_ready_missing_or_unknown() {
        let store = tempfile::tempdir().unwrap();
        install_release(store.path(), "2.1.0");
        let compilers = compilers(store.path(), FakeReleases::listing(&["2.2.0", "2.1.0"]));
        let find = |version: &str| compilers.find(Some(version.parse().unwrap()));

        assert!(matches!(find("2.1.0"), Ok(Lookup::Ready(_))));
        assert_eq!(missing_version(find("2.2.0").unwrap()), "2.2.0");
        assert!(error(find("2.9.9")).contains("not a release kbox can download"));
    }

    #[test]
    fn the_default_is_the_newest_installed_or_a_download_suggestion() {
        let store = tempfile::tempdir().unwrap();
        let compilers = compilers(
            store.path(),
            FakeReleases::listing(&["2.3.0-RC", "2.2.0", "2.1.0"]),
        );
        assert_eq!(missing_version(compilers.find(None).unwrap()), "2.2.0");

        install_release(store.path(), "2.0.0");
        install_release(store.path(), "2.1.0");

        let Lookup::Ready(compiler) = compilers.find(None).unwrap() else {
            panic!("a release is installed");
        };
        assert_eq!(compiler.label, "Kotlin 2.1.0");
    }

    #[test]
    fn listing_adds_remote_releases_on_request() {
        let store = tempfile::tempdir().unwrap();
        install_release(store.path(), "2.1.0");
        let compilers = compilers(store.path(), FakeReleases::listing(&["2.4.0", "2.1.0"]));
        let ids = |remote| -> Vec<String> {
            let list = compilers.list(remote).unwrap();
            assert_eq!(list.default.as_deref(), Some("2.1.0"));
            list.compilers.into_iter().map(|entry| entry.id).collect()
        };

        assert_eq!(ids(false), ["2.1.0"]);
        assert_eq!(ids(true), ["2.1.0", "2.4.0"]);
    }

    #[test]
    fn an_unreachable_release_list_is_a_warning() {
        let store = tempfile::tempdir().unwrap();
        install_release(store.path(), "2.1.0");
        let compilers = compilers(store.path(), FakeReleases::offline());

        let list = compilers.list(true).unwrap();

        assert_eq!(list.compilers.len(), 1);
        assert!(list.warning.is_some());
    }

    #[test]
    fn listed_targets_follow_the_compiler_version() {
        let version = |text| KotlinVersion::parse(text).unwrap();
        assert_eq!(supported_targets(Some(&version("2.1.0"))), ["js", "jvm"]);
        assert_eq!(supported_targets(None).len(), CompilerTarget::ALL.len());
    }
}
