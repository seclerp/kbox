# kbox (kbox)

A local Kotlin/JS compiler lab: a Rust TUI/CLI (`kbox`) that talks to a small JVM worker daemon.
The design lives in `docs/kbox-research.md` (Markdown version of `docs/kbox-research.html`).

## Repository layout

This `.junie/` folder is shared. `kbox-app/.junie` and `kbox-daemon/.junie` are symlinks to it.
The Junie project root can be the **repo root**, **`kbox-app/`** or **`kbox-daemon/`**, depending on where
Junie or the IDE was opened. Check which one you're in before using relative paths.

| Path | What | IDE |
|---|---|---|
| `kbox-app/` | Rust app, binary `kbox` (Cargo) | RustRover |
| `kbox-daemon/` | Kotlin/JVM worker daemon (Gradle, JDK 21) | IntelliJ IDEA |
| `docs/` | Shared design docs | — |

From a subproject root, the other side is at `../kbox-app`, `../kbox-daemon` or `../docs`. These paths are
not indexed there, so use the repo root for tasks that touch both sides (e.g. the worker protocol).

## Rust app (`kbox-app/`)

The repo root has a virtual Cargo workspace (`Cargo.toml`, members: `kbox-app`). `target/` and `Cargo.lock`
live at the repo root, not in `kbox-app/`.

Run these from `kbox-app/` (or from the repo root with `-p kbox`, e.g. `cargo test -p kbox`):
- Build: `cargo build`
- Test: `cargo test`
- Lint/format: `cargo clippy --all-targets` and `cargo fmt`

## Kotlin daemon (`kbox-daemon/`)

The repo root `settings.gradle.kts` includes it as a composite build (`includeBuild("kbox-daemon")`) for IDE
import only. There is no Gradle wrapper at the root, so run these from `kbox-daemon/`:
- Build: `./gradlew build`
- Test: `./gradlew test`
- Run: `./gradlew run`

Package root: `dev.kbox.daemon`. Tests use `kotlin("test")` on JUnit Platform.

## Rules for both

- Keep changes scoped to one subproject unless the task is explicitly cross-cutting.
- If you change the CLI↔daemon protocol, update both sides and `docs/` together.
