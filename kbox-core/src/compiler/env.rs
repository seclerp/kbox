use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Error, anyhow};

use super::version::KotlinVersion;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerEnvironment {
    jar_files: Vec<PathBuf>,
    js_stdlib_file: PathBuf,
    /// `None` for compilers before 2.4.0, which don't ship it.
    wasm_js_stdlib_file: Option<PathBuf>,
    /// `None` for compilers before 2.4.20, which don't ship it.
    wasm_wasi_stdlib_file: Option<PathBuf>,
    /// The Kotlin/JVM stdlib jar, needed to run compiled programs; `None` when absent.
    jvm_stdlib_file: Option<PathBuf>,
    build_version: Option<String>,
}

impl CompilerEnvironment {
    #[cfg(test)]
    pub(crate) fn new(
        jar_files: Vec<PathBuf>,
        js_stdlib_file: PathBuf,
        wasm_js_stdlib_file: PathBuf,
        wasm_wasi_stdlib_file: PathBuf,
        jvm_stdlib_file: PathBuf,
    ) -> Self {
        Self {
            jar_files,
            js_stdlib_file,
            wasm_js_stdlib_file: Some(wasm_js_stdlib_file),
            wasm_wasi_stdlib_file: Some(wasm_wasi_stdlib_file),
            jvm_stdlib_file: Some(jvm_stdlib_file),
            build_version: None,
        }
    }

    /// Returns this environment with `build` as its `build.txt` version.
    #[cfg(test)]
    pub(crate) fn with_build_version(mut self, build: &str) -> Self {
        self.build_version = Some(build.to_string());
        self
    }

    pub fn jar_files(&self) -> &[PathBuf] {
        self.jar_files.as_slice()
    }

    pub fn js_stdlib_file(&self) -> &PathBuf {
        &self.js_stdlib_file
    }

    /// The Kotlin/Wasm-JS stdlib, or `None` when the compiler doesn't ship it (before 2.4.0).
    pub fn wasm_js_stdlib_file(&self) -> Option<&PathBuf> {
        self.wasm_js_stdlib_file.as_ref()
    }

    /// The Kotlin/Wasm-WASI stdlib, or `None` when the compiler doesn't ship it (before 2.4.20).
    pub fn wasm_wasi_stdlib_file(&self) -> Option<&PathBuf> {
        self.wasm_wasi_stdlib_file.as_ref()
    }

    pub fn jvm_stdlib_file(&self) -> Option<&PathBuf> {
        self.jvm_stdlib_file.as_ref()
    }

    pub fn build_version(&self) -> Option<&str> {
        self.build_version.as_deref()
    }

    /// The compiler version from `build.txt`, or `None` when it is missing or unparseable.
    pub fn version(&self) -> Option<KotlinVersion> {
        self.build_version
            .as_deref()
            .and_then(KotlinVersion::from_build)
    }

    /// The first compiler jar or Kotlin/JS stdlib file that no longer exists, if any.
    ///
    /// Touches the file system once per file, so call it off the UI thread.
    pub fn missing_file(&self) -> Option<&Path> {
        self.jar_files
            .iter()
            .chain(std::iter::once(&self.js_stdlib_file))
            .find(|path| !path.is_file())
            .map(PathBuf::as_path)
    }

    pub fn from_sources(sources: PathBuf) -> Result<Self, Error> {
        if !sources.is_dir() {
            return Err(anyhow!(
                "Kotlin sources path does not exist or is not a directory: {}",
                sources.display()
            ));
        }

        let dist = sources.join("dist");
        if !dist.is_dir() {
            return Err(anyhow!(
                "Invalid dist directory: {} does not exist or is not a directory",
                dist.display()
            ));
        }

        Self::from_dist(dist)
    }

    /// Resolves a compiler distribution root, such as `<sources>/dist` or an unpacked release.
    ///
    /// The root may contain `kotlinc/lib` or `lib` with the compiler jars and the Kotlin/JS stdlib.
    /// The Wasm stdlibs and the JVM stdlib jar are optional: dists before 2.4.0 (Wasm-JS) and
    /// 2.4.20 (Wasm-WASI) lack the former, custom builds may lack the latter.
    pub fn from_dist(root: PathBuf) -> Result<Self, Error> {
        if !root.is_dir() {
            return Err(anyhow!(
                "Invalid dist directory: {} does not exist or is not a directory",
                root.display()
            ));
        }

        let lib = Self::resolve_lib(&root)?;
        let js_stdlib_file =
            Self::resolve_stdlib_file(&root, &["kotlin-stdlib.klib", "kotlin-stdlib-js.klib"])
                .ok_or_else(|| anyhow!("No Kotlin/JS stdlib found"))?;
        let wasm_js_stdlib_file = Self::resolve_stdlib_file(&root, &["kotlin-stdlib-wasm-js.klib"]);
        let wasm_wasi_stdlib_file =
            Self::resolve_stdlib_file(&root, &["kotlin-stdlib-wasm-wasi.klib"]);
        let jvm_stdlib_file = Self::resolve_stdlib_file(&root, &["kotlin-stdlib.jar"]);
        let jar_files = Self::resolve_jar_files(&lib)?;
        let build_version = Self::resolve_build_version(&root);

        Ok(CompilerEnvironment {
            jar_files,
            js_stdlib_file,
            wasm_js_stdlib_file,
            wasm_wasi_stdlib_file,
            jvm_stdlib_file,
            build_version,
        })
    }

    fn resolve_build_version(dist: &Path) -> Option<String> {
        let probing_paths = [dist.join("kotlinc/build.txt"), dist.join("build.txt")];
        for path in probing_paths {
            if path.is_file()
                && let Ok(text) = fs::read_to_string(&path)
            {
                let version = text.lines().next().unwrap_or_default().trim();
                if !version.is_empty() {
                    return Some(version.to_string());
                }
            }
        }
        None
    }

    fn resolve_lib(dist: &Path) -> Result<PathBuf, Error> {
        let probing_paths = [dist.join("kotlinc/lib"), dist.join("lib")];
        for path in probing_paths {
            if path.is_dir() {
                return Ok(path);
            }
        }
        Err(anyhow!("Invalid dist directory: 'lib' folder not found"))
    }

    /// The first of `file_names` found in `kotlinc/lib`, then `lib`.
    fn resolve_stdlib_file(dist: &Path, file_names: &[&str]) -> Option<PathBuf> {
        file_names
            .iter()
            .flat_map(|name| {
                [
                    dist.join("kotlinc/lib").join(name),
                    dist.join("lib").join(name),
                ]
            })
            .find(|path| path.is_file())
    }

    fn resolve_jar_files(lib: &Path) -> Result<Vec<PathBuf>, Error> {
        let mut jar_files = Vec::new();
        for entry in fs::read_dir(lib)? {
            let path = entry?.path();
            if path.is_file()
                && let Some(extension) = path.extension()
                && extension == "jar"
            {
                jar_files.push(path);
            }
        }
        jar_files.sort();
        if jar_files.is_empty() {
            return Err(anyhow!(
                "No compiler .jar files found in lib directory: {}",
                lib.display()
            ));
        }
        Ok(jar_files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn resolves_kotlinc_lib_layout_with_sorted_jars_and_ignores_non_jars() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/kotlinc/lib");
        fs::create_dir_all(&lib).expect("create lib");

        fs::write(lib.join("z-compiler.jar"), "").expect("write z jar");
        fs::write(lib.join("a-compiler.jar"), "").expect("write a jar");
        fs::write(lib.join("m-compiler.jar"), "").expect("write m jar");
        fs::write(lib.join("notes.txt"), "").expect("write txt");
        fs::create_dir(lib.join("fake.jar")).expect("create dir with jar suffix");
        let stdlib = lib.join("kotlin-stdlib.klib");
        fs::write(&stdlib, "").expect("write stdlib");

        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect("should resolve valid kotlinc/lib layout");

        assert_eq!(
            env.jar_files(),
            &[
                lib.join("a-compiler.jar"),
                lib.join("m-compiler.jar"),
                lib.join("z-compiler.jar"),
            ]
        );
        assert_eq!(env.js_stdlib_file(), &stdlib);
    }

    #[test]
    fn resolves_dist_lib_fallback_layout() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/lib");
        fs::create_dir_all(&lib).expect("create lib");

        let jar = lib.join("kotlin-compiler.jar");
        let stdlib = lib.join("kotlin-stdlib.klib");
        fs::write(&jar, "").expect("write jar");
        fs::write(&stdlib, "").expect("write stdlib");

        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect("should resolve dist/lib fallback layout");

        assert_eq!(env.jar_files(), &[jar]);
        assert_eq!(env.js_stdlib_file(), &stdlib);
    }

    #[test]
    fn from_dist_resolves_unpacked_release_layout_and_build_version() {
        let dir = tempdir().expect("tempdir");
        let root = dir.path().join("kotlinc-release");
        let lib = root.join("kotlinc/lib");
        fs::create_dir_all(&lib).expect("create lib");

        let jar = lib.join("kotlin-compiler.jar");
        let stdlib = lib.join("kotlin-stdlib.klib");
        fs::write(&jar, "").expect("write jar");
        fs::write(&stdlib, "").expect("write stdlib");
        fs::write(root.join("kotlinc/build.txt"), "2.2.20\n").expect("write build.txt");

        let env = CompilerEnvironment::from_dist(root).expect("should resolve release layout");

        assert_eq!(env.jar_files(), &[jar]);
        assert_eq!(env.js_stdlib_file(), &stdlib);
        assert_eq!(env.build_version(), Some("2.2.20"));
    }

    #[test]
    fn build_version_is_none_without_build_txt() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/lib");
        fs::create_dir_all(&lib).expect("create lib");
        fs::write(lib.join("kotlin-compiler.jar"), "").expect("write jar");
        fs::write(lib.join("kotlin-stdlib.klib"), "").expect("write stdlib");

        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect("should resolve dist/lib layout");

        assert_eq!(env.build_version(), None);
    }

    #[test]
    fn from_dist_reports_missing_root_directory() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("missing");

        let error = CompilerEnvironment::from_dist(missing.clone())
            .expect_err("missing root must be rejected");

        assert_eq!(
            error.to_string(),
            format!(
                "Invalid dist directory: {} does not exist or is not a directory",
                missing.display()
            )
        );
    }

    #[test]
    fn resolves_kotlin_stdlib_js_fallback_filename() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/kotlinc/lib");
        fs::create_dir_all(&lib).expect("create lib");

        let jar = lib.join("kotlin-compiler.jar");
        let stdlib = lib.join("kotlin-stdlib-js.klib");
        fs::write(&jar, "").expect("write jar");
        fs::write(&stdlib, "").expect("write stdlib-js");

        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect("should resolve kotlin-stdlib-js.klib fallback");

        assert_eq!(env.jar_files(), &[jar]);
        assert_eq!(env.js_stdlib_file(), &stdlib);
    }

    #[test]
    fn errors_when_sources_path_is_missing() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("does-not-exist");

        let err = CompilerEnvironment::from_sources(missing)
            .expect_err("missing sources should return error");
        assert!(
            err.to_string()
                .contains("does not exist or is not a directory")
        );
    }

    #[test]
    fn errors_when_sources_path_is_a_file() {
        let dir = tempdir().expect("tempdir");
        let file = dir.path().join("not-a-dir");
        fs::write(&file, "").expect("write file");

        let err = CompilerEnvironment::from_sources(file)
            .expect_err("regular file sources should return error");
        assert!(
            err.to_string()
                .contains("does not exist or is not a directory")
        );
    }

    #[test]
    fn errors_when_dist_directory_is_missing() {
        let dir = tempdir().expect("tempdir");

        let err = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect_err("missing dist should return error");
        assert!(err.to_string().contains("dist"));
    }

    #[test]
    fn errors_when_dist_is_a_file() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("dist"), "").expect("write dist file");

        let err = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect_err("file dist should return error");
        assert!(err.to_string().contains("dist"));
    }

    #[test]
    fn errors_when_lib_directory_is_missing() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir(dir.path().join("dist")).expect("create dist");

        let err = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect_err("missing lib should return error");
        assert!(err.to_string().contains("lib"));
    }

    #[test]
    fn errors_when_stdlib_klib_is_missing() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/kotlinc/lib");
        fs::create_dir_all(&lib).expect("create lib");
        fs::write(lib.join("kotlin-compiler.jar"), "").expect("write jar");

        let err = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect_err("missing stdlib should return error");
        assert!(err.to_string().contains("stdlib"));
    }

    #[test]
    fn missing_file_reports_the_first_removed_jar_or_stdlib() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/lib");
        fs::create_dir_all(&lib).expect("create lib");
        let jar = lib.join("kotlin-compiler.jar");
        let stdlib = lib.join("kotlin-stdlib.klib");
        fs::write(&jar, "").expect("write jar");
        fs::write(&stdlib, "").expect("write stdlib");
        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect("should resolve dist/lib layout");

        assert_eq!(env.missing_file(), None);
        fs::remove_file(&stdlib).expect("remove stdlib");
        assert_eq!(env.missing_file(), Some(stdlib.as_path()));
        fs::remove_file(&jar).expect("remove jar");
        assert_eq!(env.missing_file(), Some(jar.as_path()));
    }

    #[test]
    fn resolves_wasm_stdlibs_when_the_dist_ships_them() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/kotlinc/lib");
        fs::create_dir_all(&lib).expect("create lib");
        fs::write(lib.join("kotlin-compiler.jar"), "").expect("write jar");
        fs::write(lib.join("kotlin-stdlib-js.klib"), "").expect("write js stdlib");
        fs::write(lib.join("kotlin-stdlib-wasm-js.klib"), "").expect("write wasm-js stdlib");
        fs::write(lib.join("kotlin-stdlib-wasm-wasi.klib"), "").expect("write wasm-wasi stdlib");
        fs::write(lib.join("kotlin-stdlib.jar"), "").expect("write jvm stdlib");

        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect("should resolve a 2.4.20+ layout");

        assert_eq!(
            env.wasm_js_stdlib_file(),
            Some(&lib.join("kotlin-stdlib-wasm-js.klib"))
        );
        assert_eq!(
            env.wasm_wasi_stdlib_file(),
            Some(&lib.join("kotlin-stdlib-wasm-wasi.klib"))
        );
        assert_eq!(env.jvm_stdlib_file(), Some(&lib.join("kotlin-stdlib.jar")));
    }

    #[test]
    fn dist_without_wasm_stdlibs_still_resolves_for_js() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/kotlinc/lib");
        fs::create_dir_all(&lib).expect("create lib");
        fs::write(lib.join("kotlin-compiler.jar"), "").expect("write jar");
        let stdlib = lib.join("kotlin-stdlib-js.klib");
        fs::write(&stdlib, "").expect("write js stdlib");

        let env = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect("a pre-2.4 dist must still resolve");

        assert_eq!(env.js_stdlib_file(), &stdlib);
        assert_eq!(env.wasm_js_stdlib_file(), None);
        assert_eq!(env.wasm_wasi_stdlib_file(), None);
        assert_eq!(env.jvm_stdlib_file(), None);
    }

    #[test]
    fn errors_when_lib_contains_no_jar_files() {
        let dir = tempdir().expect("tempdir");
        let lib = dir.path().join("dist/kotlinc/lib");
        fs::create_dir_all(&lib).expect("create lib");
        fs::write(lib.join("kotlin-stdlib.klib"), "").expect("write stdlib");
        fs::write(lib.join("README.txt"), "").expect("write readme");

        let err = CompilerEnvironment::from_sources(dir.path().to_path_buf())
            .expect_err("lib with zero jars should return error");
        assert!(err.to_string().contains(".jar"));
    }
}
