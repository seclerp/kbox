# kbox — Agent Instructions

kbox is a Kotlin/JS compiler playground: a Rust gpui TUI/CLI (`kbox`) talking to a Kotlin/JVM
compiler runner: one short-lived process per Run, JSON lines over stdio. `kbox-mcp` offers the same
to AI agents over MCP, without a window.

## Layout

The repo root can be opened in RustRover (Cargo workspace) or IntelliJ IDEA (composite Gradle);
`kbox-session-runner/` also opens standalone in IntelliJ IDEA. Check where you are before using relative
paths — the opened project root may be the repo root or `kbox-session-runner/`.

| Path | What | Side |
|---|---|---|
| `kbox-core/` | Compiler model, shared domain types | Rust |
| `kbox-ui/` | gpui workbench UI | Rust |
| `kbox-desktop/` | `kbox` binary, CLI entry | Rust |
| `kbox-mcp/` | `kbox-mcp` binary: headless MCP server for AI agents, no GPUI | Rust |
| `kbox-program-runner/` | Runs compiled programs with Node.js or Java | Rust |
| `kbox-session-runner-client/` | Compiler runner client and wire contract owner (`wire.rs`), compiler-jar flag reader | Rust |
| `kbox-session-runner/` | Kotlin/JVM compiler runner (Gradle, JDK 21, `dev.kbox.session.runner`) | Kotlin |
| `third_party/gpui-kit` | Vendored fork of gpui-kit (git submodule, `kbox` branch) | vendored |
| `skills/kbox/` | Agent skill for `kbox-mcp`, in the generic Agent Skills format | — |
| `docs/` | Design docs | — |
| `website/` | Site for kbox.seclerp.me: plain HTML, CSS and JS, no build step | — |

`target/` and `Cargo.lock` live at the repo root (virtual workspace, edition 2024).
There is no Gradle wrapper at the root — run Gradle from `kbox-session-runner/`.

## Commands

Rust — from the repo root:

```
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt
```

Never `cargo fmt --all` (or `-p` targeting it) — it formats the vendored `third_party` submodule;
the workspace `exclude` does not protect fmt. CI runs plain `cargo fmt -- --check`.

Kotlin session runner — from `kbox-session-runner/`:

```
./gradlew check installDist
```

App icons — from the repo root (`icons/build-icons.sh` regenerates `icons/app/`; needs
`rsvg-convert` via `brew install librsvg`):

```
./icons/build-icons.sh
```

Real-compiler e2e tests are skipped unless `KOTLINC_SOURCES` points at a Kotlin checkout with a
built `dist/`. They need the installed session runner (and `node`/`java` for the run tests):

```
(cd kbox-session-runner && ./gradlew installDist)
KOTLINC_SOURCES=/path/to/kotlin cargo test --workspace
```

Fresh git worktrees: run `git submodule update --init` before building. A worktree without its own
runner build can set `KBOX_SESSION_RUNNER_BIN` to another checkout's
`kbox-session-runner/build/install/kbox-session-runner/bin/kbox-session-runner`.

## Enforced workflow rules

These are hard requirements, not suggestions. CI enforces all of them — don't push red.

- **Never write any code until explicitly asked to.**
- **Never merge `main` into a branch.** To take in upstream changes (resolve conflicts, sync with
  `main`), **always rebase** the branch onto `main` and force-push. History stays linear: no merge
  commits, ever.
- Touched Rust code → **always** run `cargo fmt` from the root before finishing, and keep clippy
  warning-free (`-D warnings`).
- Touched dependencies (`Cargo.toml`, `Cargo.lock`) → **always** run `cargo audit` first
  (install once: `cargo install cargo-audit`). CI doesn't audit: `audit.yml` does, daily, and
  opens an auto-merging PR that updates only the vulnerable crates.
- Touched `kbox-session-runner-client/src/wire.rs` → regenerate `Protocol.kt` with the pinned typeshare
  command and commit both. A new method also needs its `RunnerMethod` impl, a `RunnerHandler`
  method and golden samples (`kbox-session-runner/src/test/resources/protocol/`).

  ```
  cargo install typeshare-cli --version 1.13.4 --locked   # once
  typeshare kbox-session-runner-client/src --lang=kotlin --java-package=dev.kbox.session.runner --output-file=kbox-session-runner/src/main/kotlin/Protocol.kt
  ```
- Before finishing: `cargo test --workspace`, plus `./gradlew check` from `kbox-session-runner/` if the
  session runner changed.

## Commit guidelines

One-line Conventional Commits, matching the existing history (no trailers):

```
type(scope): Summary
```

- Types in use: `feat`, `fix`, `build`, `deps`, `docs`, `misc`, `refactor`, `style`, `test`.
- Scope = target crate or area: `ui`, `core`, `desktop`, `session-runner-client`, `session-runner`, `ci`,
  `readme`… omit for repo-wide changes.
- Capitalized imperative subject, no trailing period. A body only when unavoidable.
- Issues: a commit that closes an issue keeps the ID out of the subject and gets the one-line body
  `Fixes #ID`. A commit that only references an issue ends its subject with `(#ID)`.
- **Never add trailers** (no `Co-Authored-By` or similar).
- gpui-kit changes: commit and push *inside the submodule* (branch `kbox`) first, then a separate
  pointer-bump commit here. Never remove `exclude = ["third_party"]` from the root `Cargo.toml`.

## Changelog guidelines

Don't record every change: only important user-facing ones. The exception is a feature or bug with
a public issue ticket — record those even when minor. Refactors and other internal changes get no
entry.

`CHANGELOG.md` entries go under `## [Unreleased]`, in the section matching the change (`### Added`,
`### Changed`, `### Fixed`…); release rules live in `docs/releasing.md`. One bullet per change, in a
format close to the commit one (`[]` parts are optional):

```
- subsystem: Short description [(#ID [by @author])]
```

- `subsystem` = the subsystem of the commit, PR or issue (`docs`, `build`, `compile`…). Omit the kind
  (`fix`, `feat`…) — the changelog section already says it.
- Capitalized description, no trailing period.
- `#ID` = the issue (or PR, if one exists) related to the change. Mention it whenever there is one.
- `by @author` only when the change is by someone other than the repo author (`seclerp`); it always
  comes with the ID: `(#ID by @author)`.

```
- ui: Grow the compiler args editors with their content (#51)
- build: Sign the macOS release archive (#60 by @contributor)
```

## Pull request guidelines

- Title format matches commit guidelines: `type(scope): Summary`.
- Keep descriptions small, focused, and clear to understand.
- Standard structure:
  - `### Summary` — concise bullet points outlining what changed.
  - `### Benefits & Motivation` — brief explanation of intent and rationale when helpful.
  - `### Verification` — explicit list of checks and tests executed (e.g. `cargo fmt -- --check`, `cargo clippy`, `cargo test`, `cargo audit`, `./gradlew check`).

## Code rules

- **Never write any code until explicitly asked to.**
- **All Rust code you write must follow [rust-guidelines.md](rust-guidelines.md)** (Pragmatic Rust
  Guidelines). Read the relevant sections before writing non-trivial Rust. If your change must
  violate one, fix the code — or state the exception explicitly and why it's deliberate.
- Keep changes scoped to one side unless the task is explicitly cross-cutting.
- Don't hand-edit generated code: `kbox-session-runner/src/main/kotlin/Protocol.kt` (generated by
  typeshare from `wire.rs`).
- **UI work follows `docs/kbox-visual-style.md`.** Read it before changing how the app looks, and
  update it in the same change when you change the look on purpose.
- **New UI elements get their own view method or function** — don't inline element construction in
  the parent's render chain. One method per element (`fn my_popup(&mut self, cx) -> impl IntoElement`),
  kept simple; extract a shared styling helper when several elements repeat it (see `toolbar_button`
  in `kbox-ui/src/workspace.rs`).
- Test gotchas: `#[test]` is shadowed by the `gpui_kit` glob import — alias it on import;
  cross-entity `Context::subscribe` never delivers in tests.
- Start child processes with `kbox_core::process::command` (hides the console window on Windows)
  and find Java with `kbox_core::process::java_path`. Never copy `CREATE_NO_WINDOW` or a Java
  lookup elsewhere.

## Compile and run design

- One branch per side: `kbox_core::compile` is the only place that picks a target's compile steps,
  `kbox_program_runner::run` the only place that picks how output runs. Don't add target `match`es
  elsewhere.
- `kbox-mcp` never depends on `kbox-ui` or `gpui-kit`; CI checks it. Code both front ends need goes
  into a UI-agnostic crate.
- `kbox-mcp` writes only MCP messages to stdout. Its calls are stateless: they read the desktop app's
  saved selection for defaults and never write it.
- Changed a tool, a parameter or a result field of `kbox-mcp`? Update `skills/kbox/` in the same change.
- Compilation returns typed outputs only (`KlibOutput`, `JsOutput`, `JvmOutput` in a
  `CompilationResult`) and never knows how they run. The run side resolves what running needs,
  e.g. the JVM stdlib.
- A step that exits 0 but leaves its declared output missing is a compile error. The run side never
  re-checks artifacts.
- Each target file (`js.rs`, `wasm.rs`, `jvm.rs`) owns its steps and output types. Share only
  target-agnostic steps (`parse_program`, `save_program`, `compile_modules`). Some JS/Wasm
  duplication is fine: it lets the targets diverge.
- No shared structs or traits across flows that differ (klibs vs jars). Prefer plain functions
  over config structs and traits.

## How this file is wired

`.ai/AGENTS.md` is the only real file; edit it here, nowhere else. Adapters are symlinks:

| Symlink | Read by |
|---|---|
| `AGENTS.md` | Codex and AGENTS.md-standard tools |
| `CLAUDE.md` | Claude Code |
| `.junie/AGENTS.md` | Junie (repo-root project) |
| `kbox-session-runner/AGENTS.md` | tools opened with `kbox-session-runner/` as project root |
| `kbox-session-runner/.junie` → `../.junie` | Junie (session-runner standalone project) |

On Windows, enable Developer Mode (or `git config core.symlinks true`) before cloning so the
links are checked out as links.
