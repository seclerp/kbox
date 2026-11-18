# Dock layout persistence — feasibility report

Research question: can kbox serialize its dock state — which panels are open, dock positions and sizes, the active tab — and restore it on the next launch?

**Verdict: yes, entirely from kbox.** The gpui-kit fork already ships a complete persistence API (`DockArea::dump`/`load`, a serde schema, and a panel registry), and its dock example demonstrates the full save/restore cycle. This branch contains a working prototype built on that API with zero changes to the submodule. `docs/kbox-research.md` §11.1 anticipated exactly this: "GPUI Kit's dock supports it, so it can be turned on without redesigning anything."

## The kit API used

Everything is reachable through `gpui_kit::component::dock` (no direct `gpui-base` dependency):

| API | Purpose |
|---|---|
| `DockArea::dump(&self, cx) -> DockAreaState` | Captures the whole layout: tree shape, split sizes, dock size/open state, active tab index. Splitter sizes are resolved to concrete pixels first. |
| `DockArea::load(state, window, cx)` | Rebuilds the layout from a state, constructing every panel through the registry. Always returns `Ok(())` — the real failure surface is file read + serde parse, which is kbox's code. |
| `DockAreaState` / `DockState` / `PanelState` / `PanelInfo` | The on-disk schema, all `Serialize + Deserialize`. Container names (`"StackPanel"`, `"TabPanel"`) and serde tags are pinned by kit tests — the schema is a frozen contract. `DockAreaState::version` gates compatibility. |
| `register_panel(cx, name, builder)` | Maps a persisted panel name back to a builder. On load, an unregistered name becomes a placeholder that carries the original state forward, so a round trip never erases unknown panels. |

Panels are identified across restarts **by `panel_name`, not by entity id** — `PanelId` wraps a per-run `EntityId`. The default `Panel::dump` persists the name only, which is sufficient for kbox's three panels (none has per-panel state worth saving yet).

## Wiring design

Startup order is unchanged: `kbox_ui::init` (now also registers the panels) → `AppState::init` → `open_window` → `Workspace::new`.

- **File location** — `kbox-core::paths::layout_file_path()`: the `KBOX_LAYOUT_FILE` env var if set, else `<kbox_data_dir>/layout.json` (i.e. `~/.cache/kbox/layout.json`). Same pattern as `KBOX_DAEMON_LOG`. The override doubles as the test-isolation knob.
- **Panel registration** — `layout::register_panels` registers `"SourceEditor"`, `"LogPanel"`, `"OutputsPanel"` with builders that go through the same `build_*` helpers the default layout uses, so both paths construct identically. `"FileView"` has its own builder: it re-reads the persisted path's file from disk and registers the tab with `OpenDocumentsModel`, so a relaunch restores open file tabs instead of placeholder panels. The builders need the `AppState` global; that ordering (`AppState::init` before any window) is already guaranteed in `kbox-desktop/src/ui.rs`.
- **Source recovery** — the one gap the kit leaves: a restored layout's panels are built by the registry inside `load`, not by `Workspace`, and there is no public name→panel lookup. The `SourceEditor` builder stashes the live entity in a `BuiltPanels` global; `Workspace::restore_layout` takes it after `load` (the compile button needs the real entity).
- **Restore with fallback** — `Workspace::new` calls `restore_layout`; `None` (missing file, unparsable JSON, version mismatch, no source panel) falls back to `default_layout`, which is the previous hardcoded construction extracted verbatim — and which writes the file immediately, so an absent or corrupt file never survives a launch.
- **Version gate** — the dock is constructed with `Some(LAYOUT_VERSION)` (= 1); `dump` writes it into the file, and a mismatched version silently falls back to the default layout. The kit example prompts the user instead; a "reset layout?" prompt or command is deferred UX.
- **Saving** — once, at quit: `cx.on_app_quit` dumps and writes synchronously. This deliberately deviates from the kit example, which spawns the write in the background — GPUI awaits only the future returned by the quit handler (within its 200 ms shutdown budget), so a fire-and-forget spawn can be cut off. A few-KB JSON write fits the budget with room to spare. There is no `LayoutChanged` listener on purpose: mid-session edits live only in memory, so a crash loses that session's layout changes. If that ever matters, the kit's `DockEvent::LayoutChanged` plus a debounced write is the upgrade path.

## What is persisted — and what is not

Persisted: the whole tree shape (splits, proportions, tab groups), dock sizes and open/collapsed state, the active tab per group, the zoomed panel if any — and which file each open file tab shows, via a `Panel::dump` payload carrying the path.

Not persisted: panel *content*. SOURCE resets to the template, the log rebuilds empty, OUTPUTS rebuilds from the model, and a restored file tab re-reads its file from disk. The extension point is `Panel::dump` → per-panel JSON payload (`PanelInfo::Panel`), read back by the builder through `PanelBuildContext`.

## Risks / open questions

- **Version migration**: a mismatched version discards the file and writes the default over it. Old files are thrown away, not migrated — acceptable while the schema is young; the `version` field is the hook for real migrations later.
- **Panel renames**: a renamed panel loads as a placeholder (it stays in the file, invisible), so any `panel_name` change must bump `LAYOUT_VERSION`.
- **File tabs restore from disk, not memory**: the persisted payload is the path; contents are re-read at restore, and a file that no longer exists restores as a tab with a "cannot read" message (same as a first open). Restored tabs are tracked in `OpenDocumentsModel`, so re-opening the file focuses the tab rather than duplicating it.
- **Known edge**: a hand-edited file that parses but has no SOURCE panel falls back to the default layout, layered over whatever the file already loaded into the docks — non-closable panels could appear twice. Only reachable by editing the file by hand.
- **Reset UX**: there is no reset command or UI yet; deleting `~/.cache/kbox/layout.json` (or pointing `KBOX_LAYOUT_FILE` elsewhere) resets to defaults.
- **Per-snippet layouts** (`docs/kbox-research.md` §11.1's end state): would change the file naming/scope only; the versioned schema and per-panel payloads accommodate it without redesign.

## How to verify

```
cargo test -p kbox-core -p kbox-ui
cargo run -p kbox-desktop
```

1. Launch → move/resize docks → quit (⌘Q) → relaunch → layout restored; `~/.cache/kbox/layout.json` exists.
2. Corrupt the file → relaunch → default layout, file repaired.
3. `KBOX_LAYOUT_FILE=/tmp/x.json cargo run -p kbox-desktop` → fully isolated run.

## Files changed

| File | Change |
|---|---|
| `kbox-core/src/env.rs` | `KBOX_LAYOUT_FILE` constant |
| `kbox-core/src/paths.rs` | `layout_file_path()` |
| `kbox-ui/src/layout.rs` | New: version, panel registration, `read_layout`/`write_layout`, `BuiltPanels` |
| `kbox-ui/src/file_view.rs` | `BasePanel::dump` override: a file tab persists its path |
| `kbox-ui/src/model/document.rs` | `OpenDocumentsModel::track` — restored tabs join the open-file map |
| `kbox-ui/src/lib.rs` | `mod layout;` + `register_panels` in `init` |
| `kbox-ui/src/workspace.rs` | Restore-with-fallback, quit-time save, tests |
