use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::{
    ActiveTheme as _, Rope, RopeExt as _,
    dock::Panel,
    input::{
        DefinitionProvider, Editor, EditorState, Position, TextDecoration, TextDecorationCollection,
    },
};
// Explicit imports, not `use gpui_kit::*`: with the test-support feature the
// glob includes GPUI's `test` macro, which shadows Rust's built-in `#[test]`
// and makes the tests module fail to expand (per gpui-kit's own docs).
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    Hsla, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Task, UnderlineStyle,
    WeakEntity, Window, div, point, px,
};
use lsp_types::{LocationLink, ShowDocumentParams, Uri};

use crate::model::log::{LogEntry, LogEvent, LogLevel, SnippetLink};
use crate::str_util::{find_paths, find_urls, path_to_file_url};
use crate::{AppState, theme};

/// Byte width of the `level: ` prefix column. The prefix is pure ASCII.
const PREFIX_LEN: usize = 6;

/// The link target that stands for the snippet in the source editor.
const SNIPPET_URI: &str = "kbox:snippet";

/// Read-only log output: compiler lines with a colored level prefix, kbox
/// status lines colored whole, links styled and opened on a secondary click.
pub struct LogPanel {
    editor: Entity<EditorState>,
    decorations: TextDecorationCollection,
    links: Vec<LogLink>,
    _subscription: Subscription,
}

/// A clickable part of the log: a URL, an absolute path or a snippet position.
struct LogLink {
    /// The link's byte range in the editor text.
    range: Range<usize>,
    uri: Uri,
    /// The snippet position [`SNIPPET_URI`] leads to; unused by other links.
    position: Position,
}

/// What the user asked for from the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogPanelEvent {
    /// Show this position in the source editor. The column counts UTF-16 units.
    OpenSnippet(Position),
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

        let panel = cx.weak_entity();
        let decorations = editor.update(cx, |state, cx| {
            let lsp = state.lsp_mut();
            lsp.definition_provider = Some(Rc::new(LogLinks(panel.clone())));
            lsp.show_document = Some(Rc::new(move |params, _, cx| {
                Self::show_document(params, &panel, cx)
            }));
            state.create_decorations_collection(Vec::new(), cx)
        });

        let logs = AppState::global(cx).logs.clone();
        let _subscription = cx.subscribe_in(&logs, window, |this, _, event, window, cx| {
            match event {
                LogEvent::Cleared => {
                    this.editor
                        .update(cx, |state, cx| state.set_value("", window, cx));
                    this.decorations.clear(cx);
                    this.links.clear();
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
            links: Vec::new(),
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
        let mut links = Vec::new();
        let mut add_link = |range: Range<usize>, uri: &str, position: Position| {
            // Text that only looks like a URL stays plain.
            let Ok(uri) = uri.parse() else { return };
            let range = (body_start + range.start)..(body_start + range.end);
            decorations.push(TextDecoration::new(range.clone(), link_style));
            links.push(LogLink {
                range,
                uri,
                position,
            });
        };
        for url in find_urls(&entry.message) {
            add_link(url.clone(), &entry.message[url], Position::default());
        }
        // Absolute paths open through the same target mechanism, as file URLs.
        for path in find_paths(&entry.message) {
            let url = path_to_file_url(&entry.message[path.clone()]);
            add_link(path, &url, Position::default());
        }
        if let Some(SnippetLink { range, location }) = &entry.link {
            let zero_based = |n: usize| u32::try_from(n.saturating_sub(1)).unwrap_or(u32::MAX);
            let position = Position::new(zero_based(location.line), zero_based(location.column));
            add_link(range.clone(), SNIPPET_URI, position);
        }

        let line = format!("{prefix}{}\n", entry.message);
        self.editor
            .update(cx, |state, cx| append_line(state, line, window, cx));
        // Append after the insert, so the ranges are validated against the new text.
        self.decorations.append(decorations, cx);
        self.links.extend(links);
    }

    /// Opens what the editor doesn't open itself: snippet positions and files.
    ///
    /// Returns `false` for a web link, which the editor hands to the browser.
    fn show_document(params: &ShowDocumentParams, panel: &WeakEntity<Self>, cx: &mut App) -> bool {
        if params.external == Some(true) {
            return false;
        }
        if params.uri.as_str() == SNIPPET_URI {
            let position = params.selection.unwrap_or_default().start;
            // A closed panel has nobody to tell.
            let _ = panel.update(cx, |_, cx| cx.emit(LogPanelEvent::OpenSnippet(position)));
        } else {
            cx.open_url(params.uri.as_str());
        }
        true
    }
}

/// Gives the log's links to its editor, which shows and follows them on a secondary click.
struct LogLinks(WeakEntity<LogPanel>);

impl DefinitionProvider for LogLinks {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let link = self.0.read_with(cx, |panel, _| {
            let link = panel
                .links
                .iter()
                .find(|link| link.range.contains(&offset))?;
            let target = lsp_types::Range::new(link.position, link.position);
            Some(LocationLink {
                origin_selection_range: Some(lsp_types::Range::new(
                    text.offset_to_position(link.range.start),
                    text.offset_to_position(link.range.end),
                )),
                target_uri: link.uri.clone(),
                target_range: target,
                target_selection_range: target,
            })
        });
        Task::ready(link.map(|link| link.into_iter().collect()))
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

impl EventEmitter<LogPanelEvent> for LogPanel {}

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

        div().size_full().child(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        AnyWindowHandle, Bounds, Modifiers, Point, TestAppContext, VisualTestContext, WindowBounds,
        WindowOptions, size, test::TestWindowExt,
    };
    use kbox_core::SnippetLocation;
    use std::cell::RefCell;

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

    #[gpui_kit::test]
    fn secondary_click_follows_links(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::init(cx);
            crate::test_support::init_app_state(None, cx);
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| LogPanel::new(window, cx))
            })
        });
        cx.run_until_parked();
        let (window, panel) = crate::test_support::ready(opening).expect("open test window");

        let opened = Rc::new(RefCell::new(Vec::new()));
        // Subscribed from the panel's own context: cross-entity subscriptions never deliver here.
        let _subscription = cx.update(|cx| {
            panel.update(cx, |_, cx| {
                let opened = opened.clone();
                cx.subscribe(&panel, move |_, _, event: &LogPanelEvent, _| {
                    let LogPanelEvent::OpenSnippet(position) = event;
                    opened.borrow_mut().push(*position);
                })
            })
        });

        let message = "main.kt:2:3: see https://e.com or /tmp/a.kt";
        cx.update_window(window, |_, window, cx| {
            panel.update(cx, |panel, cx| {
                panel.append_entry(
                    &LogEntry {
                        level: LogLevel::Error,
                        message: message.to_string(),
                        link: Some(SnippetLink {
                            range: 0..11,
                            location: SnippetLocation {
                                file: "main.kt".to_string(),
                                file_line: 2,
                                line: 8,
                                column: 3,
                            },
                        }),
                    },
                    window,
                    cx,
                );
            });
            // The kit reads the real keyboard for an inactive window.
            window.activate_window();
            window.render_frame(cx);
        })
        .expect("update test window");

        let click = |cx: &mut TestAppContext, text: &str, modifiers: Modifiers| {
            let start = PREFIX_LEN + message.find(text).expect("part of the message");
            let position = cx.read(|cx| {
                panel
                    .read(cx)
                    .editor
                    .read(cx)
                    .range_to_bounds(&(start..start + text.len()))
                    .expect("laid out")
                    .center()
            });
            let mut cx = VisualTestContext::from_window(window, cx);
            cx.simulate_mouse_move(position, None, modifiers);
            cx.run_until_parked();
            cx.simulate_click(position, modifiers);
            cx.run_until_parked();
        };
        let secondary = cx.read(Modifiers::secondary_key);

        click(cx, "main.kt:2:3", Modifiers::default());
        click(cx, "see", secondary);
        assert!(opened.borrow().is_empty());
        assert_eq!(cx.opened_url(), None);

        click(cx, "main.kt:2:3", secondary);
        assert_eq!(*opened.borrow(), [Position::new(7, 2)]);
        assert_eq!(cx.opened_url(), None);

        click(cx, "https://e.com", secondary);
        assert_eq!(cx.opened_url().as_deref(), Some("https://e.com"));

        click(cx, "/tmp/a.kt", secondary);
        assert_eq!(cx.opened_url().as_deref(), Some("file:///tmp/a.kt"));
        assert_eq!(opened.borrow().len(), 1);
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
