use std::path::{Path, PathBuf};

use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::{
    ActiveTheme as _,
    dock::{Panel, PanelInfo, PanelState},
    input::{Editor, EditorState},
};
// Explicit imports, not `use gpui_kit::*`: with the test-support feature the
// glob includes GPUI's `test` macro, which shadows Rust's built-in `#[test]`
// and makes the tests module fail to expand (per gpui-kit's own docs).
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div,
};

use crate::theme;

/// Byte length of the leading window [`classify`] sniffs for a NUL byte.
///
/// A NUL anywhere in a real text file is a corruption marker, while a valid
/// UTF-8 stream with an embedded NUL is usually a binary that happens to
/// decode. The window, not the whole file, so one stray zero deep inside a
/// large generated artifact does not turn a viewable file into a placeholder.
const SNIFF_LEN: usize = 8192;

/// What a clicked file turned out to hold.
#[derive(Debug, PartialEq, Eq)]
pub enum Content {
    /// Decoded text, ready for the editor (possibly empty).
    Text(String),
    /// Bytes that did not decode as text.
    Binary,
    /// The read itself failed; the message explains why.
    Unreadable(String),
}

/// Decides how a file's bytes can be shown.
///
/// Order matters: the NUL sniff runs before the UTF-8 decode because a NUL
/// byte is valid UTF-8 — a binary that decodes cleanly would otherwise slip
/// through as text.
pub fn classify(bytes: Vec<u8>) -> Content {
    if bytes.iter().take(SNIFF_LEN).any(|&byte| byte == 0) {
        return Content::Binary;
    }
    match String::from_utf8(bytes) {
        Ok(text) => Content::Text(text),
        Err(_) => Content::Binary,
    }
}

/// The highlighter language key for a file, from its extension.
///
/// Keys are the strings gpui-kit's language registry understands — many are
/// extension-shaped (`js`, `kt`, `rs`) and unknown ones are inert, so the
/// editor falls back to plain text on its own. `mjs`/`cjs` are mapped to `js`
/// because the registry has no alias for them and Kotlin/JS output is `.mjs`.
pub fn language_key(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "mjs" | "cjs" => Some("js".to_string()),
        _ => Some(extension),
    }
}

/// A readonly central tab showing one output file: its text in the code
/// editor with tree-sitter highlighting, or a centered placeholder when the
/// file is binary or could not be read. One tab per path; the dedupe lives in
/// [`crate::model::OpenDocumentsModel`].
pub struct FileView {
    path: PathBuf,
    editor: Option<Entity<EditorState>>,
    /// Centered message shown instead of the editor (`None` for text files).
    placeholder: Option<SharedString>,
    focus_handle: FocusHandle,
}

impl FileView {
    pub fn new(
        path: PathBuf,
        content: Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (editor, placeholder) = match content {
            Content::Text(text) => {
                let editor = cx.new(|cx| {
                    let mut state = EditorState::new(window, cx)
                        .line_number(true)
                        .soft_wrap(false)
                        .default_value(text);
                    if let Some(language) = language_key(&path) {
                        state = state.language(language);
                    }
                    state
                });
                (Some(editor), None)
            }
            Content::Binary => (None, Some("Binary files are not supported".into())),
            Content::Unreadable(message) => {
                (None, Some(format!("Cannot read file: {message}").into()))
            }
        };

        Self {
            path,
            editor,
            placeholder,
            focus_handle: cx.focus_handle(),
        }
    }

    /// The file this view was opened for.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file's base name, the tab label.
    fn file_name(&self) -> SharedString {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
            .into()
    }
}

impl EventEmitter<PanelEvent> for FileView {}

impl Focusable for FileView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        // Like the source editor: when there is an editor, it owns focus;
        // the placeholder's handle exists so the trait can still answer.
        self.editor
            .as_ref()
            .map(|editor| editor.read(cx).focus_handle(cx))
            .unwrap_or_else(|| self.focus_handle.clone())
    }
}

impl BasePanel for FileView {
    fn panel_name(&self) -> &'static str {
        "FileView"
    }

    fn closable(&self, _cx: &App) -> bool {
        true
    }

    /// Persists the tab as its file path; the layout-restore builder re-reads
    /// the file and rebuilds the view from it.
    fn dump(&self, _cx: &App) -> PanelState {
        PanelState {
            panel_name: self.panel_name().to_string(),
            children: Vec::new(),
            info: PanelInfo::Panel(serde_json::json!({
                "path": self.path.to_string_lossy(),
            })),
        }
    }
}

impl Panel for FileView {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        // The short label a collapsed tab strip shows instead of the title.
        Some(self.file_name())
    }

    fn title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // §5.4: a viewer tab is just the file name — no ◆ glyph, the × close
        // button is drawn by the dock.
        let focused = self.focus_handle(cx).contains_focused(window, cx);
        div()
            .text_color(theme::panel_title_color(focused, cx))
            .child(self.file_name())
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for FileView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(editor) = &self.editor {
            // The log panel's readonly recipe: normal appearance, focus and
            // selection still work, user edits are rejected.
            return theme::code_text(
                Editor::new(editor)
                    .readonly(true)
                    .bordered(false)
                    .p_0()
                    .h_full(),
                cx,
            )
            .into_any_element();
        }

        // §5.3: a panel body that cannot show content is a single centered
        // dim line, like the empty OUTPUTS panel.
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(theme.muted_foreground)
            .text_size(theme.font_size)
            .child(
                self.placeholder
                    .clone()
                    .expect("placeholder set unless there is an editor"),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Content, classify, language_key};
    use std::path::Path;

    fn text_of(content: Content) -> String {
        match content {
            Content::Text(text) => text,
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn classify_decodes_text_and_keeps_the_empty_file_text() {
        assert_eq!(text_of(classify(Vec::new())), "");
        assert_eq!(text_of(classify(b"fn main() {}".to_vec())), "fn main() {}");
    }

    #[test]
    fn classify_rejects_invalid_utf8_and_leading_nul() {
        assert_eq!(classify(vec![0xff, 0xfe, 0xfd]), Content::Binary);
        // A NUL byte is valid UTF-8; only the order of the checks catches it.
        assert_eq!(classify(b"ab\0cd".to_vec()), Content::Binary);
    }

    #[test]
    fn classify_ignores_nul_after_the_sniff_window() {
        let mut bytes = vec![b'x'; 2 * super::SNIFF_LEN];
        bytes.push(0);
        // The stray NUL is valid UTF-8, so it stays in the decoded text.
        assert_eq!(
            text_of(classify(bytes)),
            "x".repeat(2 * super::SNIFF_LEN) + "\0"
        );
    }

    #[test]
    fn language_keys_follow_extensions() {
        assert_eq!(
            language_key(Path::new("/out/production/kbox/main.mjs")),
            Some("js".to_string())
        );
        assert_eq!(
            language_key(Path::new("/out/main.cjs")),
            Some("js".to_string())
        );
        assert_eq!(
            language_key(Path::new("/out/main.rs")),
            Some("rs".to_string())
        );
        assert_eq!(language_key(Path::new("/out/noext")), None);
        // Extensions are case-insensitive for the registry's alias map.
        assert_eq!(
            language_key(Path::new("/out/main.MJS")),
            Some("js".to_string())
        );
    }
}
