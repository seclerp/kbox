//! Maps positions in the generated source files back to the snippet they were cut from.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::compiler::DiagnosticLocation;

/// Where each generated source file sits in the snippet.
///
/// Built by [`SavedProgram::snippet_map`](crate::program::SavedProgram::snippet_map).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnippetMap {
    files: HashMap<PathBuf, MappedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MappedFile {
    name: String,
    /// How many snippet lines precede the file's first line.
    line_offset: usize,
}

/// A diagnostic's range, in its `// FILE` and in the snippet. Lines and columns are 1-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetLocation {
    /// The file's name, as its `// FILE` directive spells it.
    pub file: String,
    /// The line in that file.
    pub file_line: usize,
    /// The line in the snippet.
    pub line: usize,
    /// The column in UTF-16 units, the same in the file and the snippet.
    pub column: usize,
    /// The snippet line the range ends on.
    pub end_line: usize,
    /// The column after the range's last character, in UTF-16 units.
    pub end_column: usize,
}

impl SnippetMap {
    /// The snippet position of `location`, or `None` when it isn't in one of the snippet's files.
    ///
    /// The compiler reports an unknown line or column as 0; it becomes 1. A range with an unknown
    /// end, or one before its start, is empty.
    pub fn locate(&self, location: &DiagnosticLocation) -> Option<SnippetLocation> {
        let file = self.files.get(&location.path)?;
        let start = (one_based(location.line), one_based(location.column));
        let end = (one_based(location.line_end), one_based(location.column_end)).max(start);
        Some(SnippetLocation {
            file: file.name.clone(),
            file_line: start.0,
            line: file.line_offset + start.0,
            column: start.1,
            end_line: file.line_offset + end.0,
            end_column: end.1,
        })
    }
}

/// Collects `(path, name, line offset)` entries. A repeated path keeps its last entry, like the
/// file on disk.
impl FromIterator<(PathBuf, String, usize)> for SnippetMap {
    fn from_iter<I: IntoIterator<Item = (PathBuf, String, usize)>>(files: I) -> Self {
        Self {
            files: files
                .into_iter()
                .map(|(path, name, line_offset)| (path, MappedFile { name, line_offset }))
                .collect(),
        }
    }
}

fn one_based(position: i32) -> usize {
    usize::try_from(position).unwrap_or(0).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{SavedProgram, parse_program, save_program};
    use tempfile::{TempDir, tempdir};

    fn save(snippet: &str) -> (TempDir, SavedProgram) {
        let dir = tempdir().expect("tempdir");
        let program = parse_program(snippet).expect("snippet parses");
        let saved = save_program(program, dir.path()).expect("program saves");
        (dir, saved)
    }

    fn at(path: impl Into<PathBuf>, line: i32, column: i32) -> DiagnosticLocation {
        DiagnosticLocation {
            path: path.into(),
            line,
            column,
            line_end: line,
            column_end: column,
            line_content: None,
        }
    }

    fn located(file: &str, file_line: usize, line: usize, column: usize) -> SnippetLocation {
        SnippetLocation {
            file: file.to_string(),
            file_line,
            line,
            column,
            end_line: line,
            end_column: column,
        }
    }

    #[test]
    fn locates_positions_of_every_file() {
        let (_dir, saved) = save(
            "// FILE: lib.kt\nfun hello() {\n    println2(\"Hello, world!\")\n}\n\n// FILE: main.kt\nfun main() {\n  hello1()\n}\n",
        );
        let map = saved.snippet_map();
        let [lib, main] = saved.sources_of("main") else {
            panic!("two files");
        };

        assert_eq!(map.locate(&at(lib, 2, 5)), Some(located("lib.kt", 2, 3, 5)));
        assert_eq!(
            map.locate(&at(main, 2, 3)),
            Some(located("main.kt", 2, 8, 3))
        );
    }

    #[test]
    fn a_snippet_without_directives_keeps_its_lines() {
        let (_dir, saved) = save("fun main() {\n  oops()\n}\n");

        let location = at(&saved.sources_of("main")[0], 2, 3);
        assert_eq!(
            saved.snippet_map().locate(&location),
            Some(located("main.kt", 2, 2, 3))
        );
    }

    #[test]
    fn same_file_name_in_two_modules_stays_apart() {
        let (_dir, saved) = save(
            "// MODULE: utils\n// FILE: a.kt\nval x = 1\n// MODULE: main(utils)\n// FILE: a.kt\nfun main() {}\n",
        );
        let map = saved.snippet_map();

        let line = |module: &str| {
            map.locate(&at(&saved.sources_of(module)[0], 1, 1))
                .expect("mapped")
                .line
        };
        assert_eq!((line("utils"), line("main")), (3, 6));
    }

    #[test]
    fn a_repeated_file_maps_to_the_copy_on_disk() {
        let (_dir, saved) = save("// FILE: a.kt\nval x = 1\n// FILE: a.kt\nval y = 2\n");

        let location = at(&saved.sources_of("main")[0], 1, 1);
        assert_eq!(
            saved.snippet_map().locate(&location),
            Some(located("a.kt", 1, 4, 1))
        );
    }

    #[test]
    fn unknown_positions_point_at_the_file_start() {
        let (_dir, saved) = save("// FILE: a.kt\nval x = 1\n");

        let location = at(&saved.sources_of("main")[0], 0, 0);
        assert_eq!(
            saved.snippet_map().locate(&location),
            Some(located("a.kt", 1, 2, 1))
        );
    }

    #[test]
    fn range_ends_move_with_their_file() {
        let (_dir, saved) = save("// FILE: a.kt\nval x = 1\n// FILE: b.kt\nval y = 2\n\n");
        let map = saved.snippet_map();
        let end_of = |line_end, column_end| {
            let location = DiagnosticLocation {
                line_end,
                column_end,
                ..at(&saved.sources_of("main")[1], 1, 5)
            };
            let located = map.locate(&location).expect("mapped");
            (located.end_line, located.end_column)
        };

        assert_eq!(end_of(1, 6), (4, 6));
        assert_eq!(
            end_of(2, 1),
            (5, 1),
            "a later line may end at a lower column"
        );
        assert_eq!(end_of(0, 0), (4, 5), "an unknown end is the start");
        assert_eq!(end_of(1, 2), (4, 5), "an end before the start is the start");
    }

    #[test]
    fn foreign_paths_are_not_located() {
        let (_dir, saved) = save("fun main() {}\n");
        let map = saved.snippet_map();

        assert_eq!(map.locate(&at("/elsewhere/main.kt", 1, 1)), None);
        assert_eq!(map.locate(&at("", 0, 0)), None);
    }
}
