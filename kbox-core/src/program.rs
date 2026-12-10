use crate::preprocessor::{PreProcessedProgram, ProcessedItem, preprocess_code};
use anyhow::{Error, anyhow};
use petgraph::algo::toposort;
use petgraph::graph::{DiGraph, NodeIndex};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};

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
    deps: Vec<String>,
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

    pub fn add_dependencies(&mut self, from: ModuleId, to: &[String]) {
        if let Some(module) = self.modules.get_mut(from.0) {
            module.deps.extend_from_slice(to);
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
            .filter_map(|dep_id| self.get_module(self.modules_by_names[dep_id]))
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

/// Parses the input source code and produces a Kotlin program model.
pub fn parse_program(buffer: &mut impl BufRead) -> Result<KotlinProgram, Error> {
    let mut program = KotlinProgram::new();
    let mut file_contents = String::new();
    buffer.read_to_string(&mut file_contents)?;
    let preprocessed = preprocess_code(&file_contents)?;
    validate_preprocess_items(&preprocessed)?;

    let mut current_module_name: String = "main".into();
    let mut current_module_deps: Vec<String> = Vec::new();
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
        let mut in_declared_module = false;
        while i < items.len() {
            match &items[i] {
                ProcessedItem::ModuleDirective(name, deps) => {
                    // Save the previous module, skipping the implicit one from
                    // before the first MODULE declaration: in a multi-module
                    // program it can never hold any content
                    if in_declared_module {
                        let module_id = program
                            .add_module(current_module_name.to_string(), current_module_files);
                        program.add_dependencies(module_id, &current_module_deps);
                    }
                    in_declared_module = true;

                    current_module_name = name.clone();
                    current_module_files = Vec::new();
                    current_module_deps = deps.clone();
                }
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

    let module_id = program.add_module(current_module_name.to_string(), current_module_files);
    program.add_dependencies(module_id, &current_module_deps);

    validate_parsed_program(&program)?;

    Ok(program)
}

fn validate_preprocess_items(program: &PreProcessedProgram) -> Result<(), Error> {
    let items = program
        .items()
        .iter()
        // Skip empty plain text lines for module validation to not shout on them
        .filter(|item| !matches!(item, ProcessedItem::PlainText(t) if t.trim().is_empty()));

    // Multi-module: Checking that whole source code is attached to files
    let has_orphan_code_multi_module = items.clone().zip(items.skip(1)).any(|(prev, cur)| {
        matches!(prev, ProcessedItem::ModuleDirective(..))
            && matches!(cur, ProcessedItem::PlainText(_))
    });

    if has_orphan_code_multi_module {
        return Err(anyhow!(
            "MODULE declarations should contain FILE declarations, not code directly"
        ));
    }

    // Multi-module: Checking that modules have unique names
    let mut module_set: HashSet<&str> = HashSet::new();
    for item in program.items() {
        if matches!(item, ProcessedItem::ModuleDirective(name, ..) if !module_set.insert(name)) {
            return Err(anyhow!("MODULE declarations should provide unique names"));
        }
    }

    // Multi-module: module names are plain names, not paths
    for item in program.items() {
        if let ProcessedItem::ModuleDirective(name, ..) = item
            && !name.chars().all(char::is_alphanumeric)
        {
            return Err(anyhow!("Module names should be alphanumeric: '{name}'"));
        }
    }

    // Multi-module: with at least one MODULE declaration every FILE must be
    // attached to a module, so no FILE may precede the first MODULE declaration
    let has_module_directive = program
        .items()
        .iter()
        .any(|item| matches!(item, ProcessedItem::ModuleDirective(..)));
    if has_module_directive {
        let mut seen_module_directive = false;
        for item in program.items() {
            match item {
                ProcessedItem::ModuleDirective(..) => seen_module_directive = true,
                ProcessedItem::FileDirective(_) if !seen_module_directive => {
                    return Err(anyhow!(
                        "In a multi-module program, FILE declarations must be preceded by a MODULE declaration"
                    ));
                }
                _ => {}
            }
        }
    }

    Ok(())
}

fn validate_parsed_program(program: &KotlinProgram) -> Result<(), Error> {
    // Multi-module: There should always be a module called `main` so it can be used as an entry point
    if !program.modules().iter().any(|module| module.name == "main") {
        return Err(anyhow!(
            "In a multi-module program, there should always be a 'main' module used as an entry point."
        ));
    }

    // TODO: Add post-parsing validaion
    for module in program.modules() {
        for dep in &module.deps {
            if program.get_module_by_name(dep.as_str()).is_none() {
                return Err(anyhow!(format!(
                    "Can't find dependency module named '{}' for module '{}'.",
                    module.name, dep
                )));
            }
        }
    }

    Ok(())
}

/// Returns a topologically sorted program, ready to be compiled in a proper order,
/// meaning that all dependencies of any given module would be compiled before that module.
pub fn topo_sort_program(program: &KotlinProgram) -> Result<Vec<ModuleId>, Error> {
    let graph = dependency_graph(program)?;

    match toposort(&graph, None) {
        Ok(result) => Ok(result
            .iter()
            .map(|nindex| ModuleId(nindex.index()))
            .collect()),
        Err(cycle) =>
        // TODO: Perform a BFS to find the whole chain of dependency cycle
        {
            Err(anyhow!(format!(
                "There is a dependency cycle detected for module '{}'",
                program.modules[cycle.node_id().index()].name
            )))
        }
    }
}

/// Build a petgraph's dependency graph out of KotlinProgram modules nodes.
fn dependency_graph(program: &KotlinProgram) -> Result<DiGraph<ModuleId, ()>, Error> {
    let mut graph = DiGraph::with_capacity(program.modules.len(), 0);

    // Add every module first, so modules with no deps are included
    // and NodeIndex::new(i) lines up with modules[i].
    for module in &program.modules {
        graph.add_node(module.id);
    }

    for module in &program.modules {
        for dep in &module.deps {
            let dep_id = program
                .modules_by_names
                .get(dep)
                .ok_or_else(|| anyhow!(format!("No module found with name {dep}")))?;
            graph.update_edge(NodeIndex::new(dep_id.0), NodeIndex::new(module.id.0), ());
        }
    }
    Ok(graph)
}

/// Saves the program into the corresponding files in the filesystem.
///
/// Returns a list of absolute paths.
pub fn save_program_files(
    sources_dir: &Path,
    program: &KotlinProgram,
) -> Result<HashMap<String, Vec<PathBuf>>, Error> {
    let mut kt_files_by_modules: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for module in program.modules() {
        let module_path = sources_dir.join(&module.name);
        let mut module_files: Vec<PathBuf> = Vec::new();
        fs::create_dir_all(&module_path)?;
        for file in module.files() {
            let file_path = module_path.join(&file.name);
            fs::write(&file_path, &file.contents)?;
            module_files.push(file_path);
        }
        kt_files_by_modules.insert(module.name.clone(), module_files);
    }
    Ok(kt_files_by_modules)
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
        assert_eq!(program.modules()[0].name, "main");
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

    // Multi-module: parsing

    fn module_names_of(program: &KotlinProgram) -> Vec<String> {
        program.modules().iter().map(|m| m.name.clone()).collect()
    }

    fn files_of_module(program: &KotlinProgram, name: &str) -> Vec<(String, String)> {
        program
            .get_module_by_name(name)
            .expect("module exists")
            .files()
            .iter()
            .map(|f| (f.name.clone(), f.contents.clone()))
            .collect()
    }

    fn deps_of(program: &KotlinProgram, name: &str) -> Vec<String> {
        let module = program.get_module_by_name(name).expect("module exists");
        program
            .dependencies_of(module.id)
            .map(|dep| dep.name.clone())
            .collect()
    }

    #[test]
    fn module_directives_parse_modules_with_files_and_deps() {
        let program = parse(
            "// MODULE: utils\n// FILE: utils.kt\nval answer = 42\n// MODULE: main(utils)\n// FILE: main.kt\nfun main() { println(answer) }\n",
        )
        .expect("multi-module input should parse");

        // Exactly the declared modules — no phantom implicit `main` before them.
        assert_eq!(module_names_of(&program), ["utils", "main"]);
        assert_eq!(
            files_of_module(&program, "utils"),
            vec![("utils.kt".to_string(), "val answer = 42\n".to_string())]
        );
        assert_eq!(
            files_of_module(&program, "main"),
            vec![(
                "main.kt".to_string(),
                "fun main() { println(answer) }\n".to_string()
            )]
        );
        assert_eq!(deps_of(&program, "utils"), Vec::<String>::new());
        assert_eq!(deps_of(&program, "main"), ["utils"]);
    }

    #[test]
    fn module_directive_without_parens_has_no_deps() {
        let program = parse("// MODULE: main\n// FILE: main.kt\nfun main() {}\n")
            .expect("module without deps should parse");

        assert_eq!(deps_of(&program, "main"), Vec::<String>::new());
    }

    #[test]
    fn module_directive_with_empty_parens_has_no_deps() {
        let program = parse("// MODULE: main()\n// FILE: main.kt\nfun main() {}\n")
            .expect("module with empty parens should parse");

        assert_eq!(deps_of(&program, "main"), Vec::<String>::new());
    }

    #[test]
    fn module_directive_deps_are_trimmed() {
        let program = parse(
            "// MODULE: utils\n// FILE: a.kt\n// MODULE: extra\n// FILE: b.kt\n// MODULE: main( utils , extra )\n// FILE: c.kt\nfun main() {}\n",
        )
        .expect("module with deps should parse");

        assert_eq!(deps_of(&program, "main"), ["utils", "extra"]);
    }

    // Multi-module: validation

    #[test]
    fn empty_module_name_is_error() {
        assert!(parse("// MODULE:\n").is_err());
    }

    #[test]
    fn duplicate_module_names_are_error() {
        assert!(parse("// MODULE: main\n// FILE: a.kt\n// MODULE: main\n// FILE: b.kt\n").is_err());
    }

    #[test]
    fn non_alphanumeric_module_name_is_error() {
        assert!(parse("// MODULE: my-module\n// FILE: a.kt\n").is_err());
    }

    #[test]
    fn module_program_without_main_is_error() {
        assert!(parse("// MODULE: utils\n// FILE: a.kt\nval x = 1\n").is_err());
    }

    #[test]
    fn file_before_first_module_is_error() {
        assert!(parse("// FILE: a.kt\n// MODULE: main\n// FILE: b.kt\n").is_err());
    }

    #[test]
    fn code_after_module_directive_is_error() {
        assert!(parse("// MODULE: main\nval x = 1\n// FILE: a.kt\n").is_err());
    }

    #[test]
    fn unknown_dependency_is_error() {
        assert!(parse("// MODULE: main(nope)\n// FILE: a.kt\nfun main() {}\n").is_err());
    }

    // Multi-module: topological order

    #[test]
    fn topo_sort_compiles_dependencies_first() {
        let program = parse(
            "// MODULE: main(utils)\n// FILE: main.kt\nfun main() {}\n// MODULE: utils\n// FILE: utils.kt\nval answer = 42\n",
        )
        .expect("multi-module input should parse");

        let sorted = topo_sort_program(&program).expect("acyclic program sorts");
        let names: Vec<&str> = sorted
            .iter()
            .map(|id| {
                program
                    .get_module(*id)
                    .expect("module exists")
                    .name
                    .as_str()
            })
            .collect();
        assert_eq!(names, ["utils", "main"]);
    }

    #[test]
    fn dependency_cycle_is_error() {
        let program = parse(
            "// MODULE: a(b)\n// FILE: a.kt\n// MODULE: b(a)\n// FILE: b.kt\n// MODULE: main(a)\n// FILE: main.kt\nfun main() {}\n",
        )
        .expect("parsing does not need an acyclic graph");

        assert!(topo_sort_program(&program).is_err());
    }
}
