use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Error, anyhow};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerEnvironment {
    jar_files: Vec<PathBuf>,
    js_stdlib_file: PathBuf,
}

impl CompilerEnvironment {
    #[cfg(test)]
    pub(crate) fn new(jar_files: Vec<PathBuf>, js_stdlib_file: PathBuf) -> Self {
        Self {
            jar_files,
            js_stdlib_file,
        }
    }

    pub fn jar_files(&self) -> &[PathBuf] {
        self.jar_files.as_slice()
    }

    pub fn js_stdlib_file(&self) -> &PathBuf {
        &self.js_stdlib_file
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

        let lib = Self::resolve_lib(&dist)?;
        let js_stdlib_file = Self::resolve_js_stdlib_file(&dist)?;
        let jar_files = Self::resolve_jar_files(&lib)?;

        Ok(CompilerEnvironment {
            jar_files,
            js_stdlib_file,
        })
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

    fn resolve_js_stdlib_file(dist: &Path) -> Result<PathBuf, Error> {
        let probing_paths = [
            dist.join("kotlinc/lib/kotlin-stdlib.klib"),
            dist.join("lib/kotlin-stdlib.klib"),
            dist.join("kotlinc/lib/kotlin-stdlib-js.klib"),
            dist.join("lib/kotlin-stdlib-js.klib"),
        ];
        for path in probing_paths {
            if path.is_file() {
                return Ok(path);
            }
        }
        Err(anyhow!("No Kotlin/JS stdlib found"))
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
