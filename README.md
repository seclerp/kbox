<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="icons/kbox-wordmark-dark.svg">
    <img src="icons/kbox-wordmark.svg" width="288" alt="kbox">
  </picture>
</p>

<p align="center"><code>kbox</code> is a desktop workbench for Kotlin compiler development.</p>
<p align="center">
  <a href="https://github.com/seclerp/kbox/actions/workflows/ci.yml"><img src="https://github.com/seclerp/kbox/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
</p>

<p align="center"><img src="img/showcase.png" width="1100" alt="The kbox workbench with Kotlin source, compiler options, generated JavaScript, and program output"></p>

## Features

- Compile and run Kotlin snippets for the JVM, JS, and Wasm (JS and WASI) targets.
- Multi-file, multi-module snippets with `// FILE:` and `// MODULE:` from the Kotlin compiler test format.
- Pick a released Kotlin compiler or a [local build](#environment).
- Set compiler arguments per pipeline stage, with flag suggestions from the selected compiler.
- Read diagnostics and browse everything the compiler wrote: sources, jars, klibs, JavaScript, Wasm.
- Let AI agents do the same without a window, over [MCP](#use-with-ai-agents).

## Installation

kbox needs Java 21. Node.js is optional and only needed to run programs compiled for the JS and Wasm targets.

### macOS

```
brew install seclerp/tap/kbox
```

Install Java 21 with `brew install openjdk@21` if you don't have it.

To update to the latest release:

```
brew update
brew upgrade seclerp/tap/kbox
```

### Windows

> [!WARNING]
> The winget package may still be waiting for moderation. If `winget` can't find it, download `kbox.exe` from [GitHub Releases](https://github.com/seclerp/kbox/releases) instead.

```
winget install seclerp.kbox
```

Open a new terminal after the install so `kbox` is on your `PATH`.

To update to the latest release:

```
winget upgrade seclerp.kbox
```

### Linux

kbox isn't packaged for Linux yet: download a pre-built archive from [GitHub Releases](https://github.com/seclerp/kbox/releases) and run `./kbox`. The same releases ship `kbox.app` for macOS (not notarized — right-click → **Open** on the first launch) and `kbox.exe` for Windows.

## Usage

```
kbox
```

To use a compiler built from your Kotlin checkout (`./gradlew dist`), start kbox with `--kotlinc-sources /path/to/kotlin`.

### Writing snippets

One buffer holds the whole program. A single file needs no directives:

```kotlin
fun main() {
    println("Hello")
}
```

`// FILE:` splits the buffer into files of one module; files in a module see each other:

```kotlin
// FILE: Greeting.kt
fun greeting() = "Hello"

// FILE: main.kt
fun main() {
    println(greeting())
}
```

`// MODULE:` puts files into separate modules. `app(library)` means `app` depends on `library`:

```kotlin
// MODULE: library
// FILE: Greeting.kt
fun greeting() = "Hello"

// MODULE: app(library)
// FILE: main.kt
fun main() {
    println(greeting())
}
```

### Compiling and running

Select a target and a compiler in the toolbar, then:

- **Compile** builds the snippet.
- **Compile and Run** builds it and runs it; the Run panel shows stdout, stderr, and the exit status.
- The **Settings gear** edits compiler arguments, one editor per pipeline stage of the selected target.

### Output

The **Outputs** panel shows what the compiler wrote: the snippet's `sources/` and the artifacts under `build/` — a `<module>.jar` per module for the JVM target, `<module>.klib` and the generated entry file for the others. The **Log** panel lists diagnostics and the output directory path. ⌘-click (Ctrl-click on Windows and Linux) a diagnostic's `file:line:column` to jump to that place in the snippet. The **Source** editor underlines the same places; hover one to read its message. Editing the snippet clears them until the next compile.

## Use with AI agents

kbox installs a second command, `kbox-mcp`: an [MCP](https://modelcontextprotocol.io) server that compiles and runs Kotlin without opening a window. The [kbox skill](skills/kbox/SKILL.md) teaches agents to use it.

1. Add the skill. This works for Claude Code, Codex, Junie, OpenCode, Pi and other agents that support [Agent Skills](https://agentskills.io):

   ```
   npx skills add seclerp/kbox
   ```

   Without `npx`, copy `skills/kbox` to `~/.claude/skills/` for Claude Code, or to `~/.agents/skills/` for the others.

2. Register the server:

   | Agent | How |
   |---|---|
   | Claude Code | `claude mcp add --scope user kbox -- kbox-mcp` |
   | Codex | `codex mcp add kbox -- kbox-mcp` |
   | OpenCode | `opencode mcp add kbox -- kbox-mcp` |
   | Pi | `pi mcp add kbox -- kbox-mcp` |
   | Junie | add `{ "mcpServers": { "kbox": { "command": "kbox-mcp" } } }` to `~/.junie/mcp/mcp.json` |

3. Restart the agent and ask, for example: *"Run this snippet with Kotlin 2.4.21 and 2.5.0 and compare the output."*

Agents can use released compilers or the path of a Kotlin checkout with a built `dist/`. When a release isn't installed, the agent asks you before downloading it; tell it up front if you don't mind. kbox never downloads a compiler unless the agent says you agreed.

## Limitations

Each target needs a recent-enough compiler release:

| Target | Minimum Kotlin version |
|---|---|
| JVM | 2.0.0 |
| JS | 2.0.0 |
| Wasm (JS) | 2.4.0 |
| Wasm (WASI) | 2.4.20 |

The Kotlin standard library is always included; there is currently no way to opt out.

> [!WARNING]
> kbox has no security layer or sandboxing, so you're responsible for reviewing code snippets before compiling and running them. This includes snippets that an AI agent runs through `kbox-mcp`.

## Environment

- `KOTLINC_SOURCES`: path to a Kotlin checkout with a built compiler distribution in `dist/`; kbox adds it to the version selector. The `--kotlinc-sources` flag overrides it.
- `KBOX_COMPILERS_DIR`: directory for downloaded compiler releases. Defaults to kbox's user data directory.
- `KBOX_JAVA`: Java executable that runs compiled JVM programs. Defaults to the Java that runs the compiler: `$JAVA_HOME/bin/java`, else `java` on `PATH`.
- `KBOX_NODE`: Node.js executable that runs compiled JS and Wasm programs. Defaults to `node` on `PATH`.
- `KBOX_SESSION_RUNNER_BIN`: path to a custom compiler runner executable. `KBOX_SESSION_RUNNER_PATH` is an alias.
- `KBOX_LOG` and `KBOX_SESSION_RUNNER_LOG`: move the log files elsewhere.
- `RUST_LOG`: kbox's own verbosity, `info` by default.

## Logs

kbox writes two log files to its user data directory (`~/.cache/kbox`, or `%USERPROFILE%\.cache\kbox` on Windows): `kbox.log` for kbox and `kbox-mcp`, and `session-runner.log` for the compiler runner process.

When reporting a bug, attach both, and add the kbox version (`kbox --version`), what you did and what happened, and — for a compile or run failure — the snippet and the compiler version.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for build instructions, development checks, and the repository layout. Report bugs or request features through [GitHub Issues](https://github.com/seclerp/kbox/issues).

## License

kbox is licensed under the [MIT License](LICENSE).
