//! Reads compiler-flag metadata (`@Argument` field annotations) straight from the compiler jars.

use cafebabe::attributes::{Annotation, AnnotationElementValue, AttributeData};
use cafebabe::descriptors::FieldType;
use cafebabe::{ParseOptions, parse_class_with_options};
use kbox_core::compiler::CompilerTarget;
use kbox_core::compiler_args::CompilerArg;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;
use zip::result::ZipError;

const ARGUMENT_ANNOTATION: &str = "org/jetbrains/kotlin/cli/common/arguments/Argument";

/// The compiler class whose `@Argument` fields (with its superclasses') are `target`'s flags.
fn arguments_class(target: CompilerTarget) -> &'static str {
    match target {
        CompilerTarget::Js => "org/jetbrains/kotlin/cli/common/arguments/K2JSCompilerArguments",
    }
}

/// Why the flag metadata couldn't be read from the compiler jars.
#[derive(Debug)]
pub enum ArgsReadError {
    /// A jar file could not be opened or a class entry could not be read.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A jar file is not a valid zip archive.
    Zip { path: PathBuf, source: ZipError },
    /// The target's arguments class is not present in any of the jars.
    ClassNotFound(String),
    /// A class file could not be parsed.
    MalformedClass { class: String, message: String },
}

impl std::fmt::Display for ArgsReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArgsReadError::Io { path, source } => {
                write!(
                    f,
                    "Failed to read compiler jar {}: {source}",
                    path.display()
                )
            }
            ArgsReadError::Zip { path, source } => {
                write!(f, "Invalid compiler jar {}: {source}", path.display())
            }
            ArgsReadError::ClassNotFound(class) => {
                write!(f, "Class {class} was not found in the compiler jars")
            }
            ArgsReadError::MalformedClass { class, message } => {
                write!(f, "Malformed class {class}: {message}")
            }
        }
    }
}

impl std::error::Error for ArgsReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ArgsReadError::Io { source, .. } => Some(source),
            ArgsReadError::Zip { source, .. } => Some(source),
            ArgsReadError::ClassNotFound(_) | ArgsReadError::MalformedClass { .. } => None,
        }
    }
}

struct Jar {
    path: PathBuf,
    archive: ZipArchive<File>,
}

impl Jar {
    fn open(path: &Path) -> Result<Self, ArgsReadError> {
        let file = File::open(path).map_err(|source| ArgsReadError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let archive = ZipArchive::new(file).map_err(|source| ArgsReadError::Zip {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self {
            path: path.to_path_buf(),
            archive,
        })
    }

    fn read_entry(&mut self, name: &str) -> Result<Option<Vec<u8>>, ArgsReadError> {
        let mut entry = match self.archive.by_name(name) {
            Ok(entry) => entry,
            Err(ZipError::FileNotFound) => return Ok(None),
            Err(source) => {
                return Err(ArgsReadError::Zip {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|source| ArgsReadError::Io {
                path: self.path.clone(),
                source,
            })?;
        Ok(Some(bytes))
    }
}

fn find_class(jars: &mut [Jar], class_name: &str) -> Result<Option<Vec<u8>>, ArgsReadError> {
    let entry_name = format!("{class_name}.class");
    for jar in jars {
        if let Some(bytes) = jar.read_entry(&entry_name)? {
            return Ok(Some(bytes));
        }
    }
    Ok(None)
}

/// Lists every `@Argument` flag of `target`'s arguments class (e.g. `K2JSCompilerArguments`)
/// and its superclasses, found in `jar_files`, deduplicated by flag name (most-derived class
/// wins) and sorted by name.
pub fn read_compiler_args(
    target: CompilerTarget,
    jar_files: &[PathBuf],
) -> Result<Vec<CompilerArg>, ArgsReadError> {
    let arguments_class = arguments_class(target);
    let mut jars = jar_files
        .iter()
        .map(|path| Jar::open(path))
        .collect::<Result<Vec<_>, _>>()?;

    let mut parse_options = ParseOptions::default();
    parse_options.parse_bytecode(false);

    let mut args = Vec::new();
    let mut arg_names = HashSet::new();
    let mut class_name = arguments_class.to_string();
    let mut walked_classes = HashSet::new();
    loop {
        let Some(bytes) = find_class(&mut jars, &class_name)? else {
            if class_name == arguments_class {
                return Err(ArgsReadError::ClassNotFound(class_name));
            }
            break;
        };
        let class_file = parse_class_with_options(&bytes, &parse_options).map_err(|err| {
            ArgsReadError::MalformedClass {
                class: class_name.clone(),
                message: err.to_string(),
            }
        })?;

        for field in &class_file.fields {
            let annotation = field
                .attributes
                .iter()
                .find_map(|attribute| match &attribute.data {
                    AttributeData::RuntimeVisibleAnnotations(annotations)
                    | AttributeData::RuntimeInvisibleAnnotations(annotations) => annotations
                        .iter()
                        .find(|annotation| is_argument(annotation)),
                    _ => None,
                });
            let Some(annotation) = annotation else {
                continue;
            };
            let Some(name) = string_element(annotation, "value") else {
                continue;
            };
            if name.trim().is_empty() || !arg_names.insert(name.to_string()) {
                continue;
            }
            args.push(CompilerArg {
                name: name.to_string(),
                description: string_element(annotation, "description")
                    .unwrap_or_default()
                    .to_string(),
                is_obsolete: bool_element(annotation, "isObsolete").unwrap_or(false),
            });
        }

        let Some(superclass_name) = class_file.super_class.as_ref() else {
            break;
        };
        let superclass_name = superclass_name.to_string();
        if !walked_classes.insert(class_name) {
            break;
        }
        class_name = superclass_name;
    }

    args.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(args)
}

fn is_argument(annotation: &Annotation<'_>) -> bool {
    let descriptor = &annotation.type_descriptor;
    descriptor.dimensions == 0
        && matches!(&descriptor.field_type, FieldType::Object(name) if &**name == ARGUMENT_ANNOTATION)
}

fn string_element<'a>(annotation: &'a Annotation<'_>, name: &str) -> Option<&'a str> {
    annotation
        .elements
        .iter()
        .find(|element| element.name == name)
        .and_then(|element| match &element.value {
            AnnotationElementValue::StringConstant(value) => Some(&**value),
            _ => None,
        })
}

fn bool_element(annotation: &Annotation<'_>, name: &str) -> Option<bool> {
    annotation
        .elements
        .iter()
        .find(|element| element.name == name)
        .and_then(|element| match &element.value {
            AnnotationElementValue::BooleanConstant(value) => Some(*value != 0),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-args.jar")
    }

    #[test]
    fn reads_flags_from_fixture_jar() {
        let args = read_compiler_args(CompilerTarget::Js, &[fixture()]).expect("read fixture");

        let names: Vec<&str> = args.iter().map(|arg| arg.name.as_str()).collect();
        let mut expected = vec![
            "-help",
            "-version",
            "-verbose",
            "-language-version",
            "-opt-in",
            "-Xplugin",
            "-XXLanguage",
            "-Xuse-k2",
            "-Xfake-int-option",
            "-target",
            "-libraries",
            "-ir-output-name",
            "-Xir-per-module",
            "-Xinclude",
        ];
        expected.sort();
        assert_eq!(names, expected);

        let obsolete: Vec<&str> = args
            .iter()
            .filter(|arg| arg.is_obsolete)
            .map(|arg| arg.name.as_str())
            .collect();
        assert_eq!(obsolete, ["-Xuse-k2"]);

        let target = args.iter().find(|arg| arg.name == "-target").unwrap();
        assert_eq!(
            target.description,
            "Generate JS files for the specified ECMA version."
        );
        let help = args.iter().find(|arg| arg.name == "-help").unwrap();
        assert_eq!(help.description, "Print a synopsis of standard options.");
    }

    #[test]
    fn missing_arguments_class_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let jar = dir.path().join("empty.jar");
        let mut writer = zip::ZipWriter::new(File::create(&jar).expect("create jar"));
        writer
            .start_file("README.txt", SimpleFileOptions::default())
            .expect("start file");
        writer.write_all(b"hi").expect("write");
        writer.finish().expect("finish");

        let err = read_compiler_args(CompilerTarget::Js, &[jar]).expect_err("must fail");
        assert!(matches!(
            err,
            ArgsReadError::ClassNotFound(ref class_name)
                if class_name == arguments_class(CompilerTarget::Js)
        ));
    }

    #[test]
    fn nonexistent_jar_is_an_error() {
        let err = read_compiler_args(
            CompilerTarget::Js,
            &[PathBuf::from("/definitely/not/here.jar")],
        )
        .expect_err("must fail");
        assert!(matches!(err, ArgsReadError::Io { .. }));
    }

    #[test]
    fn non_zip_file_is_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let jar = dir.path().join("bad.jar");
        std::fs::write(&jar, b"not a zip").expect("write");
        let err = read_compiler_args(CompilerTarget::Js, &[jar]).expect_err("must fail");
        assert!(matches!(err, ArgsReadError::Zip { .. }));
    }

    #[test]
    fn reads_real_compiler_when_available() {
        let Some(sources) = std::env::var_os("KOTLINC_SOURCES") else {
            return;
        };
        let env =
            kbox_core::compiler_env::CompilerEnvironment::from_sources(PathBuf::from(sources))
                .expect("resolve compiler environment");
        let args =
            read_compiler_args(CompilerTarget::Js, env.jar_files()).expect("read real compiler");
        println!("real compiler flags: {}", args.len());
        assert!(args.len() > 100);
        assert!(args.iter().any(|arg| arg.name == "-ir-output-name"));
        assert!(args.iter().any(|arg| arg.name == "-Xir-per-module"));
    }
}
