//! The source snippet's diagnostics and their conversion from compiler output.

use std::ops::Range;

use gpui_kit::Context;
use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::input::Position;
use gpui_kit::component::{Rope, RopeExt as _};
use kbox_core::{
    CompilationResult, CompilerDiagnostic, DiagnosticSeverity as CompilerSeverity, SnippetMap,
};

use crate::str_util::{utf16_to_char_offset, zero_based_position};

/// Problems reported for the source snippet. Owned by [`super::SourceEditorPanel`], which
/// observes it and copies every update into its editor.
#[derive(Default)]
pub struct Diagnostics {
    code: String,
    items: Vec<Diagnostic>,
}

impl Diagnostics {
    /// The snippet the items were reported for. Their ranges fit only this text.
    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    /// Replaces all diagnostics with `items`, reported for `code`, and notifies observers.
    pub fn set(&mut self, code: String, items: Vec<Diagnostic>, cx: &mut Context<Self>) {
        self.code = code;
        self.items = items;
        cx.notify();
    }

    /// Drops all diagnostics. Notifies observers only if there were any.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.items.is_empty() {
            self.set(String::new(), Vec::new(), cx);
        }
    }
}

/// The diagnostics of `result` that are about `code`, the snippet it was compiled from.
///
/// They are sorted by start, as the editor's `DiagnosticSet` expects.
pub fn editor_diagnostics(code: &str, result: &CompilationResult) -> Vec<Diagnostic> {
    let text = Rope::from(code);
    let mut diagnostics: Vec<Diagnostic> = result
        .reports
        .iter()
        .flat_map(|report| &report.modules)
        .flat_map(|(_, response)| &response.diagnostics)
        .filter_map(|diagnostic| editor_diagnostic(&text, diagnostic, &result.snippet_map))
        .collect();
    diagnostics.sort_by_key(|diagnostic| (diagnostic.range.start, diagnostic.range.end));
    diagnostics
}

/// The editor's form of `diagnostic`, or `None` when it isn't a problem in the snippet.
fn editor_diagnostic(
    text: &Rope,
    diagnostic: &CompilerDiagnostic,
    snippet_map: &SnippetMap,
) -> Option<Diagnostic> {
    let severity = editor_severity(diagnostic.severity)?;
    let location = snippet_map.locate(diagnostic.location.as_ref()?)?;
    let start = zero_based_position(location.line, location.column);
    let end = zero_based_position(location.end_line, location.end_column);
    let range = visible_range(
        text,
        to_editor_position(text, start)..to_editor_position(text, end),
    );
    Some(Diagnostic::new(range, diagnostic.message.clone()).with_severity(severity))
}

fn editor_severity(severity: CompilerSeverity) -> Option<DiagnosticSeverity> {
    match severity {
        CompilerSeverity::Error | CompilerSeverity::Exception => Some(DiagnosticSeverity::Error),
        CompilerSeverity::Warning | CompilerSeverity::StrongWarning => {
            Some(DiagnosticSeverity::Warning)
        }
        CompilerSeverity::Info => Some(DiagnosticSeverity::Info),
        CompilerSeverity::Logging
        | CompilerSeverity::Output
        | CompilerSeverity::Other
        | CompilerSeverity::Unspecified => None,
    }
}

/// The editor position of a 0-based compiler position, whose column counts UTF-16 units.
///
/// A position outside `text` moves to the nearest one inside.
pub(super) fn to_editor_position(text: &Rope, position: Position) -> Position {
    let row = (position.line as usize).min(text.lines_len().saturating_sub(1));
    let character = utf16_to_char_offset(text.slice_line(row).chars(), position.character as usize);
    Position::new(
        u32::try_from(row).unwrap_or(u32::MAX),
        u32::try_from(character).unwrap_or(u32::MAX),
    )
}

/// `range`, or something to underline when it is empty: the word at its start, else the next
/// character of the line, else the previous one.
///
/// Stays empty on an empty line.
fn visible_range(text: &Rope, range: Range<Position>) -> Range<Position> {
    if range.start < range.end {
        return range;
    }
    let offset = text.position_to_offset(&range.start);
    let on_line = |c: &char| !matches!(c, '\n' | '\r');
    let bytes = if let Some(word) = text.word_range(offset) {
        word
    } else if let Some(next) = text.chars_at(offset).next().filter(on_line) {
        offset..offset + next.len_utf8()
    } else if let Some(previous) = text.chars_at(offset).reversed().next().filter(on_line) {
        offset - previous.len_utf8()..offset
    } else {
        return range;
    };
    text.offset_to_position(bytes.start)..text.offset_to_position(bytes.end)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use kbox_core::{CompilerExecutionResponse, CompilerPhase, DiagnosticLocation, PhaseReport};

    use super::*;

    const PATH: &str = "/run/sources/main/main.kt";

    /// A diagnostic from `start` to `end`, both 1-based `(line, column)`.
    fn compiler_diagnostic(
        severity: CompilerSeverity,
        path: &str,
        start: (i32, i32),
        end: (i32, i32),
    ) -> CompilerDiagnostic {
        CompilerDiagnostic {
            severity,
            message: format!("{severity} at {}:{}", start.0, start.1),
            location: Some(DiagnosticLocation {
                path: PathBuf::from(path),
                line: start.0,
                column: start.1,
                line_end: end.0,
                column_end: end.1,
                line_content: None,
            }),
        }
    }

    fn error(start: (i32, i32), end: (i32, i32)) -> CompilerDiagnostic {
        compiler_diagnostic(CompilerSeverity::Error, PATH, start, end)
    }

    /// A failed compile of a snippet whose only file starts after `line_offset` lines.
    fn failed_compile(
        line_offset: usize,
        diagnostics: Vec<CompilerDiagnostic>,
    ) -> CompilationResult {
        CompilationResult {
            reports: vec![PhaseReport {
                phase: CompilerPhase::Klib,
                modules: vec![(
                    "main".to_string(),
                    CompilerExecutionResponse {
                        exit_code: 1,
                        diagnostics,
                        stdout: String::new(),
                        time_ms: 0,
                    },
                )],
            }],
            output: None,
            snippet_map: [(
                Path::new(PATH).to_path_buf(),
                "main.kt".to_string(),
                line_offset,
            )]
            .into_iter()
            .collect(),
        }
    }

    /// The text each diagnostic of a single-file snippet covers.
    fn covered(code: &str, diagnostics: Vec<CompilerDiagnostic>) -> Vec<String> {
        let text = Rope::from(code);
        editor_diagnostics(code, &failed_compile(0, diagnostics))
            .iter()
            .map(|diagnostic| {
                let start = text.position_to_offset(&diagnostic.range.start);
                let end = text.position_to_offset(&diagnostic.range.end);
                text.slice(start..end).to_string()
            })
            .collect()
    }

    #[test]
    fn ranges_move_to_the_snippet() {
        let code = "// FILE: main.kt\nfun main() {\n  oops()\n}\n";
        let result = failed_compile(1, vec![error((2, 3), (2, 7))]);

        let diagnostics = editor_diagnostics(code, &result);

        assert_eq!(
            diagnostics,
            [
                Diagnostic::new(Position::new(2, 2)..Position::new(2, 6), "error at 2:3")
                    .with_severity(DiagnosticSeverity::Error)
            ]
        );
    }

    #[test]
    fn only_problems_in_the_snippet_are_kept_in_order() {
        let at = |severity, line| compiler_diagnostic(severity, PATH, (line, 1), (line, 2));
        let result = failed_compile(
            0,
            vec![
                at(CompilerSeverity::Exception, 5),
                at(CompilerSeverity::Info, 4),
                at(CompilerSeverity::Logging, 1),
                at(CompilerSeverity::StrongWarning, 3),
                at(CompilerSeverity::Warning, 2),
                compiler_diagnostic(CompilerSeverity::Error, "/lib.kt", (1, 1), (1, 2)),
                CompilerDiagnostic {
                    location: None,
                    ..at(CompilerSeverity::Error, 1)
                },
            ],
        );

        let kept: Vec<_> = editor_diagnostics("a\nb\nc\nd\ne\n", &result)
            .iter()
            .map(|diagnostic| (diagnostic.range.start.line, diagnostic.severity))
            .collect();

        assert_eq!(
            kept,
            [
                (1, DiagnosticSeverity::Warning),
                (2, DiagnosticSeverity::Warning),
                (3, DiagnosticSeverity::Info),
                (4, DiagnosticSeverity::Error),
            ]
        );
    }

    #[test]
    fn columns_count_utf16_units() {
        assert_eq!(
            covered("/* 😀 */ oops()", vec![error((1, 10), (1, 14))]),
            ["oops"]
        );
    }

    #[test]
    fn empty_ranges_cover_something_visible() {
        let empty_at = |code: &str, line, column| {
            covered(code, vec![error((line, column), (line, column))]).remove(0)
        };

        assert_eq!(empty_at("val answer = 1", 1, 7), "answer");
        assert_eq!(empty_at("f( )", 1, 3), " ", "no word: the next character");
        assert_eq!(empty_at("f(\n1", 1, 3), "(", "line end: the previous one");
        assert_eq!(empty_at("f()", 1, 4), ")", "text end: the previous one");
        assert_eq!(empty_at("a\n\nb", 2, 1), "", "nothing on the line");
        assert_eq!(empty_at("a\nb", 9, 9), "b", "outside the text");
    }

    #[test]
    fn ranges_may_span_lines() {
        assert_eq!(covered("f(\n1)", vec![error((1, 2), (2, 3))]), ["(\n1)"]);
    }
}
