use crate::preprocessor::{ProcessedItem, preprocess_code};
use anyhow::{Error, anyhow};
use std::collections::HashMap;
use std::io::BufRead;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModuleId(pub usize);

pub struct KotlinProgram {
    modules: Vec<KotlinModule>,
    modules_by_names: HashMap<String, ModuleId>,
}

pub struct KotlinModule {
    pub id: ModuleId,
    pub name: String,
    files: Vec<KotlinFile>,
    deps: Vec<ModuleId>,
}

pub struct KotlinFile {
    pub name: String,
    pub contents: String,
}

impl KotlinProgram {
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
            modules_by_names: HashMap::new(),
        }
    }

    pub fn add_module(&mut self, name: String, files: Vec<KotlinFile>) -> ModuleId {
        let id = ModuleId(self.modules.len());
        self.modules_by_names.insert(name.clone(), id);
        self.modules.push(KotlinModule {
            id,
            name,
            files,
            deps: Vec::new(),
        });
        id
    }

    pub fn add_dependency(&mut self, from: ModuleId, to: ModuleId) {
        if let Some(module) = self.modules.get_mut(from.0) {
            module.deps.push(to);
        }
    }

    pub fn modules(&self) -> &[KotlinModule] {
        self.modules.as_slice()
    }

    #[inline]
    pub fn get_module(&self, id: ModuleId) -> Option<&KotlinModule> {
        self.modules.get(id.0)
    }

    #[inline]
    pub fn get_module_by_name(&self, name: &str) -> Option<&KotlinModule> {
        self.modules_by_names
            .get(name)
            .and_then(|&id| self.get_module(id))
    }

    /// Ergonomic iterator over resolved dependencies
    pub fn dependencies_of(&self, id: ModuleId) -> impl Iterator<Item = &KotlinModule> {
        self.get_module(id)
            .into_iter()
            .flat_map(|m| m.deps.iter())
            .filter_map(|&dep_id| self.get_module(dep_id))
    }
}

impl Default for KotlinProgram {
    fn default() -> Self {
        Self::new()
    }
}

impl KotlinModule {
    pub fn files(&self) -> &[KotlinFile] {
        self.files.as_slice()
    }
}

// TODO: Implement the MODULE directive for multi-module compilation
/// Parses the input source code and produces a Kotlin program model.
pub fn parse_program(buffer: &mut impl BufRead) -> Result<KotlinProgram, Error> {
    let mut program = KotlinProgram::new();
    let mut file_contents = String::new();
    buffer.read_to_string(&mut file_contents)?;
    let preprocessed = preprocess_code(&file_contents)?;
    let mut current_module_files: Vec<KotlinFile> = Vec::new();

    if !preprocessed.is_multi_file() {
        let full_code: String = preprocessed
            .items()
            .iter()
            .filter_map(|item| match item {
                ProcessedItem::PlainText(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        current_module_files.push(KotlinFile {
            name: "main.kt".to_string(),
            contents: full_code,
        });
    } else {
        let mut i = 0;
        let items = preprocessed.items();
        while i < items.len() {
            match &items[i] {
                ProcessedItem::FileDirective(name) => {
                    let mut file_contents = String::new();
                    while i + 1 < items.len()
                        && let ProcessedItem::PlainText(text) = &items[i + 1]
                    {
                        file_contents.push_str(text.as_str());
                        i += 1;
                    }
                    current_module_files.push(KotlinFile {
                        name: name.clone(),
                        contents: file_contents,
                    });
                }
                ProcessedItem::PlainText(_) => {
                    // If we encouraged the orphan content without the FILE, that is an error clearly
                    return Err(anyhow!(
                        "In the multi file compilation, there should be no content without FILE declaration preceding it."
                    ));
                }
            }

            i += 1;
        }
    }

    program.add_module("program".to_string(), current_module_files);
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Error;

    fn parse(input: &str) -> Result<KotlinProgram, Error> {
        let mut bytes = input.as_bytes();
        parse_program(&mut bytes)
    }

    fn files_of(program: &KotlinProgram) -> Vec<(String, String)> {
        assert_eq!(program.modules().len(), 1, "everything lands in one module");
        assert_eq!(program.modules()[0].name, "program");
        program.modules()[0]
            .files()
            .iter()
            .map(|f| (f.name.clone(), f.contents.clone()))
            .collect()
    }

    #[test]
    fn plain_input_is_a_single_main_kt_file() {
        let program = parse("fun main() {}\n").expect("plain input should parse");

        assert_eq!(
            files_of(&program),
            vec![("main.kt".to_string(), "fun main() {}\n".to_string())]
        );
    }

    #[test]
    fn directives_split_input_into_named_files() {
        let program = parse("// FILE: a.kt\npackage a\n\n// FILE: b.kt\nfun main() {}\n")
            .expect("multi-file input should parse");

        assert_eq!(
            files_of(&program),
            vec![
                ("a.kt".to_string(), "package a\n\n".to_string()),
                ("b.kt".to_string(), "fun main() {}\n".to_string()),
            ]
        );
    }

    #[test]
    fn consecutive_directives_make_an_empty_file() {
        let program = parse("// FILE: a.kt\n// FILE: b.kt\nval x = 1\n")
            .expect("consecutive directives are valid");

        assert_eq!(
            files_of(&program),
            vec![
                ("a.kt".to_string(), String::new()),
                ("b.kt".to_string(), "val x = 1\n".to_string()),
            ]
        );
    }

    #[test]
    fn code_before_first_directive_is_error() {
        assert!(parse("val x = 1\n// FILE: a.kt\nfun main() {}\n").is_err());
    }

    #[test]
    fn blank_lines_before_first_directive_are_error() {
        assert!(parse("\n// FILE: a.kt\nval x = 1\n").is_err());
    }

    #[test]
    fn empty_directive_name_is_error() {
        assert!(parse("// FILE:\n").is_err());
    }
}
