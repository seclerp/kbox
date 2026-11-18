# kbox visual style

The visual specification of the kbox desktop app (`kbox-app`, Rust + GPUI Kit). It is the input for building the **component palette** (theme, primitives, components) and then the app itself.

> Sources: §11 of [`kbox-research.md`](kbox-research.md) and the live sketches in [`kbox-research.html`, §11](kbox-research.html#ui) (main view, workbench wireframe, mouse/hover/menu sketch, palette, IR, DCE, comparison, completion). Every value below is taken from the sketches' stylesheet (`.term`, `.tui`, `.pane`, `.hdr`, `.files`, `.popup`, `.menu`, `.hovercard`, `.tip`, … and the `--t-*` variables). **The sketches are the target, not an approximation.** If this document and the sketches disagree, check §11 of the research doc, then fix whichever is wrong.

## Contents

1. [Design principles](#1-design-principles)
2. [Design tokens](#2-design-tokens)
3. [Typography](#3-typography)
4. [Layout and the window grid](#4-layout-and-the-window-grid)
5. [Components](#5-components)
6. [Code surfaces (editor and viewers)](#6-code-surfaces-editor-and-viewers)
7. [Glyphs and icons](#7-glyphs-and-icons)
8. [States, feedback and motion](#8-states-feedback-and-motion)
9. [Copy and labelling rules](#9-copy-and-labelling-rules)
10. [Do and don't](#10-do-and-dont)
11. [Theme file shape](#11-theme-file-shape)
12. [Component palette checklist](#12-component-palette-checklist)

---

## 1. Design principles

These rules come first; when a detail isn't specified below, derive it from them.

1. **Low cognitive load.** Every element on screen has to help answer *"what did the compiler do with this code?"* right now. Anything else is shown on hover, on demand, or only when something is wrong.
2. **Monospace everywhere.** One monospace font (JetBrains Mono) for code **and** chrome: toolbar, tree, tabs, menus, popovers, tooltips, status line. No proportional UI font, anywhere.
3. **Flat.** Square blocks and 1 px lines. **No rounded corners** on chrome, no tab "cards", no pills, no gradients, no glow, no focus rings. The only exceptions: the 2 px accent underline on the active tab, and the drop shadow under floating surfaces.
4. **Dense, like a terminal, without terminal limits.** Small type (12–12.5 px), tight paddings (2–4 px vertically), a 19.4 px code line. But: pixel-exact selection, wavy underlines, real popovers, smooth scrolling. No character-cell borders, no shortcut bar.
5. **Dark first.** One dark palette (below). A light theme is a second theme file with the same keys, later.
6. **One of each.** One status line (not four bars), one popup (`⌘P`), one highlight colour for caret linking, one badge type (problem counts).
7. **Calm by default.** Focus never moves on its own, nothing dims while compiling, nothing opens by itself. A change is shown by updating content in place, plus a badge or a status-line change.
8. **Colour means something.** Accent = "kbox / interactive / current"; green = success / run; yellow = warning; red = error; dim = secondary. Colour is never just decoration.

## 2. Design tokens

### 2.1 Base palette (the `--t-*` variables)

These keys are the contract: the HTML sketches and the app theme use **the same names**.

| Token | Hex | Used for |
|---|---|---|
| `bg` | `#1b1d23` | Panel content background, editor and viewer background, the active tab's background |
| `fg` | `#d6d9e0` | Primary text, code identifiers, active tab title |
| `dim` | `#6d7380` | Secondary text: line numbers, inactive tab titles, panel titles, tree chevrons, inline hints, directive lines, `×` close glyphs, kbd hints in menus |
| `line` | `#343842` | All 1 px separators: panel borders, splitters, tab separators, gutter separator, toolbar item separators |
| `sel` | `#2b3040` | Selection background in content trees (DCE tree, phase list), selected row in map tables |
| `acc` | `#a58bff` | Accent: active tab underline, ◆ on the fixed tab, current version folder, palette kind column, map source positions, active toggle (⌖, map), hover-card actions, drop zones |
| `ok` | `#5fbf7f` | Success (`✔ 594 ms`), Run button fill, worker icon when healthy, DCE "kept" `●` |
| `warn` | `#e0b341` | Warnings: `▲1` badge, wavy underline, warning inline hint, "changed" phase markers |
| `err` | `#ef6b6b` | Errors: `✖` counts, wavy underline, error inline hint, red `run` row, DCE "removed" `○` |

### 2.2 Syntax palette

| Token | Hex | Style | Applies to |
|---|---|---|---|
| `kw` | `#cc7832` | regular | Keywords (`fun`, `val`, `import`, `function`, `return`, `export`), IR node kinds (`FUN`, `BLOCK_BODY`, `CALL`) |
| `fn` | `#ffc66d` | regular | Function names at declaration, called function names, IR expression kinds (`FUN_EXPR`), palette match highlight |
| `str` | `#6a8759` | regular | String literals |
| `num` | `#6897bb` | regular | Numbers |
| `cm` | `#808080` | *italic* | Comments |
| `ty` | `#a9b7c6` | regular | Type names (`Unit`, `String`) |
| `dir` | = `acc` | semibold (600) | Directive names (`// MODULE:`, `// KOTLINC_ARGS:`) **only when the directive line is "lit"** (under the caret or the pointer); otherwise the whole line is `dim` (see §6.4) |

Syntax colours are deliberately Darcula-like (a Kotlin developer's home turf); don't invent new hues.

### 2.3 Surface (elevation) colours

The palette has three flat layers plus floating surfaces. These hex values are used literally in the sketches; give them names in the theme.

| Token (proposed name) | Hex | Used for |
|---|---|---|
| `surface.window` | `#1b1d23` (= `bg`) | Panel bodies, editor, viewers |
| `surface.chrome` | `#22252c` | Toolbar, panel headers / tab bars, status line |
| `surface.chrome-alt` | `#1f2128` | Secondary in-panel header strips (e.g. the IR tab's `after <phase> ▾` strip), code spans inside hover cards |
| `surface.titlebar` | `#2a2d35` | Native-looking window title bar (macOS traffic lights) in mockups; in the app, the OS draws this |
| `surface.popover` | `#2a2e38` | `⌘P` palette, completion popup, context menu, hover card |
| `surface.tooltip` | `#3a3f4b` | Tooltips |
| `border.popover` | `#454a57` | 1 px border of every floating surface; separators inside the palette |
| `border.popover-inner` | `#3c414d` | Separators inside menus (`hr`) and hover cards (header/footer rules) |
| `row.hover` | `#262a35` | Pointer hover on clickable tree rows |
| `row.selected` | `#33395a` | Selected row in the OUTPUTS tree |
| `row.selected-popover` | `#3d4560` | Selected row in popovers (palette, completion, menus); menu selected text becomes `#ffffff` |
| `text.chrome` | `#aab0bc` | Chrome text that is secondary but not dim: compiler chip label, status line text, hover-card body |
| `text.on-fill` | `#111111` | Text on filled controls (Run button) |
| `overlay` | `rgba(10, 11, 15, 0.45)` | Scrim behind the `⌘P` palette **only** (nothing else dims the window) |
| `shadow.popover` | `0 6px 18px rgba(0,0,0,0.5)` | Every floating surface |
| `shadow.palette` | `0 10px 30px rgba(0,0,0,0.6)` | The `⌘P` palette (slightly stronger, it's modal) |

### 2.4 Highlight and diff colours

| Token | Hex | Used for |
|---|---|---|
| `hl.link` | `#3a3260` | **The** caret-linking colour: "where the code under the caret went" (in the viewer) and the caret's own span (in SOURCE). One colour only |
| `hl.link-alt` | `#2f4a3a` | Secondary link colour, **only on hover** (e.g. "where this came from" when the pointer rests on a generated range). Never shown together with `hl.link` by default |
| `diff.add` | `#1f3a2a` | Added lines (full-line background) in IR phase diffs and compiler comparison |
| `diff.del` | `#43232a` | Removed lines (full-line background) |
| `caret.block` | `fg` on `bg` (inverted) | The caret cell in mockups. In the app use a 2 px `fg` bar caret (desktop editor), not a block |
| `dropzone` | border `acc` 1 px dashed, fill `rgba(165,139,255,0.10)` | Drop targets (file drop; later: dock drop) |

### 2.5 Sizes, spacing and borders

| Token | Value | Notes |
|---|---|---|
| `border.width` | 1 px | Everywhere. Adjacent panels share one line (no double borders) |
| `tab.indicator` | 2 px, `acc`, at the bottom edge | Drawn *inside* the tab (inset), no layout shift |
| `radius` | **0** | Chrome, popovers, menus, tooltips, hover cards, code spans in hover cards. (Only the tiny `hl.*` backgrounds in text may have ≤ 2 px rounding; prefer 0) |
| `space.1` | 2 px | Vertical padding of menu rows, palette rows, tooltip; tree list vertical padding |
| `space.2` | 4 px | Vertical padding of tabs, panel titles, hover-card sections, palette footer |
| `space.3` | 6–8 px | Tree row horizontal padding (8), palette input vertical padding (6) |
| `space.4` | 10 px | Horizontal padding of tabs, toolbar items, status-line items, menu rows, popover rows, code text after the gutter |
| `gap.inline` | 10 px | Between columns in popover rows (kind · label · detail) |
| `indent.tree` | 8 / 20 / 34 / 48 px | Left padding by depth 0 / 1 / 2 / 3 (≈ 14 px per level after the first) |
| `gutter.width` | 34 px | Line numbers right-aligned, 8 px right padding, then a 1 px `line` separator |
| `line.code` | 19.4 px | At 12.5 px font (`line-height ≈ 1.55`) |
| `hint.offset` | 3 ch | Gap between the end of a code line and its inline hint |
| `popover.min-width` | 290 px (completion), 230 px (menu) | Hover card: 330–360 px fixed width, wraps |
| `palette.width` | 78 % of the window, top offset 48 px | Centered horizontally |

## 3. Typography

- **Family:** `JetBrains Mono`, embedded in the app. Fallbacks: `SF Mono`, `Menlo`, `Consolas`, `monospace`. Configurable (family, editor size, UI size), but the default *is* the look.
- **Ligatures:** off by default (compiler output must be read literally: `->`, `!=`, `===`).
- **One family, a few sizes, two weights:**

| Role | Size | Weight | Colour |
|---|---|---|---|
| Code (editor, viewers, IR, map tables, run output) | 12.5 px | 400 | per syntax token, `fg` default |
| Chrome: toolbar, tab titles, panel titles, tree rows, menus, popovers, hover cards | 12 px | 400 | `fg` / `dim` / `text.chrome` |
| Status line, tooltips, secondary strips, panel-header right-side controls | 11.5 px | 400 | `text.chrome` |
| Kbd hints inside buttons, menus, tooltips, palette | 10.5 px | 400, 75 % opacity | inherits, or `dim` in menus |
| Small glyphs (◆, ●, `▾` on chips) | 9–10 px | — | see §7 |
| Emphasis: snippet name in toolbar, tree group names (`js`, `ir`), current version folder, Run label, palette match | same size | **600–700** | — |

- **No italics** except code comments (`cm`).
- **No uppercase transforms** except the fixed panel names `OUTPUTS` and `SOURCE`, which are written in capitals in the label itself.
- Numbers in the status line use the same font (monospace keeps `594 ms` from jittering as it changes).

## 4. Layout and the window grid

### 4.1 Workbench

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ toolbar (surface.chrome)                                                     │  ~22 px
├─ progress line (2 px, only while compiling) ─────────────────────────────────┤
├──────────────┬───────────────────────────────┬───────────────────────────────┤
│ OUTPUTS      │ ◆ SOURCE · lambda.kt ●        │ main.mjs × │ stdout ×   map ⌖ │  tab bars (surface.chrome)
├──────────────┼───────────────────────────────┼───────────────────────────────┤
│ tree         │ editor                        │ viewer                        │  bodies (surface.window)
│              │                               │                               │
├──────────────┴───────────────────────────────┴───────────────────────────────┤
│ status line (surface.chrome)                                                 │  ~20 px
└──────────────────────────────────────────────────────────────────────────────┘
```

- **Columns (default):** OUTPUTS `256 px` fixed · SOURCE `1fr` · VIEWER `1.2fr`. All splitters are draggable; a splitter is the 1 px `line` with a wider invisible hit area (≈ 6 px).
- **Rows:** toolbar · panels (fill) · status line. Nothing else. There is no buffer line, no diagnostics bar, no shortcut bar.
- **Panel frame:** each panel is a 1 px `line` box; neighbours overlap their borders by half a pixel, so the seam is a single line. **The focused panel is not outlined in accent**; focus is shown only by its header title turning from `dim` to `fg` (and by the caret / selected row inside it).
- **Maximize:** a maximized panel takes the whole panel row; the toolbar and status line stay. Explorers (IR, DCE, comparison) are just maximized viewer tabs, not separate screens.
- **Narrow windows (< ~1 100 px):** OUTPUTS becomes a slide-over panel from the left (same styling, `shadow.popover` on its right edge), and closes after you open something. Below the mobile breakpoint in the HTML, panels stack; the app doesn't need that.
- **Two-panel variant** (`.tui.wb.two`, used in comparison and some explorers): `290 px` + `1fr`.

### 4.2 Z-order

`panels` < `progress line` < `palette scrim + palette` < `menus, hover cards, tooltips` < `drag feedback / drop zone`. Only one transient surface (menu, hover card or tooltip) is visible at a time.

## 5. Components

Each component lists **anatomy → tokens → states → behaviour notes**. "Kit" names the GPUI Kit building block it's expected to wrap; style it to match, don't accept Kit defaults (Kit's rounding, paddings and proportional font must be overridden).

### 5.1 Toolbar (`Toolbar`)

- **Anatomy (left → right):** snippet name · compiler chip · *(spacer)* · Run button. Nothing else. No flags chip, no mode indicators.
- **Container:** `surface.chrome`, 1 px `line` bottom border, height ≈ 22 px, items vertically centered, no gap; each item has `padding: 3px 10px` and a 1 px `line` **right** separator (the Run button has none).
- **Snippet name:** `fg`, weight 700. Not editable here.
- **Compiler chip** (Kit: ghost button + dropdown menu): label `dist:kotlin-alpha 2.5.255-SNAPSHOT` in `text.chrome`, followed by ` ▾` in `dim` at 10 px. Hover: label → `fg`, background `row.hover`. Open: a context-menu-styled dropdown (§5.10) listing providers and versions.
- **Run button** (Kit: primary button): fill `ok`, text `text.on-fill` weight 700, label `▶ Run`, then the kbd hint `⌘S` at 10.5 px, 75 % opacity, 6 px left margin. Square. Hover: fill brightened ~8 %. Pressed: darkened ~8 %. While compiling: label stays, the progress line shows activity (the button doesn't change into a spinner). Tooltip (§5.12): `Save, compile and run ⌘S · last: klib 142 · link 388 · run 64 ms`.

### 5.2 Progress line (`ProgressLine`)

- A 2 px bar directly under the toolbar, full window width, colour `acc`, indeterminate (a moving segment). Visible **only** while compiling. It overlays the top edge of the panels, so nothing moves when it appears.
- A determinate variant (same 2 px, `acc` fill on `line` track) is used for compiler downloads.

### 5.3 Panel and panel header (`Panel`, `PanelHeader`)

- **Header:** `surface.chrome`, 1 px `line` bottom border, font 12 px. Left: either a **title** (`OUTPUTS`, `padding 4px 10px`, `dim`; `fg` when the panel is focused, ellipsized) or a **tab bar** (§5.4). Right side (`margin-left: auto`): small controls at 11.5 px, `dim`, `padding 4px 10px`, e.g. `⋯` in OUTPUTS, `map` and `⌖` in VIEWER.
- **Body:** `surface.window`, scrolls independently, clips its content. Scrollbars: thin (≈ 6 px), `line`-coloured thumb, no track, shown on hover/scroll only.
- **Empty body:** nothing, or a single centered `dim` line (e.g. `⌘S to run` in SOURCE when never compiled). No illustrations, no welcome cards.

### 5.4 Tabs and tab bar (`TabBar`, `Tab`)

- **Tab:** `padding 4px 10px`, 1 px `line` right separator, font 12 px, no rounding, no background card.
  - *Inactive:* title `dim`, background = header (`surface.chrome`).
  - *Hover:* title `fg`; the close `×` appears.
  - *Active:* title `fg`, background `bg` (the tab "opens into" the panel body), **2 px `acc` underline** inset at the bottom.
  - *Preview (reused) tab:* identical styling (the italic convention is not shown as a feature); it becomes a kept tab on double click or edit.
- **Close glyph:** `×` at 11 px, `dim`, 7 px left margin; visible on hover and on the active tab; hover on `×` → `fg`.
- **Unsaved marker:** a round `●` at 9 px, `fg`, 7 px left margin, raised 1 px, **after the title, only when there are unsaved changes; nothing otherwise**. On closable tabs it replaces the `×` until hover (like every major editor).
- **Fixed tab (SOURCE):** prefixed with `◆` (9 px, `acc`, 6 px right margin), title `SOURCE · lambda.kt`. Never shows `×`; `⌘W` does nothing; its context menu has no close items. Its `●` sits where the close button would be.
- **Version suffix:** tabs from another compiler folder carry it in the title, `main.mjs · 2.2.20`, the suffix in `dim`.
- **Tab bar end controls:** text toggles (`map`, `⌖`), 10 px left margin each, `dim` when off, **`acc` when on**, each with a tooltip (`Map view: the source map as a table`, `Follows caret`). No toggle boxes or switches.
- **Overflow:** horizontal scroll of the tab strip; no dropdown chevron in v1.

### 5.5 OUTPUTS tree (`OutputsTree`, `TreeRow`)

- **Kit:** tree on a virtual list (hundreds of rows in per-file mode).
- **Row:** single line, `white-space: pre`, font 12 px, horizontal padding 8 px + depth indent (§2.5), height = font line height (~19 px). Click target = full row width.
- **Group row** (`js`, `ir`, `dce`, `run`, `problems`, `klib`, `meta`): weight 600, chevron `▾`/`▸` before the name; leaf groups (`dce`, `run`, `problems`) are aligned with two spaces where the chevron would be.
- **File row** (`main.mjs`, `main.kt`): weight 400, `fg`. Library rows (with *Show all outputs*) look the same; source-map rows, when shown, are prefixed with a `dim` `└ `.
- **Version rows:** the current version folder (only when more than one exists) in `acc`, weight 600; `▸ Other versions` and older version folders in `dim`, weight 400, with 10 px extra top margin to separate them from the current outputs.
- **Right-aligned badge** (`margin-left: auto`, 8 px left padding): **only problem counts**, e.g. `▲1` in `warn`, `✖2` in `err`. No sizes, no counts, no line numbers in rows. The `run` row's whole label turns `err` when the run fails.
- **States:** hover `row.hover`; selected `row.selected`; focused + selected: same fill (focus is the panel title); keyboard cursor = selection.
- **Hover card** on a row (§5.11) shows the meta the tree doesn't print: `main.mjs · 1.3 KB · 40 lines`, `dce · kept 214 · removed 3 891`.
- **Header controls:** `⋯` opens a small menu: **Show all outputs** (checkable), **Filter** (`⌘F`). When filtering, an input row appears at the top of the tree (styled like the palette input, §5.9) and matching characters use `fn` + weight 700.
- **Comparison mode:** rows that differ get a right-aligned `Δ 6` in `warn`; identical ones show nothing (or `○` in `dim` in the IR phase list).

### 5.6 Status line (`StatusLine`)

- **Container:** `surface.chrome`, 1 px `line` top border, font 11.5 px, `text.chrome`, items `padding 3px 10px`, no separators.
- **Anatomy (left → right):** result `✔ 594 ms` (`ok`) or `✖ 2 errors` (`err`) or `○ not compiled` (`dim`) or `compiling…` (`dim`) · problem counts `▲1` (`warn`), `✖2` (`err`), each clickable (opens `problems`) · *(spacer)* · caret position `main.kt:4:5` · worker icon `⚙`.
- **Worker icon:** `⚙` in `ok` when warm, with tooltip `worker warm`. It becomes **text only when something is wrong**: `worker cold · starting…` (`warn`), `worker crashed · restart` (`err`, `restart` is a link-styled action in `acc`).
- **Comparison mode:** both results, `✔ local 594 ms · ✔ 2.2.20 611 ms`.
- Nothing else, ever: no "saved", no `Kotlin · snippet`, no compiler name, no per-step timings (those are in the Run tooltip).

### 5.7 Code view (`CodeView`) — editor and read-only viewers

See §6 for text rendering. Chrome:

- **Gutter:** 34 px, line numbers right-aligned in `dim`, 8 px right padding, 1 px `line` right border, not selectable. Gutter markers (diagnostic `●` in severity colour, changed-line marks) sit left of the numbers.
- **Text area:** 10 px left padding, no wrap by default (horizontal scroll for wide JS lines).
- **Current line:** a very subtle full-width background (`sel` at ~50 % or `#20232a`), only in the focused editor. Optional; keep it barely visible.
- **Secondary strip** (`after InlineFunctionsLowering ▾`, `☐ mine only`): 11.5 px, `dim`, `surface.chrome-alt`, `padding 2px 10px`, 1 px `line` bottom border. Pickers in it are `acc` text with ` ▾`. Use it only inside viewers that genuinely have a mode (IR phase picker, *mine only*); the plain JS tab has none.
- **Banner** (one line, same strip style, text `warn`): only for exceptional states, e.g. `from an older snippet text · Run with 2.2.20`, `not produced by the last compile · open main.kt.mjs`. Actions in `acc`.

### 5.8 Tables (`DataTable`) — map view, DCE lists

- **Kit:** virtualized table with resizable columns.
- Same font and line height as code (12.5 px / 19.4 px). Header row `dim`, no fill, 1 px `line` bottom border. No vertical grid lines, no zebra stripes.
- Source positions (`main.kt:4:5`) in `acc`; generated positions in `fg`; descriptions in `dim`. The row matching the caret uses `sel` as a full-row background.

### 5.9 `⌘P` palette (`Palette`)

- **Scrim:** `overlay` over the whole window (the only dimming kbox ever does).
- **Box:** width 78 % of the window, 48 px from the top, centered; `surface.popover`, 1 px `border.popover`, **square**, `shadow.palette`, font 12 px.
- **Input row:** `padding 6px 10px`, prompt glyph `›` in `dim`, typed text `fg`, 1 px `border.popover` bottom rule. The prefix (`>` or `:`) stays visible as typed text.
- **Result rows:** `padding 2px 10px`, gap 10 px: **kind** column (30 px, `acc`: `js`, `ir`, `dce`, `src`, `run`, `cmd`) · **label** (`fg`, matched characters `fn` + 700) · **detail** (`margin-left: auto`, `dim`, e.g. a shortcut for commands). The selected row has `row.selected-popover` and a `▸` in place of the leading space.
- **Footer:** `padding 4px 10px`, 1 px top rule, `dim`: `↩ open · > commands · : kbox commands · Esc close`.
- No sizes, badges or icons in rows.

### 5.10 Context menu and dropdown (`Menu`, `MenuItem`)

- **Box:** `surface.popover`, 1 px `border.popover`, square, `shadow.popover`, `padding 2px 0`, min-width 230 px, font 12 px. Anchored at the pointer (context menu) or under the chip (dropdown).
- **Item:** `padding 2px 10px`, label `fg`; optional kbd hint right-aligned (`margin-left: auto`, 16 px left padding, `dim`, 10.5 px); optional inline detail in `dim` (e.g. `Copy address  js:main/main.mjs`). Hover/keyboard selection: `row.selected-popover`, text `#ffffff`.
- **Separator:** 1 px `border.popover-inner`, 2 px vertical margin.
- **Checkable item:** a leading `✓` in `acc` when on (e.g. *Show all outputs*, *Mine only*); no checkboxes.
- **Disabled item:** `dim`, no hover fill.
- Typical content (OUTPUTS row): Open `↩` · Keep open `⌘↩` · Map view · ─ · **Compare with…** · ─ · Copy address · Copy path · Reveal in Finder. The expert views (*Open in IR explorer*, *Why is this kept?*) live only here and in the palette.

### 5.11 Hover card (`HoverCard`)

- **Box:** `surface.popover`, 1 px `border.popover`, square, `shadow.popover`, fixed width 330–360 px, font 12 px, line-height 1.5, wraps.
- **Header** (`padding 4px 10px`, 1 px `border.popover-inner` bottom): severity or kind + location, e.g. `▲ warning` (`warn`) `· main.kt:3:9` (code span).
- **Body** (`padding 4px 10px`, `text.chrome`): message; signature as a code span; provenance in `dim` (`(from the analysis worker, kotlin-alpha)`).
- **Footer** (`padding 4px 10px`, 1 px top rule, gap 12 px): actions as plain `acc` text, e.g. `Inline variable · Show in problems · Jump to JS ⌥⌘J`.
- **Code spans inside:** `surface.chrome-alt` background, `fg`, radius 0.
- Appears after a short hover delay (~400 ms), stays while the pointer is over it, and never takes focus.

### 5.12 Tooltip (`Tooltip`)

- `surface.tooltip`, 1 px `border.popover`, square, `padding 2px 8px`, 11.5 px, `fg`, single line (`nowrap`). Kbd hint inline at 10.5 px, 75 % opacity.
- Every button and toggle has one, always including its current shortcut.

### 5.13 Completion popup (`CompletionList`)

- Anchored under the caret. `surface.popover`, 1 px `border.popover`, square, `shadow.popover`, min-width 290 px, 12 px.
- **Row:** `padding 1px 10px`, gap 10 px: kind glyph column (16 px, `dim`: `ƒ` function, `v` value, `c` class, `-X` argument, `φ` phase, `//` directive) · label (`fg`, typed prefix in `fn` 700) · detail/type (`margin-left: auto`, `dim`). Selected: `row.selected-popover`.
- Directive, argument and phase completion use the same component (§11.9 of the research doc).

### 5.14 Inline hint (`InlineHint`)

- Rendered after the last character of a line, `hint.offset` (3 ch) gap, never wraps the line, not selectable, not copied.
- Default: `dim` at 75 % opacity (run result `→ hi kbox`). Warning: `warn` (`▲ inline l`). Error: `err`. Same font size as code.
- At most **one hint per line** (the run result or the first diagnostic). Long messages are truncated with `…`; the full text is in the hover card.

### 5.15 Badge (`CountBadge`)

- Text-only: glyph + number, `▲1` (`warn`), `✖2` (`err`). No pill, no fill, no border. Used in the tree (`problems`) and the status line, nowhere else.
- The research HTML also has a bordered variant (`.badge-t`: 10.5 px, 1 px `line` border, `dim`). Keep it only for non-actionable tags inside explorers (e.g. `[entry]` in the DCE tree), and prefer plain `dim` text there too.

### 5.16 Diff view (`DiffView`)

- **Unified** (narrow viewer) or **side by side** (maximized). Same code view, with full-line `diff.add` / `diff.del` backgrounds; no `+`/`-` columns needed (optional in a narrow gutter).
- The header strip shows a summary `+4 −5` (`ok` / `err`) and the two sides' labels, e.g. `release:2.2.20 · js/main.mjs` vs `dist:kotlin-alpha@5c1e · js/main.mjs`, plus a `Swap sides` text action in `acc`.
- Synchronized scrolling; `F7` / `⇧F7` move between changes; the current change gets a 2 px `acc` marker in the gutter.

### 5.17 Explorer lists (`PhaseList`, `ReachabilityTree`)

- Same row metrics as the OUTPUTS tree (`padding 0 8px`, 12 px). Selected: `sel`.
- Phase list: `●` in `warn` marks phases that changed *your* files; unchanged ones have no marker (or `○` `dim` in comparison).
- DCE tree: `●` `ok` = kept, `○` `err` = removed; a reason in `dim` after the name (`removed · inline, no calls left`); tab-like header filters `kept (214)` / `removed (3 891)` use the tab component.

### 5.18 Drop zone (`DropZone`)

- 1 px dashed `acc` border, `rgba(165,139,255,0.10)` fill, centered label in `acc` 12 px (`Open snippet`, later `Split right`). Shown only during a drag.

### 5.19 Window chrome

- macOS: native traffic lights; the title is `lambda.kt — kbox` (no command line, no flags). On Linux/Windows the menu bar lives inside the window, styled like the toolbar (`surface.chrome`, 12 px, items `padding 3px 10px`, open menu = §5.10).
- Menu bar: kbox · File · Edit · View · Compile · Go · Window · Help.

## 6. Code surfaces (editor and viewers)

### 6.1 Rendering

- tree-sitter spans → `TextRun`s on shaped lines; selection and current line are quads painted under the text.
- **Selection:** `sel` background (in popovers, `row.selected-popover`), pixel-exact, per panel. Rectangular selection with `⌥`-drag.
- **Caret:** 2 px bar in `fg`, blinking at the OS rate (or steady, configurable). In read-only viewers, the caret is shown only when the viewer is focused.

### 6.2 Diagnostics

- Wavy underline in the severity colour (`err`, `warn`), offset ≈ 3 px under the baseline, on the exact range.
- Gutter `●` in the severity colour.
- The first diagnostic of a line as an inline hint (§5.14); the full message in the hover card (§5.11).

### 6.3 Caret linking

- With `⌖` on: the code under the caret in SOURCE and everything it maps to in the viewer get **`hl.link`** as the text background. **Only one colour.** Shown only when the caret is on code that maps; otherwise nothing is highlighted (no "nothing maps" message).
- The provenance of a generated range (`main.kt:4:5 · inlined from lib.kt:2`) appears only in its hover card; `hl.link-alt` may tint the range under the pointer.
- No `◀` annotations, arrows or connector lines.

### 6.4 Directive lines

- `// KOTLINC_ARGS:`, `// MODULE:`, `// FILE:`, `// KBOX_*`, `// LANGUAGE:`: the **whole line is `dim`**, weight 400, no italics, no syntax colours ("settings, not code").
- When the caret is on the line or the pointer hovers it, the line is **lit**: the directive name in `acc` 600, arguments in `fg`, phase names in `fn`.
- Unknown box-test directives stay dim and get an inline hint `ignored by kbox`.
- Long `KOTLINC_ARGS` lines run past the right edge like any long line; users split them across several directive lines.

### 6.5 Folding (*mine only*)

- Folded library ranges collapse to one `dim` line: `…  2 131 more lines`. No fold arrows in the gutter in v1.

## 7. Glyphs and icons

kbox's iconography is **mostly text glyphs in the monospace font**, coloured by meaning. GPUI Kit's built-in icon set is used only where a glyph doesn't exist (e.g. the window's own controls); no Nerd Font.

| Glyph | Meaning | Colour |
|---|---|---|
| `▾` / `▸` | Expanded / collapsed (tree, version folders) | `dim` or inherit |
| `▾` (10 px, after a label) | Dropdown chip / picker | `dim` |
| `◆` | Fixed (non-closable) tab | `acc` |
| `●` (9 px, in a tab) | Unsaved changes | `fg` |
| `×` | Close tab | `dim` → `fg` on hover |
| `▶` | Run | `text.on-fill` on `ok` |
| `✔` | Success | `ok` |
| `✖` | Errors / failure | `err` |
| `▲` | Warnings | `warn` |
| `○` | Not compiled / removed / unchanged | `dim` (status), `err` (DCE removed) |
| `●` (in lists) | Changed phase / kept declaration / gutter diagnostic | `warn` / `ok` / severity |
| `Δ n` | Differs between compilers (comparison only) | `warn` |
| `→` | Run result in an inline hint | `dim` |
| `⌖` | Follows caret toggle | `dim` / `acc` |
| `⋯` | Panel menu | `dim` |
| `⚙` | Worker | `ok` when warm |
| `›` | Palette prompt | `dim` |
| `└` | Child artifact (map under its JS) | `dim` |

Shortcuts are written in macOS notation (`⌘S`, `⌥⌘J`, `⌘⇧↩`) and rendered as plain text, never as key caps. On Linux/Windows, `⌘` → `Ctrl`, `⌥` → `Alt`.

## 8. States, feedback and motion

### 8.1 Compile lifecycle

| State | Toolbar | OUTPUTS | SOURCE | VIEWER | Status line |
|---|---|---|---|---|---|
| Never compiled | normal | empty | template + one `dim` hint `⌘S to run` | empty | `○ not compiled` |
| Compiling | progress line | unchanged | editable | unchanged, **not dimmed** | `compiling…` |
| Success | normal | refreshed in place | inline hints, gutter markers | tabs refreshed in place; first compile opens the main JS as a preview tab **without focus** | `✔ 594 ms` |
| Compile error | normal | `problems` badge `✖n`; missing outputs disappear | wavy underlines, gutter `●`, first error as a hint | banner `not produced by the last compile`; nothing opens | `✖ 2 errors` |
| Run failure | normal | `run` row in `err` | failing line marked, exception as hint | nothing opens | `✖ run failed · exit 1` |

### 8.2 Interaction states (all components)

| State | Treatment |
|---|---|
| Hover (rows) | `row.hover` fill |
| Hover (text controls, tabs, chips) | text `dim`/`text.chrome` → `fg` |
| Selected (tree) | `row.selected` fill |
| Selected (popovers) | `row.selected-popover` fill, white text in menus |
| Active tab | `bg` fill + 2 px `acc` underline |
| On (toggles) | `acc` text |
| Focused panel | header title `fg` (no outline, no ring) |
| Disabled | `dim`, no hover |
| Pressed (buttons) | fill darkened ~8 % |

### 8.3 Motion

- Practically none. Popovers, menus and tooltips appear instantly (≤ 80 ms fade at most). No slide, scale or bounce, except the OUTPUTS slide-over in narrow windows (≤ 150 ms).
- The progress line is the only continuous animation.
- Content updates replace in place without transitions; scroll position and caret are preserved.

### 8.4 Focus rules

- Focus never moves on its own (not on compile errors, not on first compile, not on run failure).
- `Esc` closes the top transient surface, then restores a maximized panel, then returns focus to SOURCE.
- `F6` cycles OUTPUTS → SOURCE → VIEWER.

## 9. Copy and labelling rules

- **Lowercase, terse, literal.** `problems`, `run`, `not compiled`, `compiling…`, `worker cold · starting…`. Panel names `OUTPUTS` and `SOURCE` are the only capitals.
- **Middle dot `·` separates facts** in one line (`✔ 594 ms · ▲1`, `main.mjs · 2.2.20`). Use `…` (one character) for ongoing actions and truncation.
- **No counts or sizes in persistent chrome** (`16 outputs`, `1.3K`, `kept 214` live in hover cards only). No revision numbers anywhere.
- **No command lines or flags in titles**; compiler arguments live in the snippet's `// KOTLINC_ARGS:` lines.
- Real artifact names as they are on disk (`main.mjs`, `kotlin-kotlin-stdlib.mjs`), compiler ids as kbox prints them (`dist:kotlin-alpha 2.5.255-SNAPSHOT`, `release:2.2.20`).
- Every action has a tooltip that names it and its shortcut.

## 10. Do and don't

| Do | Don't |
|---|---|
| Monospace for every label | Use a system/proportional font for chrome |
| Square corners, 1 px lines | Rounded tabs, pills, cards, gradients |
| One accent underline on the active tab | Filled/raised tab "cards" or coloured tab backgrounds |
| Show state with a colour change on existing text | Add banners, toasts or extra bars for normal events |
| One highlight colour for caret linking | Two colours plus arrows/annotations |
| Badges only for problems, `run` turns red | Size/count columns, "N outputs" labels |
| Dim directive lines | Syntax-colour directives like code |
| Keep focus where the user is | Auto-focus `problems` or open tabs on errors |
| A thin progress line | Dimming panels or spinners on every compile |
| Hover cards for meta | Persistent meta columns or info panels |
| Text toggles (`map`, `⌖`) in `dim`/`acc` | Checkbox/switch widgets in tab bars |
| Context menus and the palette for expert views | Toolbar buttons for IR/DCE/compare |

## 11. Theme file shape

Themes are plain GPUI Kit theme files (the `ThemeSet` JSON format Kit loads natively); kbox has no theme format or token model of its own. The default dark theme is `kbox-ui/assets/themes/kbox-dark.json`, with the values below written straight into Kit's keys (`background`, `foreground`, `border`, `primary.background`, `list.hover.background`, `highlight.syntax.*`, …). The design palette, keyed like the sketches' `--t-*` variables, for reference:

```toml
name = "kbox dark"

[font]
family = "JetBrains Mono"
code_size = 12.5
ui_size = 12.0
small_size = 11.5
ligatures = false

[base]
bg   = "#1b1d23"
fg   = "#d6d9e0"
dim  = "#6d7380"
line = "#343842"
sel  = "#2b3040"
acc  = "#a58bff"
ok   = "#5fbf7f"
warn = "#e0b341"
err  = "#ef6b6b"

[syntax]
kw  = "#cc7832"
fn  = "#ffc66d"
str = "#6a8759"
num = "#6897bb"
cm  = { color = "#808080", italic = true }
ty  = "#a9b7c6"
dir = { color = "acc", weight = 600 }   # lit directive name; unlit directive lines use `dim`

[surface]
chrome     = "#22252c"
chrome_alt = "#1f2128"
titlebar   = "#2a2d35"
popover    = "#2a2e38"
tooltip    = "#3a3f4b"
overlay    = "rgba(10, 11, 15, 0.45)"

[border]
popover       = "#454a57"
popover_inner = "#3c414d"

[row]
hover             = "#262a35"
selected          = "#33395a"
selected_popover  = "#3d4560"

[text]
chrome  = "#aab0bc"
on_fill = "#111111"

[highlight]
link         = "#3a3260"
link_alt     = "#2f4a3a"
diff_add     = "#1f3a2a"
diff_del     = "#43232a"
current_line = "#20232a"   # editor current-line background (§5.7)

[metrics]
radius          = 0
border          = 1
tab_indicator   = 2
code_line       = 19.4
gutter_width    = 34
outputs_width   = 256
```

At startup kbox parses the JSON into Kit's `ThemeConfig`, applies it, and turns off Kit's focus ring and motion. Components read colours from Kit's `Theme` (`cx.theme()`), e.g. `acc` is `primary`. The few values Kit has no key for (code line height, no ligatures) are constants in `kbox-ui/src/theme/mod.rs`; anything else Kit can't express (inline hints, caret linking, directive dimming, wavy underlines) gets a constant there when it's built.

## 12. Component palette checklist

Build these as a reusable palette (a gallery/story window that renders each component in all its states with the default theme), in roughly this order:

1. **Theme & tokens:** GPUI Kit theme JSON, font embedding.
2. **Primitives:** `Text` (roles from §3), `Glyph` (§7), `Kbd` (inline shortcut text), `Separator` (1 px), `Scrollbar`.
3. **Controls:** `Button` (primary = Run, ghost = chip), `Chip` (label + `▾`), `TextToggle` (`map`, `⌖`), `CountBadge`, `Tooltip`.
4. **Containers:** `Toolbar`, `ProgressLine`, `Panel` + `PanelHeader`, `Splitter`, `StatusLine`, `Banner`/secondary strip, `SlideOver`.
5. **Tabs:** `TabBar`, `Tab` (inactive / hover / active / preview / unsaved / fixed / version-suffixed).
6. **Lists:** `TreeRow` and `OutputsTree` (group, file, child, version, badge, red run, hover, selected, filtered), `PhaseList`, `ReachabilityTree`, `DataTable`.
7. **Floating:** `Menu`/`MenuItem` (kbd, detail, checkable, disabled, separator), `HoverCard` (header/body/footer), `CompletionList`, `Palette` (input, rows, footer, scrim), `DropZone`.
8. **Code:** `CodeView` (gutter, syntax runs, selection, caret, current line), `InlineHint`, diagnostics (wavy underline, gutter dot), caret-linking highlight, directive dimming/lighting, fold line, `DiffView` (unified, side by side).
9. **Compositions** to validate against the sketches: the §11.2 main view, the §11.12 mouse sketch (menu + hover card + tooltip), the §11.4 palette, the §11.5 IR explorer, the §11.7 comparison. Put the HTML sketch and the app screenshot side by side; they should be indistinguishable apart from text rendering.

**Acceptance criteria for the palette:** monospace everywhere; zero rounded corners; only the tokens above (no ad-hoc hex values in components); every interactive element has hover, selected/active and disabled states and a tooltip with its shortcut; nothing animates except the progress line.
