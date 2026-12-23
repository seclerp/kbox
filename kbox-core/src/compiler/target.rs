use core::fmt;
use std::str::FromStr;

use anyhow::{Error, anyhow};

use super::compiler::CompilerPhase;
use super::env::CompilerEnvironment;
use super::js::js_pipeline;
use super::jvm::jvm_pipeline;
use super::wasm::{WasmTarget, wasm_pipeline};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum CompilerTarget {
    Js,
    WasmJs,
    WasmWasi,
    Jvm,
}

impl fmt::Display for CompilerTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompilerTarget::Js => write!(f, "js"),
            CompilerTarget::WasmJs => write!(f, "wasm-js"),
            CompilerTarget::WasmWasi => write!(f, "wasm-wasi"),
            CompilerTarget::Jvm => write!(f, "jvm"),
        }
    }
}

impl FromStr for CompilerTarget {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "js" => Ok(CompilerTarget::Js),
            "wasm-js" => Ok(CompilerTarget::WasmJs),
            "wasm-wasi" => Ok(CompilerTarget::WasmWasi),
            "jvm" => Ok(CompilerTarget::Jvm),
            _ => Err(anyhow!("Unknown compiler id: {s}")),
        }
    }
}

impl CompilerTarget {
    /// Every target, in the order kbox lists them.
    pub const ALL: [Self; 4] = [Self::Js, Self::WasmJs, Self::WasmWasi, Self::Jvm];

    /// The stages of this target's compile pipeline, in execution order.
    pub fn pipeline(self) -> &'static [CompilerPhase] {
        match self {
            Self::Js => js_pipeline(),
            Self::WasmJs => wasm_pipeline(&WasmTarget::WasmJs),
            Self::WasmWasi => wasm_pipeline(&WasmTarget::WasmWasi),
            Self::Jvm => jvm_pipeline(),
        }
    }

    /// The oldest compiler version kbox supports for this target, as `(major, minor, patch)`.
    ///
    /// Wasm needs the target's stdlib in the compiler dist: `kotlin-stdlib-wasm-js.klib` ships
    /// since 2.4.0, `kotlin-stdlib-wasm-wasi.klib` since 2.4.20. Keep in sync with the README's
    /// Limitations table.
    pub fn min_version(self) -> (u64, u64, u64) {
        match self {
            CompilerTarget::Js | CompilerTarget::Jvm => (2, 0, 0),
            CompilerTarget::WasmJs => (2, 4, 0),
            CompilerTarget::WasmWasi => (2, 4, 20),
        }
    }

    /// Checks that the compiler in `env` is new enough for this target.
    ///
    /// A compiler without a readable `build.txt` passes: its version is unknown.
    ///
    /// # Errors
    ///
    /// Returns an error naming the compiler version and the supported range when it is too old.
    pub fn ensure_supported(self, env: &CompilerEnvironment) -> Result<(), Error> {
        match env.version() {
            Some(version) if !version.is_at_least(self.min_version()) => {
                let (major, minor, patch) = self.min_version();
                Err(anyhow!(
                    "Kotlin {version} doesn't support the {self} target: kbox supports {self} on Kotlin {major}.{minor}.{patch} and newer."
                ))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn display_round_trips_through_from_str() {
        for target in CompilerTarget::ALL {
            assert_eq!(
                target.to_string().parse::<CompilerTarget>().unwrap(),
                target
            );
        }
    }

    #[test]
    fn ids_are_distinct() {
        let mut ids: Vec<String> = CompilerTarget::ALL
            .iter()
            .map(ToString::to_string)
            .collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), CompilerTarget::ALL.len());
    }

    #[test]
    fn unknown_id_is_an_error() {
        assert!("wasm".parse::<CompilerTarget>().is_err());
    }

    fn env_with_build(build: &str) -> CompilerEnvironment {
        CompilerEnvironment::new(
            vec![PathBuf::from("/kotlinc/lib/kotlin-compiler.jar")],
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-js.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-wasm-js.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib-wasm-wasi.klib"),
            PathBuf::from("/kotlinc/lib/kotlin-stdlib.jar"),
        )
        .with_build_version(build)
    }

    #[test]
    fn targets_accept_compilers_from_their_minimum_version() {
        for (target, build) in [
            (CompilerTarget::Js, "2.0.0-release-1"),
            (CompilerTarget::Jvm, "2.0.0-release-1"),
            (CompilerTarget::WasmJs, "2.4.0-release-1"),
            (CompilerTarget::WasmWasi, "2.4.20-release-1"),
            (CompilerTarget::WasmWasi, "2.5.255-SNAPSHOT"),
        ] {
            assert!(
                target.ensure_supported(&env_with_build(build)).is_ok(),
                "{target} on {build}"
            );
        }
    }

    #[test]
    fn targets_reject_compilers_below_their_minimum_version() {
        for (target, build, message) in [
            (
                CompilerTarget::Js,
                "1.9.24-release-822",
                "Kotlin 1.9.24 doesn't support the js target: kbox supports js on Kotlin 2.0.0 and newer.",
            ),
            (
                CompilerTarget::Jvm,
                "1.9.24-release-822",
                "Kotlin 1.9.24 doesn't support the jvm target: kbox supports jvm on Kotlin 2.0.0 and newer.",
            ),
            (
                CompilerTarget::WasmJs,
                "2.3.21-release-298",
                "Kotlin 2.3.21 doesn't support the wasm-js target: kbox supports wasm-js on Kotlin 2.4.0 and newer.",
            ),
            (
                CompilerTarget::WasmWasi,
                "2.4.10-release-1",
                "Kotlin 2.4.10 doesn't support the wasm-wasi target: kbox supports wasm-wasi on Kotlin 2.4.20 and newer.",
            ),
        ] {
            let error = target
                .ensure_supported(&env_with_build(build))
                .expect_err("too old");
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn unknown_compiler_version_is_not_rejected() {
        let env = CompilerEnvironment::new(
            vec![],
            PathBuf::new(),
            PathBuf::new(),
            PathBuf::new(),
            PathBuf::new(),
        );
        assert!(CompilerTarget::WasmWasi.ensure_supported(&env).is_ok());
    }
}
