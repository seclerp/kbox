# kbox visual style

How the kbox desktop app (`kbox-ui`, Rust + GPUI Kit) looks, and the rules new UI follows. It describes the app as it is: values live in the theme (§8), and this guide names them and says where they apply. When you change the look on purpose, update this guide in the same change. Ideas that aren't built yet are listed in §9.

## 1. Principles

1. **Answer the compiler question.** Everything on screen helps answer *"what did the compiler do with this code?"*. Anything else waits until it's asked for, or until something goes wrong.
2. **Monospace everywhere.** One font for code and chrome alike: title bar, tabs, tree, popovers, status line.
3. **Dark first.** One dark theme today. A light theme is a second theme with the same keys (§8).
4. **Flat and dense.** 1 px lines, tight paddings, no gradients or glow. Panels, tabs, rows and popovers are square (theme radius 0). Only title-bar controls (6 px) and small tags such as `pre` (4 px) are rounded.
5. **Colour means something.** `acc` = kbox / current, green = compile and run, `warn` = warning, `err` = error and Stop, `dim` = secondary. Never decoration.
6. **No motion.** Things appear and update instantly.
7. **React, don't surprise.** The app responds to what the user just did (§6) and otherwise leaves focus and layout alone.

## 2. Tokens

The names below are what this guide and code reviews use. The values live only in `kbox-ui/assets/themes/kbox-dark.json`, under the Kit keys listed.

| Name | Kit keys | Used for |
|---|---|---|
| `bg` | `background`, `list.background`, `tab.active.background`, `highlight.editor.background` | Panel bodies, editors, the active tab |
| `fg` | `foreground`, `caret` | Primary text and code, the focused panel's title, Log `info:` lines, Run stdout |
| `dim` | `muted.foreground`, `tab.foreground`, `highlight.editor.line_number` | Unfocused panel titles, tree chevrons, line numbers, empty-panel lines, the `pre` tag, Log `out:` lines, kbox's own lines in Run |
| `line` | `border` and the other `*.border` keys | Every 1 px separator |
| `chrome` | `tab_bar.background`, `status_bar.background` | Tab bars, the status line |
| `titlebar` | `title_bar.background` | The title bar |
| `popover` | `popover.background` | Selector and compiler-args popovers |
| `hover` | `list.hover.background` | Hovered rows (tree, selector lists) |
| `selected` | `list.active.background` | The selected tree row |
| `selection` | `selection.background` | Text selection |
| `current-line` | `highlight.editor.active_line.background` | The editor's current line |
| `acc` | `primary.background`, `link`, `progress.bar.background`, `drop_target.background` | The `◆` fixed-tab marker, links, download progress, drop targets |
| `ok` | `button.success.*`, `highlight.success` | Compile and Compile & Run buttons |
| `warn` | `warning.background`, `highlight.warning` | Log `warn:` lines |
| `err` | `danger.background`, `highlight.error` | Stop, Log `err:` lines, Run stderr, error toasts |

Syntax colours sit under `highlight.syntax`: `keyword` (and `boolean`), `function`, `string`, `number` (and `constant`), `comment` (italic, and `comment_doc`), `type`. They are deliberately Darcula-like, a Kotlin developer's home turf; don't invent new hues.

## 3. Typography

- **Family:** JetBrains Mono (Regular, Italic, SemiBold, Bold), embedded in the binary, with `SF Mono`, `Menlo` and `Consolas` as fallbacks (`kbox-ui/src/theme/fonts.rs`). The same family is used for UI and code.
- **Sizes** are steps from the theme's root `font.size` (13 px), which is the only size knob:

| Role | Size | In code |
|---|---|---|
| UI text: panel titles, tree rows, selector labels, popovers, empty-panel lines | root | `theme.font_size` |
| Code: Source, file viewers, Log, Run | root + 0.5 | `MONO_FONT_STEP`, `theme.mono_font_size` |
| Status line | root − 0.5 | `STATUS_FONT_STEP`, `theme::status_text_size` |
| Button labels, the `pre` tag | Kit's own sizes | — |

- **Line height:** code and tree rows use `CODE_LINE_HEIGHT` (19.4 / 12.5, about 1.55), relative so it follows the font size.
- **Ligatures** are off in code, which must be read literally (`->`, `!=`, `===`).
- **Weights:** 400 everywhere, 600 for folders in Outputs. Italics only for comments.

## 4. Layout

```
┌───────────────────────────────────────────────────────────────────────┐
│ kbox        [compiler ▾] [target ▾] [Compile] [Compile & Run] [⚙]     │  title bar
├─────────────┬─────────────────────────────────────────────────────────┤
│ Outputs     │ ↺ ◆ Source │ main.mjs × │ …                             │  tab bars
├─────────────┼─────────────────────────────────────────────────────────┤
│ tree        │ editor or file viewer                                   │
│             ├─────────────────────────────────────────────────────────┤
│             │ Log │ Run                                               │  bottom dock
│             │ log or console                                          │
├─────────────┴─────────────────────────────────────────────────────────┤
│ status line                                                           │
└───────────────────────────────────────────────────────────────────────┘
```

- **Rows:** title bar, dock (fills the window), status line.
- **Dock** (Kit `DockArea`): Outputs on the left (256 px, full height), Source and file tabs in the center, and Log and Run as one tab group in the bottom dock (256 px) under the center. Splitters are draggable, and `shift-escape` zooms the active panel.
- **Fixed panels:** Outputs, Source, Log and Run can't be closed. File tabs close with `×` or `⌘W`.
- **Frames:** panels have no outline of their own; neighbours share a single `line`.

## 5. Components

### 5.1 Title bar

- Kit `TitleBar`: `kbox` on the left, then the controls centered with a 12 px gap: compiler selector, target selector, Compile, Compile & Run, compiler arguments.
- Every control is built on `toolbar_button` (`kbox-ui/src/workspace.rs`): a Kit `Button` with a 6 px radius and a tooltip. Build new title-bar controls the same way.
- **Compile** (Hammer icon) and **Compile & Run** (Play) use Kit's success variant at medium size. They are `occlude()`d so a click on Windows doesn't start a window drag.
- While a session runs, the button that started it becomes **Stop** (Square icon, danger variant). Every other control is disabled, and open selector popovers close.
- **Compiler arguments:** a ghost gear (Settings icon) that opens a 340 px popover with one labelled editor per pipeline stage. Each editor grows with its content from 2 to 10 rows, then scrolls.
- **Selectors** (compiler, target): ghost buttons with a dropdown caret and an ellipsized label at the root size. Popover rows have a 14 px check slot, then the label, a 24 px minimum height and a `hover` fill. The compiler list has a filter field on top. Pre-release versions get a `pre` tag: 1 px `line` border, 4 px radius, extra-small `dim` text.

### 5.2 Panels and tabs

- **Titles** are plain text in title case, coloured by `theme::panel_title_color` (§6).
- **Source** is the fixed tab: a reset button (RotateCcw, ghost, tooltip `Reset to template`; at 50 % opacity and inert while the tab is in the background), then `◆` in `acc` at 9/16 rem with a 6 px gap, then `Source`.
- **File tabs** show the file name only. The dock draws `×`.
- **Bodies** have no inner padding; content fills them.
- **Empty bodies**, and files that can't be shown, get a single centered `dim` line at the root size (e.g. `Binary files are not supported`). No illustrations, no welcome cards.

### 5.3 Outputs tree

- Kit `tree`. The output root itself is hidden; its children are the top rows.
- **Row:** root size, `CODE_LINE_HEIGHT`, 8 px right padding, and a left indent of 8 / 20 / 34 / 48 px by depth, then +14 px per level (`row_indent`).
- A 12 px `dim` chevron slot (`>` on folders, empty on files), then the label: folders at 600, files at 400.
- A fresh output directory opens the first three folder levels. After that, whatever the user expanded survives rescans.
- Double-clicking a file opens it in a read-only tab. Folders toggle from the chevron.

### 5.4 Code surfaces

- Source, file viewers, Log and Run are all Kit `Editor`s wrapped in `theme::code_text`: borderless, no padding, full height.
- **Source:** Kotlin highlighting, line numbers, indent guides, 4-space soft tabs, no wrap.
- **Diagnostics in Source:** after a compile, a wavy underline and a gutter bar on the first line, both in the severity colour (`highlight.error` / `warning` / `info`); a line with several shows the worst. Resting the pointer on the underline for 300 ms shows the message; it closes at once. Any edit clears them all.
- **File viewers:** read-only, line numbers, no wrap, highlighting picked by extension (`mjs`/`cjs` → `js`).
- **Log:** read-only, wraps, with a fixed `info:` / `warn:` / `err:` / `out:` column coloured `fg` / `warn` / `err` / `dim`. Diagnostics' `file:line:column`, URLs and paths are links. While ⌘ (Ctrl outside macOS) is held they show the hand cursor, and a click opens them; a diagnostic opens at its position in Source.
- **Run:** wraps. Stdout is `fg`, stderr `err`, kbox's own lines `dim`. The user types input at the end, and Enter sends it.

### 5.5 Status line

- One text line at the status size, `chrome` background, 1 px `line` top border, 10 px × 3 px padding. Empty for now (§9).

### 5.6 Toasts

- Errors that don't belong to a panel (a failed run, compiler catalog errors) are Kit error notifications with a title and a message. Normal events never show a toast.

## 6. States and feedback

- **Session:** Idle → Compiling → Running (Compile & Run only) → Idle. Compiling opens the bottom dock on Log, and Running switches it to Run. Only the user's own Compile or Compile & Run opens a panel; nothing else opens panels or moves focus, except ⌘-clicking a diagnostic's link in Log, which focuses Source.
- **Focus** is shown only by the panel title turning from `dim` to `fg` (and by the caret or selected row inside). Kit's focus ring is off, and nothing gets an outline.
- **Hover:** `hover` fill on rows, Kit's own hover on buttons. **Selected** tree row: `selected`. **Disabled:** Kit's disabled style.
- **Motion:** none. `theme::init` sets every Kit motion duration to zero.

## 7. Copy

- Title case for panel names and button labels (`Outputs`, `Compile & Run`). Sentence case for tooltips, placeholders and messages (`Kotlin compiler`, `No logs yet…`).
- `…` (one character) for placeholders and ongoing actions.
- Artifact names exactly as they are on disk, and compiler versions as kbox prints them.
- Every icon or icon-only button has a tooltip.

## 8. Theme file and constants

- Themes are plain GPUI Kit `ThemeSet` JSON; kbox has no theme format of its own. The default is `kbox-ui/assets/themes/kbox-dark.json`.
- `theme::init` (`kbox-ui/src/theme/mod.rs`) applies the JSON, registers the embedded font, derives the mono size, and turns off Kit's focus ring and motion.
- Values Kit has no key for are constants in `theme/mod.rs` (`CODE_LINE_HEIGHT`, `MONO_FONT_STEP`, `STATUS_FONT_STEP`), next to the helpers `panel_title_color`, `status_text_size` and `code_text`.
- Components read colours from `cx.theme()` and never hard-code hex values. A new colour goes into the JSON when Kit has a key for it, otherwise into a constant in `theme/mod.rs`.
- Sizes that belong to one component (the 6 px button radius, 256 px dock sizes, 24 px rows) stay with it. Reuse its helper rather than repeating the number.

## 9. Direction

Not built yet. These show where the UI is heading; write the real rules into the sections above when one of them ships.

- Status line: the last compile result and time, problem counts, caret position.
- Problem counts in Outputs.
- Inline hints after a line: the run result or the first diagnostic, at most one per line.
- Hover cards for meta the tree doesn't print (file size, line count).
- A `⌘P` palette for files and commands.
- Context menus on tree rows and tabs.
- Caret linking: one highlight colour for "where this code went" between Source and the generated output, plus a source-map table.
- Explorers (IR phases, DCE reachability) as tabs that open zoomed.
- Comparing two compilers' output in a diff view.
- Directive lines (`// KOTLINC_ARGS:`, `// MODULE:`…) dimmed until the caret is on them.
- Outputs as a slide-over in narrow windows.
