use kbox_core::JsCompiler;

/// Parses args-editor text into compiler arguments: one argument per
/// non-empty line, trimmed.
pub fn parse_args(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Presentation label of a pipeline stage.
pub fn stage_label(stage: JsCompiler) -> &'static str {
    match stage {
        JsCompiler::JsPhase1 => "Kotlin → JS klib",
        JsCompiler::JsPhase2 => "Klib → JS",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_args_empty_text_yields_no_args() {
        assert!(parse_args("").is_empty());
        assert!(parse_args("\n\n").is_empty());
    }

    #[test]
    fn parse_args_trims_and_skips_blank_lines() {
        assert_eq!(
            parse_args("  -nowarn  \n\n\t-Xjs-strict\t\n   \nplain\n"),
            vec!["-nowarn", "-Xjs-strict", "plain"]
        );
    }

    #[test]
    fn every_pipeline_stage_has_a_label() {
        for stage in kbox_core::js_pipeline() {
            assert!(!stage_label(*stage).is_empty());
        }
    }
}
