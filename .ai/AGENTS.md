# kbox — Agent Instructions

kbox is a Kotlin/JS compiler playground: a Rust gpui TUI/CLI (`kbox`) talking to a Kotlin/JVM
gRPC worker daemon. Design source of truth: `docs/kbox-research.md`.

## Layout

The repo root can be opened in RustRover (Cargo workspace) or IntelliJ IDEA (composite Gradle);
`kbox-daemon/` also opens standalone in IntelliJ IDEA. Check where you are before using relative
paths — the opened project root may be the repo root or `kbox-daemon/`.

| Path | What | Side |
|---|---|---|
| `kbox-core/` | Compiler model, shared domain types | Rust |
| `kbox-ui/` | gpui workbench UI | Rust |
| `kbox-desktop/` | `kbox` binary, CLI entry | Rust |
| `kbox-daemon-client/` | gRPC client, prost codegen via `build.rs` | Rust |
| `proto/` | `daemon.proto` — the CLI↔daemon contract | shared |
| `kbox-daemon/` | Kotlin/JVM worker daemon (Gradle, JDK 21, `dev.kbox.daemon`) | Kotlin |
| `third_party/gpui-kit` | Vendored fork of gpui-kit (git submodule, `kbox` branch) | vendored |
| `docs/` | Design docs | — |

`target/` and `Cargo.lock` live at the repo root (virtual workspace, edition 2024).
There is no Gradle wrapper at the root — run Gradle from `kbox-daemon/`.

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

Kotlin daemon — from `kbox-daemon/`:

```
./gradlew check installDist
```

## Enforced workflow rules

These are hard requirements, not suggestions. CI enforces all of them — don't push red.

- **Never write any code until explicitly asked to.**
- Touched Rust code → **always** run `cargo fmt` from the root before finishing, and keep clippy
  warning-free (`-D warnings`).
- Touched dependencies (`Cargo.toml`, `Cargo.lock`) → **always** run `cargo audit` first
  (install once: `cargo install cargo-audit`).
- Touched `proto/daemon.proto` → regenerate both sides (automatic: `build.rs` in
  `kbox-daemon-client`; Gradle protobuf plugin in the daemon), update both sides and `docs/`
  together.
- Before finishing: `cargo test --workspace`, plus `./gradlew check` from `kbox-daemon/` if the
  daemon changed.

## Commit guidelines

One-line Conventional Commits, matching the existing history (no bodies, no trailers):

```
type(scope): Summary
```

- Types in use: `feat`, `fix`, `build`, `deps`, `docs`, `misc`, `refactor`, `style`, `test`.
- Scope = target crate or area: `ui`, `core`, `desktop`, `daemon-client`, `daemon`, `ci`,
  `readme`… omit for repo-wide changes.
- Capitalized imperative subject, no trailing period. A body only when unavoidable.
- **Never add trailers** (no `Co-Authored-By` or similar).
- gpui-kit changes: commit and push *inside the submodule* (branch `kbox`) first, then a separate
  pointer-bump commit here. Never remove `exclude = ["third_party"]` from the root `Cargo.toml`.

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
- Don't hand-edit generated code (prost/gRPC stubs on both sides).
- **New UI elements get their own view method or function** — don't inline element construction in
  the parent's render chain. One method per element (`fn my_popup(&mut self, cx) -> impl IntoElement`),
  kept simple; extract a shared styling helper when several elements repeat it (see `toolbar_button`
  in `kbox-ui/src/workspace.rs`).
- Test gotchas: `#[test]` is shadowed by the `gpui_kit` glob import — alias it on import;
  cross-entity `Context::subscribe` never delivers in tests.

## How this file is wired

`.ai/AGENTS.md` is the only real file; edit it here, nowhere else. Adapters are symlinks:

| Symlink | Read by |
|---|---|
| `AGENTS.md` | Codex and AGENTS.md-standard tools |
| `CLAUDE.md` | Claude Code |
| `.junie/AGENTS.md` | Junie (repo-root project) |
| `kbox-daemon/AGENTS.md` | tools opened with `kbox-daemon/` as project root |
| `kbox-daemon/.junie` → `../.junie` | Junie (daemon standalone project) |

On Windows, enable Developer Mode (or `git config core.symlinks true`) before cloning so the
links are checked out as links.
