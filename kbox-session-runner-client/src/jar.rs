//! Reads metadata from compiled jars.

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use zip::ZipArchive;
use zip::result::ZipError;

const MANIFEST_ENTRY: &str = "META-INF/MANIFEST.MF";
const MAIN_CLASS_ATTRIBUTE: &str = "Main-Class:";

/// Why the main class couldn't be read from a jar.
#[derive(Debug)]
pub enum JarReadError {
    /// A jar file could not be opened or the manifest entry could not be read.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A jar file is not a valid zip archive.
    Zip { path: PathBuf, source: ZipError },
}

impl fmt::Display for JarReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JarReadError::Io { path, source } => {
                write!(f, "Failed to read jar {}: {source}", path.display())
            }
            JarReadError::Zip { path, source } => {
                write!(f, "Invalid jar {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for JarReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            JarReadError::Io { source, .. } => Some(source),
            JarReadError::Zip { source, .. } => Some(source),
        }
    }
}

/// Reads the `Main-Class` attribute of a jar's manifest.
///
/// Returns `Ok(None)` when the jar has no manifest entry or no `Main-Class` attribute: the
/// Kotlin compiler writes none when the compiled sources have zero or several main functions.
/// Attribute values long enough to wrap (over 72 bytes) are not supported; main class names
/// are far below that.
///
/// # Errors
///
/// Returns an error when the jar cannot be opened, is not a valid zip archive, or its
/// manifest entry cannot be read.
pub fn read_jar_main_class(jar: &Path) -> Result<Option<String>, JarReadError> {
    let file = File::open(jar).map_err(|source| JarReadError::Io {
        path: jar.to_path_buf(),
        source,
    })?;
    let mut archive = ZipArchive::new(file).map_err(|source| JarReadError::Zip {
        path: jar.to_path_buf(),
        source,
    })?;

    let mut manifest = String::new();
    match archive.by_name(MANIFEST_ENTRY) {
        Ok(mut entry) => {
            entry
                .read_to_string(&mut manifest)
                .map_err(|source| JarReadError::Io {
                    path: jar.to_path_buf(),
                    source,
                })?;
        }
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(source) => {
            return Err(JarReadError::Zip {
                path: jar.to_path_buf(),
                source,
            });
        }
    }

    Ok(manifest
        .lines()
        .find_map(|line| line.strip_prefix(MAIN_CLASS_ATTRIBUTE))
        .map(str::trim)
        .filter(|class| !class.is_empty())
        .map(String::from))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;

    /// Writes a jar containing `manifest` as `META-INF/MANIFEST.MF`.
    fn manifest_jar(dir: &Path, manifest: &str) -> PathBuf {
        let jar = dir.join("app.jar");
        let mut writer = zip::ZipWriter::new(File::create(&jar).expect("create jar"));
        writer
            .start_file(MANIFEST_ENTRY, SimpleFileOptions::default())
            .expect("start manifest entry");
        writer
            .write_all(manifest.as_bytes())
            .expect("write manifest");
        writer.finish().expect("finish jar");
        jar
    }

    #[test]
    fn reads_the_main_class_attribute() {
        let dir = tempdir().expect("tempdir");
        let jar = manifest_jar(
            dir.path(),
            "Manifest-Version: 1.0\nMain-Class: MainKt\nCreated-By: kbox\n",
        );

        assert_eq!(
            read_jar_main_class(&jar).expect("read main class"),
            Some("MainKt".to_string())
        );
    }

    #[test]
    fn trims_the_value() {
        let dir = tempdir().expect("tempdir");
        let jar = manifest_jar(dir.path(), "Main-Class:  HelloKt \n");

        assert_eq!(
            read_jar_main_class(&jar).expect("read main class"),
            Some("HelloKt".to_string())
        );
    }

    #[test]
    fn packaged_main_class_reads_back() {
        let dir = tempdir().expect("tempdir");
        let jar = manifest_jar(dir.path(), "Main-Class: com.example.app.MainKt\n");

        assert_eq!(
            read_jar_main_class(&jar).expect("read main class"),
            Some("com.example.app.MainKt".to_string())
        );
    }

    #[test]
    fn a_manifest_without_the_attribute_has_no_main_class() {
        let dir = tempdir().expect("tempdir");
        let jar = manifest_jar(dir.path(), "Manifest-Version: 1.0\n");

        assert_eq!(read_jar_main_class(&jar).expect("read main class"), None);
    }

    #[test]
    fn a_jar_without_a_manifest_has_no_main_class() {
        let dir = tempdir().expect("tempdir");
        let jar = dir.path().join("empty.jar");
        let mut writer = zip::ZipWriter::new(File::create(&jar).expect("create jar"));
        writer
            .start_file("MainKt.class", SimpleFileOptions::default())
            .expect("start entry");
        writer.write_all(b"\xca\xfe\xba\xbe").expect("write class");
        writer.finish().expect("finish jar");

        assert_eq!(read_jar_main_class(&jar).expect("read main class"), None);
    }

    #[test]
    fn a_missing_jar_is_an_io_error() {
        let error = read_jar_main_class(Path::new("/definitely/not/here.jar"))
            .expect_err("missing jar must fail");

        assert!(matches!(error, JarReadError::Io { .. }));
        assert!(error.to_string().contains("Failed to read jar"));
    }

    #[test]
    fn a_non_zip_jar_is_a_zip_error() {
        let dir = tempdir().expect("tempdir");
        let jar = dir.path().join("bad.jar");
        std::fs::write(&jar, b"not a zip").expect("write jar");

        let error = read_jar_main_class(&jar).expect_err("non-zip jar must fail");

        assert!(matches!(error, JarReadError::Zip { .. }));
        assert!(error.to_string().contains("Invalid jar"));
    }
}
