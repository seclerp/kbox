use anyhow::{Error, anyhow};

pub struct PreProcessedProgram {
    items: Vec<ProcessedItem>,
    is_multi_file: bool,
}
impl PreProcessedProgram {
    pub fn items(&self) -> &[ProcessedItem] {
        &self.items
    }
    pub fn is_multi_file(&self) -> bool {
        self.is_multi_file
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProcessedItem {
    PlainText(String),
    ModuleDirective(String, Vec<String>),
    FileDirective(String),
}

/// Transforms the code snippet into the list of either plain text or parsed known declaration.
///
/// Returns error on malformed known declaration shapes.
pub fn preprocess_code(code: &str) -> Result<PreProcessedProgram, Error> {
    // Short-circuit for empty files, since split_inclusive don't iterate over empty strings.
    if code.is_empty() {
        return Ok(PreProcessedProgram {
            items: vec![ProcessedItem::PlainText("".to_string())],
            is_multi_file: false,
        });
    }

    let mut items = Vec::new();
    let mut is_multi_file = false;
    let mut pending_text_batch: Option<String> = None;

    for line in code.split_inclusive('\n') {
        if let Some(module_directive) = parse_module_declaration(line)? {
            push_pending_text(&mut items, &mut pending_text_batch);
            items.push(module_directive);
        } else if let Some(file_directive) = parse_file_declaration(line)? {
            push_pending_text(&mut items, &mut pending_text_batch);
            items.push(file_directive);
            is_multi_file = true;
        } else {
            pending_text_batch
                .get_or_insert(String::new())
                .push_str(line);
        }
    }
    push_pending_text(&mut items, &mut pending_text_batch);
    Ok(PreProcessedProgram {
        items,
        is_multi_file,
    })
}

fn push_pending_text(items: &mut Vec<ProcessedItem>, pending_text_batch: &mut Option<String>) {
    if let Some(text) = pending_text_batch.take() {
        items.push(ProcessedItem::PlainText(text));
    }
}

fn parse_module_declaration(line: &str) -> Result<Option<ProcessedItem>, Error> {
    if let Some(module_definition) = line.strip_prefix("// MODULE:").map(|s| s.trim()) {
        if module_definition.is_empty() {
            return Err(anyhow!("Module name can't be empty"));
        }

        let (name, rest) = module_definition
            .split_once('(')
            .unwrap_or((module_definition, ""));
        let inside = rest.split_once(')').map_or(rest, |(inside, _)| inside);
        let deps: Vec<String> = inside
            .split(',')
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(String::from)
            .collect();

        return Ok(Some(ProcessedItem::ModuleDirective(name.into(), deps)));
    }

    Ok(None)
}

fn parse_file_declaration(line: &str) -> Result<Option<ProcessedItem>, Error> {
    if let Some(rest) = line.strip_prefix("// FILE:").map(|s| s.trim()) {
        if rest.is_empty() {
            return Err(anyhow!("File name can't be empty"));
        }

        return Ok(Some(ProcessedItem::FileDirective(rest.to_string())));
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_input_stays_one_plain_text_item() {
        let result =
            preprocess_code("fun main() {}\nval x = 1\n").expect("plain input should preprocess");

        assert!(!result.is_multi_file());
        assert_eq!(
            result.items(),
            vec![ProcessedItem::PlainText(
                "fun main() {}\nval x = 1\n".to_string()
            )]
        );
    }

    #[test]
    fn mid_line_directive_is_not_a_directive() {
        let input = "val s = \"// FILE: fake.kt\"\n";

        let result = preprocess_code(input).expect("mid-line mention is plain code");

        assert!(!result.is_multi_file());
        assert_eq!(
            result.items(),
            vec![ProcessedItem::PlainText(input.to_string())]
        );
    }

    #[test]
    fn indented_directive_is_plain_text() {
        let input = "    // FILE: a.kt\n";

        let result = preprocess_code(input).expect("indented directive is plain code");

        assert!(!result.is_multi_file());
        assert_eq!(
            result.items(),
            vec![ProcessedItem::PlainText(input.to_string())]
        );
    }

    #[test]
    fn file_directives_split_plain_text_runs() {
        let input = "// FILE: a.kt\npackage a\n\n// FILE: b.kt\nfun main() {}\n";

        let result = preprocess_code(input).expect("multi-file input should preprocess");

        assert!(result.is_multi_file());
        assert_eq!(
            result.items(),
            vec![
                ProcessedItem::FileDirective("a.kt".to_string()),
                ProcessedItem::PlainText("package a\n\n".to_string()),
                ProcessedItem::FileDirective("b.kt".to_string()),
                ProcessedItem::PlainText("fun main() {}\n".to_string()),
            ]
        );
    }

    #[test]
    fn directive_name_is_trimmed() {
        let result =
            preprocess_code("// FILE:   spaced.kt   \n").expect("spaces around the name are fine");
        assert_eq!(
            result.items(),
            vec![ProcessedItem::FileDirective("spaced.kt".to_string())]
        );

        let result =
            preprocess_code("// FILE:main.kt\n").expect("no space after the colon is fine");
        assert_eq!(
            result.items(),
            vec![ProcessedItem::FileDirective("main.kt".to_string())]
        );
    }

    #[test]
    fn crlf_directive_name_keeps_no_carriage_return() {
        let result = preprocess_code("// FILE: a.kt\r\nval x = 1\r\n")
            .expect("CRLF input should preprocess");

        assert!(result.is_multi_file());
        assert_eq!(
            result.items()[0],
            ProcessedItem::FileDirective("a.kt".to_string())
        );
    }

    #[test]
    fn empty_directive_name_is_error() {
        assert!(preprocess_code("// FILE:\n").is_err());
        assert!(preprocess_code("// FILE:   \n").is_err());
    }

    #[test]
    fn empty_input_is_one_empty_plain_text() {
        let result = preprocess_code("").expect("empty input should preprocess");

        assert!(!result.is_multi_file());
        assert_eq!(
            result.items(),
            vec![ProcessedItem::PlainText(String::new())]
        );
    }
}
