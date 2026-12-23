# Contributing to kbox

Thanks for helping improve kbox! For bugs, questions, or feature ideas, [open an issue](https://github.com/seclerp/kbox/issues). Pull requests are welcome; please keep them focused and include the checks you ran.

## Get the source

Clone the repository with its `gpui-kit` submodule:

```sh
git clone --recurse-submodules https://github.com/seclerp/kbox.git
cd kbox
```

## Dependencies

`kbox` consists of 2 main parts: `kbox-desktop` app written in Rust & GPUI, and `kbox-session-runner`, a tool to execute the Kotlin compiler from the `.jar` files, written in Kotlin.

To properly build & run kbox you need to configure Rust and JVM dev environments.

## Rust

Install Rust via [rustup](https://rustup.rs/) or in any other preferrable way.

## JVM

JVM 21 or above is required. [OpenJDK](https://openjdk.org/install/) or any other vendor download and install link can be used.

Make sure JVM is in your PATH after installation.

## NodeJS

Node.js is needed only to run compiled JavaScript.

## GPUI dependencies (only for Linux)

On Linux, GPUI also requires system development libraries; see the [CI workflow](.github/workflows/ci.yml) for the packages used there.

## Where to start

| Path | Area |
|---|---|
| `kbox-desktop/` | Application entry point and `kbox` binary |
| `kbox-ui/` | Desktop workbench |
| `kbox-mcp/`, `skills/kbox/` | MCP server for AI agents and its skill |
| `kbox-program-runner/` | Runs compiled programs |
| `kbox-core/`, `kbox-compilers/` | Shared types and compiler management |
| `kbox-session-runner-client/` | Rust client and compiler-runner protocol |
| `kbox-session-runner/` | Kotlin/JVM compiler runner |
| `third_party/gpui-kit/` | Vendored UI toolkit fork (submodule) |

## Build and checks

From the repository root, format and validate the Rust workspace:

```sh
cargo build
cargo fmt
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

If you change the Kotlin session runner, also run this from `kbox-session-runner/`:

```sh
./gradlew check installDist
```

`kbox-session-runner-client/src/wire.rs` owns the protocol contract; regenerate the Kotlin `Protocol.kt` after changing it. The pinned `typeshare` command is documented in [`.ai/AGENTS.md`](.ai/AGENTS.md).

If you change `third_party/gpui-kit`, commit that change inside the submodule first, then update the submodule pointer in kbox.
