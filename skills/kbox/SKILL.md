---
name: kbox
description: Compile and run Kotlin snippets with any Kotlin 2.x compiler, or one built from a local Kotlin checkout, for JVM, JS and Wasm. Use to reproduce a Kotlin compiler bug, check what a snippet prints or which errors it gives, compare compiler versions, try compiler flags, inspect generated JavaScript, Wasm, klibs or bytecode, or test a change to the Kotlin compiler.
license: MIT
compatibility: Needs the kbox MCP server (the kbox-mcp command) and Java 21. Node.js is needed to run JS and Wasm programs. references/setup.md covers installing all three.
---

# kbox

kbox compiles and runs Kotlin snippets through four MCP tools. No project or build file is needed.

| Tool | Use it to |
|---|---|
| `run` | Compile a snippet and run its `main()` |
| `compile` | Compile only: diagnostics and generated files |
| `list_compilers` | See installed compilers, their targets and the default one |
| `list_compiler_args` | Search the flags a compiler accepts |

Your agent may show the tools with a prefix, such as `mcp__kbox__run`. If they are missing, follow [references/setup.md](references/setup.md) to install kbox and register its MCP server.

## Safety

`run` executes the snippet on the user's machine without a sandbox. Read code you did not write before running it.

## Choose the target

| `target` | Minimum Kotlin |
|---|---|
| `jvm` | 2.0.0 |
| `js` | 2.0.0 |
| `wasm-js` | 2.4.0 |
| `wasm-wasi` | 2.4.20 |

Use `jvm` when the target doesn't matter.

## Choose the compiler

Every call is independent: pass `compiler` each time.

- A release: `"2.2.0"`.
- A local Kotlin checkout: its absolute path, such as `"/home/me/kotlin"`. It needs a built `dist/`: run `./gradlew dist` in the checkout first, and again after each compiler change. The next call uses the new build.
- Omitted: the default from `list_compilers`.

### When a release is not installed

The result has `status: "compiler_not_installed"`, and nothing was downloaded.

1. Ask the user whether to download it. Give the version and the size from `release.download_bytes`. Skip the question if the user already said that installing compilers is fine.
2. Repeat the call with `install_missing: true`.
3. While the result has `status: "installing"`, repeat the call.

If the user says no, offer an installed version from `list_compilers`.

## Write the snippet

A single file needs no directives:

```kotlin
fun main() {
    println("Hello")
}
```

`// FILE:` splits the code into files. `// MODULE:` splits it into modules, with dependencies in parentheses. With modules, the one holding `fun main()` must be called `main`:

```kotlin
// MODULE: library
// FILE: Greeting.kt
fun greeting() = "Hello"

// MODULE: main(library)
// FILE: main.kt
fun main() {
    println(greeting())
}
```

This is the format of the Kotlin compiler's own test data. Other test directives have no effect: pass flags through `compiler_args`.

## Pass compiler flags

`compiler_args` maps a pipeline phase to its flags:

| Target | Phases |
|---|---|
| `jvm` | `jvm` |
| `js` | `klib`, `js` |
| `wasm-js` | `klib`, `wasm-js` |
| `wasm-wasi` | `klib`, `wasm-wasi` |

```json
{ "klib": ["-Xcontext-parameters"], "js": ["-Xir-minimized-member-names=false"] }
```

Language feature flags belong to the first phase. Find flags with `list_compiler_args` and a `query`.

## Read the result

- `status`: `success`, `compile_error`, `run_failed_to_start`, `compiler_not_installed` or `installing`.
- `diagnostics`: compiler messages. `line` counts from the start of `file`, not of the snippet.
- `artifacts`: generated files, relative to `output_dir`. Read them to see the generated code.
- `compiler_stdout_file`: what the compiler itself printed, including debug output you added to a local build.
- `program` (`run` only): `stdout`, `stderr`, `exit_code` and `timed_out`. `status: "success"` only means that the program started, so check `exit_code` too.

A program is stopped after 30 seconds. Raise `timeout_secs` for longer ones, and pass input through `stdin`.

An `exception` diagnostic is a crash inside the compiler, not a mistake in the snippet.

## Compare compilers

Call `run` or `compile` once per compiler with the same `code`, `target` and `compiler_args`, then compare diagnostics and output. To find when a behaviour changed, get the versions from `list_compilers` with `include_remote: true` and halve the range each time. That can download several compilers, so ask the user once for the whole search.
