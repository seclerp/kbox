use std::ops::Range;

use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::{
    ActiveTheme as _,
    dock::Panel,
    input::{Editor, EditorState, TextDecoration, TextDecorationCollection},
};
// Explicit imports, not `use gpui_kit::*`: with the test-support feature the
// glob includes GPUI's `test` macro, which shadows Rust's built-in `#[test]`
// and makes the tests module fail to expand (per gpui-kit's own docs).
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    Hsla, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, ParentElement as _,
    Render, Styled as _, Subscription, UnderlineStyle, Window, div, point, px,
};

use crate::model::log::{LogEntry, LogEvent, LogLevel};
use crate::str_util::{find_paths, find_urls, path_to_file_url};
use crate::{AppState, theme};

/// Byte width of the `level: ` prefix column. The prefix is pure ASCII.
const PREFIX_LEN: usize = 6;

/// Read-only log output: compiler lines with a colored level prefix, kbox
/// status lines colored whole, URLs styled and opened on a secondary click.
pub struct LogPanel {
    editor: Entity<EditorState>,
    decorations: TextDecorationCollection,
    /// Byte ranges of clickable targets (URLs, absolute paths) in the editor
    /// text, with the URL to open for each.
    urls: Vec<(Range<usize>, String)>,
    _subscription: Subscription,
}

impl LogPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(false)
                .indent_guides(false)
                .soft_wrap(true)
                .default_value("")
                .placeholder("No logs yet…")
        });

        let decorations = editor.update(cx, |state, cx| {
            state.create_decorations_collection(Vec::new(), cx)
        });

        let logs = AppState::global(cx).logs.clone();
        let _subscription = cx.subscribe_in(&logs, window, |this, _, event, window, cx| {
            match event {
                LogEvent::Cleared => {
                    this.editor
                        .update(cx, |state, cx| state.set_value("", window, cx));
                    this.decorations.clear(cx);
                    this.urls.clear();
                }
                LogEvent::Appended(entry) => this.append_entry(entry, window, cx),
            }
            // Entries arrive from background tasks (the compile command); the
            // dock can reuse this panel's rendered element, so notify the
            // panel itself to reliably mark the window dirty (see
            // docs/gpui-macos-schedule-frame-bug.md).
            cx.notify();
        });

        Self {
            editor,
            decorations,
            urls: Vec::new(),
            _subscription,
        }
    }

    /// Insert one entry and lay its decorations over it.
    fn append_entry(&mut self, entry: &LogEntry, window: &mut Window, cx: &mut Context<Self>) {
        let level_style = HighlightStyle {
            color: Some(level_color(&entry.level, cx)),
            ..HighlightStyle::default()
        };
        let link_style = HighlightStyle {
            color: Some(cx.theme().link),
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                ..UnderlineStyle::default()
            }),
            ..HighlightStyle::default()
        };
        let prefix = level_prefix(&entry.level);

        let line_start = self.editor.read(cx).text().len();
        let body_start = line_start + PREFIX_LEN;
        let body_end = body_start + entry.message.len();

        // One collection, in this order: whole line → urls. The whole line —
        // prefix and message — takes the level color. Overlaps inside a
        // collection compose per property, the later decoration winning, so a
        // URL overrides the line's level color (theme colors are opaque). Two
        // collections would be wrong: across collections the first created
        // wins. Colors resolve to `Hsla` here, not per paint — fine while kbox
        // has a single theme installed at startup.
        let mut decorations = vec![TextDecoration::new(line_start..body_end, level_style)];
        let mut urls = Vec::new();
        for url in find_urls(&entry.message) {
            let range = (body_start + url.start)..(body_start + url.end);
            decorations.push(TextDecoration::new(range.clone(), link_style));
            urls.push((range, entry.message[url].to_string()));
        }
        // Absolute paths open through the same target mechanism, as file URLs.
        for path in find_paths(&entry.message) {
            let range = (body_start + path.start)..(body_start + path.end);
            decorations.push(TextDecoration::new(range.clone(), link_style));
            urls.push((range, path_to_file_url(&entry.message[path])));
        }

        let line = format!("{prefix}{}\n", entry.message);
        self.editor
            .update(cx, |state, cx| append_line(state, line, window, cx));
        // Append after the insert, so the ranges are validated against the new text.
        self.decorations.append(decorations, cx);
        self.urls.extend(urls);
    }
}

/// Append one preformatted line (ending in `\n`) to the editor and scroll
/// the end into view.
fn append_line(
    state: &mut EditorState,
    line: String,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let line_start = state.text().len();
    state.set_selected_range(line_start..line_start, cx);
    state.insert(line, window, cx);
    scroll_to_end(state, cx);
}

pub(crate) fn scroll_to_end(state: &mut EditorState, cx: &mut Context<EditorState>) {
    let rows = state.display_map().wrap_row_count();
    let end_scroll = state
        .line_height()
        .map(|line_height| {
            let content = line_height * rows as f32;
            (state.input_bounds().size.height - content).min(px(0.))
        })
        .unwrap_or(px(0.));
    let scroll = state.scroll_offset();
    state.set_scroll_offset(point(scroll.x, end_scroll), cx);
}

/// The fixed-width `level: ` column, e.g. `info: `, `err:  ` (6 bytes).
fn level_prefix(level: &LogLevel) -> &'static str {
    match level {
        LogLevel::Info => "info: ",
        LogLevel::Warn => "warn: ",
        LogLevel::Error => "err:  ",
        LogLevel::Plain => "out:  ",
    }
}

fn level_color(level: &LogLevel, cx: &App) -> Hsla {
    let theme = cx.theme();
    match level {
        // Info keeps the log's original default text color, not `theme.info`
        // (which is purple in this theme).
        LogLevel::Info => theme.foreground,
        LogLevel::Warn => theme.warning,
        LogLevel::Error => theme.danger,
        LogLevel::Plain => theme.muted_foreground,
    }
}

impl EventEmitter<PanelEvent> for LogPanel {}

impl Focusable for LogPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl BasePanel for LogPanel {
    fn panel_name(&self) -> &'static str {
        "LogPanel"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for LogPanel {
    fn title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle(cx).contains_focused(window, cx);
        div()
            .text_color(theme::panel_title_color(focused, cx))
            .child("Log")
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for LogPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = theme::code_text(
            Editor::new(&self.editor)
                .readonly(true)
                .bordered(false)
                .p_0()
                .h_full(),
            cx,
        );

        // Clicks over the editor reach this wrapper (the editor does not stop
        // propagation), so a secondary click inside a URL's bounds opens it.
        let urls = self.urls.clone();
        let editor_state = self.editor.clone();

        div()
            .size_full()
            .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
                // A secondary (⌘) single click opens a link; alt stays with
                // the editor's column caret and double-click with selection.
                if event.click_count != 1 || event.modifiers.alt || !event.modifiers.secondary(cx) {
                    return;
                }
                for (range, url) in &urls {
                    if let Some(bounds) = editor_state.read(cx).range_to_bounds(range)
                        && bounds.contains(&event.position)
                    {
                        cx.open_url(url);
                        break;
                    }
                }
            })
            .child(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        AnyWindowHandle, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, size,
        test::TestWindowExt,
    };

    struct EditorFixture {
        state: Entity<EditorState>,
    }

    impl Render for EditorFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(Editor::new(&self.state).readonly(true).size_full())
        }
    }

    fn open_editor(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<EditorState>) {
        let opening = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: size(px(800.), px(240.)),
                    })),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let state = cx.new(|cx| {
                        EditorState::new(window, cx)
                            .line_number(false)
                            .indent_guides(false)
                            .soft_wrap(true)
                            .default_value("")
                    });
                    cx.new(move |_| EditorFixture { state })
                },
            )
        });
        cx.run_until_parked();
        let (window, fixture) = crate::test_support::ready(opening).expect("open test window");
        cx.update(|cx| (window, fixture.read(cx).state.clone()))
    }

    /// The panel keeps the end visible: after appends, the caret — the end of
    /// the text — sits inside the viewport, whether entries arrive one per
    /// frame or batched.
    #[gpui_kit::test]
    fn appended_lines_scroll_to_the_end(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);

        let (window, editor) = open_editor(cx);

        // One entry per frame, the streaming case.
        for i in 0..10 {
            cx.update_window(window, |_, window, cx| {
                editor.update(cx, |state, cx| {
                    append_line(state, format!("info: entry {i}\n"), window, cx)
                });
                window.render_frame(cx);
            })
            .unwrap();
        }

        // One batch of entries in a single update, one frame after: the
        // compile command appends a whole diagnostic list at once.
        cx.update_window(window, |_, window, cx| {
            editor.update(cx, |state, cx| {
                for i in 10..40 {
                    append_line(state, format!("info: entry {i}\n"), window, cx);
                }
            });
            window.render_frame(cx);
        })
        .unwrap();

        cx.update_window(window, |_, _, cx| {
            let geometry = editor
                .read(cx)
                .prepaint_caret_geometry()
                .expect("the editor painted");
            let viewport = geometry.input_bounds();
            let caret = geometry.cursor_bounds();
            let scroll = geometry.scroll_offset();
            assert!(
                caret.bottom() + scroll.y <= viewport.bottom(),
                "caret bottom {} + scroll {} is below the viewport bottom {}",
                caret.bottom(),
                scroll.y,
                viewport.bottom()
            );
        })
        .unwrap();
    }

    #[test]
    fn level_prefixes_are_six_ascii_bytes() {
        let prefixes = [
            (&LogLevel::Info, "info: "),
            (&LogLevel::Warn, "warn: "),
            (&LogLevel::Error, "err:  "),
            (&LogLevel::Plain, "out:  "),
        ];
        for (level, expected) in prefixes {
            let prefix = level_prefix(level);
            assert_eq!(prefix, expected);
            assert_eq!(prefix.len(), PREFIX_LEN);
            assert!(prefix.is_ascii());
        }
    }
}
