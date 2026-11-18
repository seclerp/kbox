# kbox: a local Kotlin/JS compiler lab

A desktop app (Rust, GPUI Kit) that compiles Kotlin snippets with *your locally built* Kotlin/JS compiler (or any released Kotlin 2.0+ compiler) and shows the result: JS, source maps, IR lowering dumps, DCE reports and program output.

> Status: research / design proposal · Based on the `kotlin-alpha` worktree.
>
> This is the Markdown version of [`kbox-research.html`](kbox-research.html). The HTML version contains interactive UI sketches (desktop-window mockups with clickable trees and tabs, diagrams, highlighted code). Where a sketch can't be expressed in Markdown, this document links to the corresponding place in the HTML file.

## Contents

1. [TL;DR](#1-tldr)
2. [Problem & goals](#2-problem--goals)
3. [Constraints](#3-constraints)
4. [What the compiler already gives us](#4-what-the-compiler-already-gives-us)
5. [Local builds: dist / install output as a requirement](#5-local-builds-dist--install-output-as-a-requirement)
6. [Compiler providers & supported versions](#6-compiler-providers--supported-versions)
7. [Compile pipeline](#7-compile-pipeline)
8. [Launching kbox & KOTLINC_ARGS](#8-launching-kbox--kotlinc_args)
9. [Raw compiler arguments](#9-raw-compiler-arguments)
10. [Snippet model & directives](#10-snippet-model--directives)
11. [UI sketches](#11-ui-sketches)
12. [Language intelligence](#12-language-intelligence)
13. [Headless mode for UI agents (future)](#13-headless-mode-for-ui-agents-future)
14. [Architecture](#14-architecture)
15. [Worker protocol](#15-worker-protocol)
16. [Tech stack](#16-tech-stack)
17. [Alternatives considered](#17-alternatives-considered)
18. [Prior art](#18-prior-art)
19. [Risks & mitigations](#19-risks--mitigations)
20. [Roadmap](#20-roadmap)
21. [Open questions](#21-open-questions)

---

## 1. TL;DR

**Verdict: feasible, and worth building.**

- **Portable and standalone: kbox only reads standard artifacts.** A locally built compiler is used through the output of the repo's own public tasks, `./gradlew dist` (`dist/kotlinc`) or `./gradlew install` (`~/.m2`). That output is a **requirement**. kbox never runs Gradle with custom scripts, never reads `build/` folders and never changes the Kotlin repo.
- **No hot reload.** The compiler changes only when you ask: <kbd>⌘</kbd><kbd>⇧</kbd><kbd>R</kbd> (`:refresh`) re-reads the distribution and restarts the worker daemon if the compiler changed. A cheap "outdated" hint tells you when that's worth doing.
- **Every feature you asked for already exists as a compiler flag**: per-module and ES2015 output, phase dumps, DCE reachability info and source maps. kbox is orchestration plus visualization, not a compiler fork.
- **The REPL becomes "snippet as a document".** Kotlin/JS compiles the whole program anyway, so kbox recompiles the whole snippet (with virtual `// FILE:` and `// MODULE:` sections) on save or after a debounce. Each compile **replaces** the previous output; there is no revision history. The compile options live in the snippet itself (`// KOTLINC_ARGS: -Xir-per-module -target es2015`), as real `kotlinc-js` arguments, not on the command line.
- **A desktop workbench is the UI**: a GPUI Kit app with three panels, real tabs, an outputs tree and kbox's own modeless code editor, because only kbox understands the multi-file snippet format. `kbox` has no subcommands; it just opens the window. `--headless` is reserved for a later headless server mode, so UI agents can drive the same workbench without a window. An LSP server for external editors may follow later.
- **Not only local builds.** A `CompilerProvider` abstraction also loads released (`:compiler 2.2.20`), dev (`dev:<ver>`) and installed (`path:<dir>`) compilers, which enables **comparison mode**: your branch vs a release, side by side.
- **Kotlin 2.0+ only** (K2 + IR-only JS backend). One pipeline model, one flag baseline, enforced by an explicit version check.
- **Rust is a good fit** for everything except the compiler call itself. That lives in a small JVM worker (about 150–250 lines) loaded per compiler classpath.

## 2. Problem & goals

When working on the Kotlin/JS backend, the shortest path to the question "what does the compiler do with *this* code?" today is usually one of these:

- write a box test, regenerate the tests and run them through Gradle, which is slow and ceremonial for a throwaway question;
- build `dist` and call `kotlinc-js` by hand, which means remembering two long command lines (klib, then link), running Node yourself and digging through dump directories;
- use play.kotlinlang.org, which can't use your local compiler and shows no IR or DCE.

| Goal | Description |
|---|---|
| 🎯 **Instant feedback** | Type a snippet and see the JS, the output and diagnostics within about 1 second, using *your branch's* compiler. |
| 🔬 **Inspection** | Browse emitted modules, source maps, the IR before and after any lowering, and DCE reachability, including diffs between phases and between compilers. |
| 🤖 **Agent-friendly (later)** | A future `kbox --headless` server exposes the workbench's state and actions to UI agents, so coding agents can check JS backend behaviour without writing tests (§13). |

### Primary use cases

| # | Use case | How kbox answers it |
|---|---|---|
| U1 | "What does KJS emit for lambdas in per-module ES6?" | `// KOTLINC_ARGS: -Xir-per-module -target es2015` above `fun main() { val l = {}; l() }`, open `js / main / main.mjs` in OUTPUTS (§11.2). |
| U2 | "What did lowering X do to my code?" | `// KOTLINC_ARGS: -Xphases-to-dump-after=ALL`, open `ir / main.kt` in OUTPUTS: pick a phase and view the before/after diff (§11.5). |
| U3 | "Why was this declaration kept or removed by DCE?" | `// KOTLINC_ARGS: -Xir-dce-print-reachability-info`, open `dce` in OUTPUTS: reachability tree and `:dce why <decl>`. |
| U4 | "Reproduce a bug with two modules without a box test." | `// MODULE: lib` / `// MODULE: main(lib)` directives in one snippet. |
| U5 | "Did my compiler change alter the output?" | `:compare dist:../kotlin-master` in the `⌘P` palette: the same snippet compiled by two worktrees' `dist` outputs, side by side (§11.7). |
| U6 | Agent verifies a fix. | Later: an agent connects to `kbox --headless`, opens the snippet, compiles it and reads `js` and `dce` by their OUTPUTS addresses (§13). |
| U7 | "Was this already like that in the release?" | `:compare 2.2.20`: the same snippet compiled by both compilers, with JS / IR / DCE diffs (§6, §11.7). |

## 3. Constraints

| Constraint | Consequence for the design |
|---|---|
| Name: **kbox** (WIP) | Binary `kbox`, config `~/.config/kbox`, cache `~/.cache/kbox`. |
| **Don't touch the Kotlin monorepo; be portable and standalone** | No Gradle init scripts, no custom tasks, no reading of `build/` or `out/` folders. kbox only reads **standard artifacts**: a kotlinc distribution directory or Maven artifacts. |
| **Local compiler = `dist` or `install` output** | To use your branch, run `./gradlew dist` (or `install`) yourself. kbox treats the result exactly like a release. |
| No hot reload of the compiler | Manual refresh (<kbd>⌘</kbd><kbd>⇧</kbd><kbd>R</kbd>, `:refresh`) restarts the worker daemon only if the compiler changed. |
| Avoid box-test ceremony, but mimic test directives over time | A small directive parser inside kbox, compatible with a useful subset of box-test syntax, plus an export to a real box test. |
| Rust as the implementation language (to practise it) | Rust owns the desktop app, sessions, orchestration and visualization. The JVM worker is kept minimal. |
| Editing previously written code must be natural | The unit of state is a whole document, not an append-only list of cells. |
| Multi-file snippets must have correct completion | Built-in editor in the desktop app plus a virtual-file mapping layer; later, possibly an LSP server. |
| Compiler flags change between versions | Real compiler args in `// KOTLINC_ARGS:`, passed as is; phases and `-X` flags discovered at runtime. |
| Released compilers must work too, not only local builds | Pluggable compiler providers (local / release / dev / path) behind one interface; the worker doesn't care where the JARs come from. |
| **Kotlin 2.0+ only** (new IR backend) | No legacy JS backend, no K1 branches; versions below 2.0 are refused unless forced (`:compiler! <spec>`). |

## 4. What the compiler already gives us

I checked these in `kotlin-alpha`. They're all plain CLI arguments of `K2JSCompiler`, so the tool doesn't need internal APIs to *compile* (it does for completion, see §12).

| Capability | Compiler arguments | kbox feature |
|---|---|---|
| Produce a klib from sources | `-Xir-produce-klib-dir` / `-Xir-produce-klib-file` | Step 1 of every compile |
| Link a klib to JS | `-Xir-produce-js`, `-Xinclude=<klib>`, `-libraries`, `-ir-output-dir` | Step 2 of every compile |
| Output granularity | `-Xir-per-module`, `-Xir-per-file` | JS grouped per module / per file in OUTPUTS |
| Target / module kind | `-target es2015`, `-module-kind`, finer `-Xes-*` switches | Shown in the JS viewer (`.mjs` vs `.js`) |
| Source maps | `-source-map`, `-source-map-embed-sources`, `-source-map-prefix`, … | Always on; map viewer, caret linking, `⌥⌘J` to the right output file |
| Phase list | `-Xlist-phases` | Phase picker, completion |
| IR dumps | `-Xphases-to-dump-before/after`, `-Xphases-to-dump`, `-Xdump-directory`, `-Xverbose-phases` | `ir / <file>` in OUTPUTS (kbox adds `-Xdump-directory`) |
| IR validation | `-Xphases-to-validate-before/after` | Validation errors in `problems` |
| DCE | `-Xir-dce`, `-Xir-dce-print-reachability-info`, `-Xir-dce-runtime-diagnostic` | `dce` in OUTPUTS |
| Performance | `-Xdump-perf` | Timings in the Run button's tooltip |

> ⚠️ **Version churn.** Exact names and availability vary by compiler version. Treat this table as a starting point; kbox should discover phases and `-X` flags at runtime and pass every argument through unchanged (§9). All of these exist across the supported 2.0+ range, but their exact spelling and output formats are not a stable contract.

## 5. Local builds: dist / install output as a requirement

kbox is **portable and standalone**. It never builds the compiler, never injects Gradle scripts and never looks inside the Gradle build (`build/`, IntelliJ `out/`, task names, module paths). It reads only **standard, documented artifacts**, in exactly two formats:

| Format | Contents | Produced by |
|---|---|---|
| 📦 **Distribution directory** | `lib/*.jar` + `lib/kotlin-stdlib-js.klib` + `build.txt` | `./gradlew dist` in `dist/kotlinc/`. Release ZIPs and SDKMAN / Homebrew installs have the same layout. |
| 🗂 **Maven artifacts** | `kotlin-compiler-embeddable` + `kotlin-stdlib-js` at a version, resolved from POMs | `./gradlew install` into `~/.m2`. Dev builds come from the Kotlin dev repository in the same format. |

> **Requirement.** To use a locally built compiler, run `./gradlew dist` (or `./gradlew install`) in your worktree first. Both are the repo's own public tasks from its `ReadMe.md`. kbox then treats your branch exactly like a release: a "local compiler" is not a special case, just another distribution or Maven version.

### How it fits together

```
You (./gradlew dist | install)
  → Resolve (DistReader / MavenReader)
  → Snapshot (~/.cache/kbox/compilers/<hash>/)
  → Worker daemon (URLClassLoader over snapshot jars)
  → Refresh (⌘⇧R when you rebuild)
```

### What I checked in `kotlin-alpha`

- `dist/kotlinc/lib/` already contains `kotlin-compiler.jar` and `kotlin-stdlib-js.klib`, the same layout as the release ZIP.
- `dist/kotlinc/build.txt` holds the version, so the 2.0+ gate (§6) works the same as for releases.
- `~/.m2/repository/org/jetbrains/kotlin/kotlin-compiler-embeddable/2.5.255-SNAPSHOT` exists from an earlier `install`.

### Specifying a local compiler

| Compiler spec (`:compiler`, `// KBOX_COMPILER:`) | What kbox reads | Typical use |
|---|---|---|
| `dist:~/Work/kotlin/kotlin-alpha` (or `local` inside a checkout) | `<repo>/dist/kotlinc/lib/*.jar`, `kotlin-stdlib-js.klib`, `build.txt` | Daily work on your branch |
| `path:<dir>/dist/kotlinc` | Any distribution directory | A copied or archived dist, SDKMAN, Homebrew |
| `m2:2.5.255-SNAPSHOT` | POMs and JARs in `~/.m2` | If you prefer `install` over `dist` |

Internally there are only **two resolvers**: a distribution-directory reader and a Maven reader. Release ZIPs are distribution directories after unzipping, and `~/.m2` is just another Maven repository.

- **Auto-detection:** if the snippet (or the directory kbox was started in) is inside a Kotlin checkout that has `dist/kotlinc`, `local` means `dist:<root>`. This only looks for an existing directory; nothing is generated.
- **No output yet:** kbox doesn't build anything. It fails with a clear message instead (example below).

### Snapshot before loading

`./gradlew dist` rewrites the JARs in place. If the daemon had them open, it could crash in the middle of a compile. So kbox copies (or hard-links, where possible) `lib/` into `~/.cache/kbox/compilers/local-<hash>/` and loads the worker from there. The hash is computed from JAR sizes, mtimes and the `build.txt` content. Every snapshot then behaves like an immutable release, and old snapshots are removed by `:compilers gc`.

### Manual refresh instead of hot reload

Nothing watches the compiler. It changes only when you ask, with <kbd>⌘</kbd><kbd>⇧</kbd><kbd>R</kbd> (**Compiler → Refresh**) in the app or `:refresh` in the `⌘P` palette (later also as a headless-server action, §13):

1. **Re-resolve** the spec: read `lib/*.jar` and `build.txt` (or the POM and JAR mtimes for `m2:`) again and compute the fingerprint.
2. **Unchanged:** the status line shows `compiler up to date (2.5.255-SNAPSHOT)` and the snippet is recompiled. The worker stays warm.
3. **Changed:** take a new snapshot, stop the old daemon, start a new one from the snapshot and recompile the snippet: `compiler reloaded: 2.5.255-SNAPSHOT (build 14:02) · recompiled`.
4. **Releases** never change, so refresh only recompiles.

| Detail | Behaviour |
|---|---|
| "Outdated" hint, no watcher | On each recompile kbox compares the `dist` fingerprint with the running snapshot (a `stat` of about 100 files). If they differ: `● compiler outdated · Refresh ⌘⇧R`. kbox tells you; you decide. |
| Refresh during a compile | The job is cancelled and reported as "aborted (compiler refresh)", the daemon restarts, and the snippet is compiled again on the new one. |
| Force restart | `:refresh!` (or <kbd>⌥</kbd><kbd>⌘</kbd><kbd>⇧</kbd><kbd>R</kbd>) restarts the daemon even when nothing changed, for example after an out-of-memory error or a stuck compile. |
| Comparison mode | `:refresh` refreshes every compiler in the comparison; `:refresh local` refreshes only that one. |
| Headless (future) | A `kbox --headless` server keeps its workers warm like the window does; agents call the same refresh action to pick up a new `dist` (§13). |
| Optional `:build` | A convenience that runs the plain public `./gradlew dist` as a background task (its log opens in a viewer tab) and refreshes when it finishes. It's only a shortcut for the command you'd type anyway; no custom scripts. |

**No dist yet** (shown in `problems` and the status line when a snippet in `~/Work/kotlin/kotlin-swc-box-tests` is opened):

```
✖ no local compiler found for this checkout.
  looked for: ./dist/kotlinc/lib/kotlin-compiler.jar
  kbox uses standard build outputs only. Run one of:
    ./gradlew dist      # then: :compiler local
    ./gradlew install   # then: :compiler m2:<version>
  or use a release:  :compiler 2.2.20
```

**After `./gradlew dist` in another pane:**

```
✔ compiled  410 ms  out: hi
● compiler outdated (dist/kotlinc changed 14:02) · :refresh
kbox> :refresh
snapshot  local-5c1e…  (118 jars, hard-linked)
daemon    stopped pid 41210 · started pid 41377
compiler reloaded: 2.5.255-SNAPSHOT (build 14:02)
✔ compiled  1.9 s (cold)  out: hi
```

*Paths, PIDs, counts and timings are illustrative. Colored versions: [HTML, §5](kbox-research.html#refresh).*

### The cost, honestly

- `dist` is incremental: after the first run it recompiles only the modules you changed, then **repacks `kotlin-compiler.jar`**. That repack is the price of staying standalone. It's worth timing in the spike.
- If it's too slow, `install` is the next option. It's still a standard task, and kbox still only reads `~/.m2`.
- Under no circumstances does kbox reach into `build/` directories or IntelliJ `out/` folders; that would bring back the repo coupling.

Released, dev and installed compilers use the same two readers. See §6.

## 6. Compiler providers & supported versions

The worker loads the compiler reflectively in its own `URLClassLoader`, so it doesn't care where the JARs come from. Every provider is just a way to obtain **(classpath, stdlib klib, version)** from a standard artifact, and all of them are built on the same two readers (distribution directory, Maven). The rest of kbox (worker, two-step pipeline, Node, the app, JSON) is the same for all of them.

| Provider | Spec | Compiler classpath | Stdlib klib | Staleness |
|---|---|---|---|---|
| **dist** (= `local` inside a checkout) | `local`, `dist:~/Work/kotlin/kotlin-swc-box-tests` | `<repo>/dist/kotlinc/lib/*.jar`, produced by `./gradlew dist` (§5) | `dist/kotlinc/lib/kotlin-stdlib-js.klib` | Fingerprint; "outdated" hint; snapshot + manual refresh |
| **m2** | `m2:2.5.255-SNAPSHOT` | `kotlin-compiler-embeddable` + transitive deps from `~/.m2`, produced by `./gradlew install` | `kotlin-stdlib-js` klib from `~/.m2` | POM / JAR mtimes; manual refresh |
| **release** | `2.2.20` or `release:2.2.20` | GitHub Releases `kotlin-compiler-<ver>.zip` → `kotlinc/lib/*.jar` (alternative: `kotlin-compiler-embeddable` + transitive deps from Maven Central) | From the same ZIP (`kotlinc/lib/kotlin-stdlib-js.klib`) or `org.jetbrains.kotlin:kotlin-stdlib-js:<ver>` | None: releases are immutable |
| **dev** | `dev:2.3.0-dev-1234` | Same Maven artifacts from the Kotlin dev / bootstrap repository (no ZIP, so POM resolution is needed) | `kotlin-stdlib-js` klib from the same repo | None |
| **path** | `path:/opt/homebrew/opt/kotlin/libexec` | Any distribution directory (`<dir>/lib/*.jar`), e.g. SDKMAN, Homebrew or a copied `dist/kotlinc` | `<dir>/lib/kotlin-stdlib-js.klib` | Fingerprint of `lib/`; manual refresh |

### The interface

```rust
// kbox-core/src/compiler/provider.rs  (sketch)
pub struct ResolvedCompiler {
    pub id: CompilerId,              // "dist:kotlin-alpha@5c1e…", "release:2.2.20", …
    pub version: KotlinVersion,      // parsed from build.txt / POM version
    pub classpath: Vec<PathBuf>,
    pub stdlib_klib: PathBuf,
    pub min_java: u32,               // picks JAVA_HOME for the worker
    pub fingerprint: Option<Fingerprint>, // sizes + mtimes + build.txt; None for immutable releases
}

pub trait CompilerProvider {
    fn resolve(&self, spec: &CompilerSpec) -> Result<ResolvedCompiler>;
    fn fetch(&self, spec: &CompilerSpec, progress: &dyn Progress) -> Result<()>; // download (release/dev) or snapshot (dist/m2/path)
}

// Only two readers exist underneath:
// DistReader  — lib/*.jar + lib/kotlin-stdlib-js.klib + build.txt  (dist, path, unzipped release)
// MavenReader — POM resolution in a Maven repo                     (m2 = ~/.m2, dev = Kotlin dev repo)
```

Workers are keyed by `CompilerId`, so `local` and `release:2.2.20` can be warm at the same time, which is exactly what comparison mode needs. A refreshed local build gets a new `CompilerId` (new snapshot hash), so the restart is explicit and clean.

### Downloading without Gradle

- **Release ZIP first.** One download contains the whole classpath and the stdlib klib, with no dependency resolution. Rust: `reqwest` + `zip` + `sha2` (verify against the published checksum).
- **Dev builds** aren't published as ZIPs, so they need Maven POM resolution. Short-term shortcut: shell out to `coursier fetch`; long-term: a minimal resolver in Rust (or let the worker resolve with Maven Resolver).
- **Cache layout**, shared by all sessions:

```
~/.cache/kbox/compilers/
├─ release-2.2.20/   kotlinc/lib/*.jar  kotlinc/lib/kotlin-stdlib-js.klib  kbox.json  phases.txt  xflags.txt
├─ release-2.1.21/   …
├─ dev-2.3.0-dev-1234/  jars/  stdlib-js.klib  kbox.json
├─ local-5c1e…/      lib/*.jar (hard-linked snapshot of dist/kotlinc)  kbox.json  phases.txt
└─ m2-2.5.255-SNAPSHOT-9a0b…/  jars/  stdlib-js.klib  kbox.json
```

### Supported versions: Kotlin 2.0+ only

kbox targets only **2.0 and newer**: the K2 frontend plus the IR-only Kotlin/JS backend. This is a deliberate simplification, not a limitation that matters for compiler work today.

| Area | If old versions were supported | With 2.0+ only |
|---|---|---|
| Backend | Legacy JS vs IR, `-Xir-only`, `-Xuse-ir` | IR backend only; the two-step pipeline (sources → klib → JS) is the only path |
| Frontend | K1 and K2, `-language-version 1.9` quirks | K2 by default; one diagnostics and IR dump format |
| Flags | Different names per era | You write the flags your version knows; kbox only keeps `outputs.toml` (which argument produces which output), with small per-version overrides |
| Phase names | Very different lists | Smaller changes; still read from `-Xlist-phases` |
| Stdlib | `.jar` with JS inside vs `.klib` | Always a `.klib` |
| Release ZIP | Varying layouts | Stable `kotlinc/lib/*.jar` layout |
| JDK | Wide range | One modern JDK (17 or 21) covers everything |

**What still varies inside 2.0+**: the linking entry point (the Build Tools API restricts `-Xir-produce-js` / `-Xinclude` in compile operations from 2.6.0), ES target switches (`-target es2015` vs the `-Xes-*` family), the IR dump and DCE report formats, and the standalone Analysis API. All of these are handled as data or behind one interface, chosen per `ResolvedCompiler.version`.

> **The cut-off is a checked rule.** Every provider reads the version from the artifact itself (`build.txt` in a distribution or ZIP, the POM version in Maven). Below 2.0 kbox refuses with `kbox supports Kotlin 2.0+ (IR backend only)`; `:compiler! <spec>` lets you try anyway, with no guarantees.

### UX

Compilers are chosen in the window: the compiler chip in the status line, **Compiler** in the menu bar, or the `⌘P` palette. A snippet can pin its own compiler with `// KBOX_COMPILER:` (§10).

```
:compiler local                           # = dist:<checkout>, default inside a checkout with dist/kotlinc
:compiler m2:2.5.255-SNAPSHOT             # output of ./gradlew install
:compiler 2.2.20                          # release, downloaded on first use
:compiler dev:2.3.0-dev-1234
:compiler path:~/kotlinc
:compare 2.2.20                           # comparison mode against another compiler (§11.7)
:compilers                                # list | fetch 2.2.20 | rm 2.1.0 | gc
```

- **Outside a worktree**, kbox defaults to the newest cached release (or fetches the latest one). Colleagues without the monorepo can use it too.
- **Comparison mode** runs the same `VirtualProject` through two workers and reuses the existing diff views for JS, IR (phase by phase) and DCE sets. A mockup is in §11.7.
- **Completion for release compilers** stays syntactic by default: the standalone Analysis API isn't a stable published artifact per release. Use the matching dev-repo artifacts where they exist.

The `:compilers` view (a viewer tab; also **Compiler → Manage Compilers…**):

```
ID                               VERSION              JAVA  SIZE    STATUS
dist:kotlin-alpha@5c1e           2.5.255-SNAPSHOT     17    310 MB  ● warm  outdated · :refresh
m2:2.5.255-SNAPSHOT@9a0b         2.5.255-SNAPSHOT     17    120 MB  cached
dist:kotlin-swc-box-tests        —                    —     —       no dist/kotlinc (run ./gradlew dist)
release:2.2.20                   2.2.20               11    92 MB   ● warm
release:2.1.21                   2.1.21               11    88 MB   cached
dev:2.3.0-dev-1234               2.3.0-dev-1234       11    95 MB   cached
```

```
kbox> :compiler 1.9.24
✖ kbox supports Kotlin 2.0+ (IR backend only); 1.9.24 is not supported. Use :compiler! 1.9.24 to try anyway.
```

*Versions, sizes and hashes are illustrative. Colored version: [HTML, §6](kbox-research.html#providers-cli).*

## 7. Compile pipeline

One compile goes through these stages:

```
snippet.kt (rope buffer)                                                  [Rust]
  → Directive parser → VirtualProject                                     [Rust]
  → Materialize sources/main.kt                                           [Rust]
  → Step 1 (KT_TO_JS_KLIB): sources/main.kt → build/klib                  [JVM worker]
  → Step 2 (KLIB_TO_JS): build/klib → build/js (+ IR dumps, DCE)         [JVM worker]
  → Node: run box() / main()                                              [Node.js]
  → Index artifacts: JS, maps, IR, DCE, stdout                            [Rust]
```

The pipeline writes `sources/main.kt` → `build/klib` → `build/js`. If Stage 1 (`KT_TO_JS_KLIB`) does not succeed (`exit_code != 0`), Stage 2 (`KLIB_TO_JS`) is skipped.

### Layout on disk

```
~/.cache/kbox/
├─ compilers/<compiler-id>/      # snapshots and downloads (§5, §6), phases.txt + xflags.txt per compiler
└─ sessions/<session-id>/
   ├─ snippet.kt                 # the document (or a symlink to the user's file)
   └─ out/                       # one folder per compiler; a compile replaces only its own folder
      ├─ dist-kotlin-alpha/      # 2.5.255-SNAPSHOT, the latest run with this compiler
      │  ├─ src/lib/a.kt  src/main/b.kt
      │  ├─ klib/lib/  klib/main/
      │  ├─ js/main.mjs  js/lib.mjs  js/kotlin-kotlin-stdlib.mjs  js/*.map
      │  ├─ ir/                  # -Xdump-directory
      │  ├─ dce.txt  stdout.txt  stderr.txt
      │  └─ result.json          # compiler id, args, diagnostics, timings, exit code
      └─ release-2.2.20/         # same layout; kept until you remove it
```

The OUTPUTS tree shows these folders as its top level (§11.2), so the outputs of every compiler you've used on the snippet stay one click away, without any revision history.

### Timing budget (estimates to validate in the MVP)

| Stage | Cold JVM per run | Warm worker |
|---|---|---|
| JVM start + class loading | 1–3 s | 0 |
| Step 1 (tiny snippet → klib) | 1–2 s (JIT cold) | 100–300 ms |
| Step 2 (link with stdlib, DCE) | 2–5 s | 300–1000 ms |
| Node run | 50–150 ms | 50–150 ms |

> **Conclusion:** the persistent worker isn't optional for the app's "live" feel. A cold JVM is acceptable only for the first MVP. The window (and later the `--headless` server) keeps the worker warm for its whole lifetime.

Further speedups once it works: cache the deserialized stdlib between link calls, if the internal API allows it (a stretch goal), or try incremental cache flags (`-Xcache-directory`) for the link step.

## 8. Launching kbox & KOTLINC_ARGS

There are no subcommands:

```
kbox                                         # open the workbench window
kbox --port PORT                             # same, with a fixed kbox-daemon port (also KBOX_DAEMON_PORT)
kbox --headless                              # reserved: headless server for UI agents (§13); not implemented yet
kbox --help | --version
```

Everything that used to be a command is an action in the window, in the menus and in the `⌘P` palette:

| Action | In the window |
|---|---|
| Refresh the compiler | <kbd>⌘</kbd><kbd>⇧</kbd><kbd>R</kbd>, `:refresh` (`:refresh!` forces a restart) |
| Pick a compiler | Compiler chip, `:compiler SPEC` (`local`, `dist:REPO`, `m2:VER`, `2.2.20`, `dev:VER`, `path:DIR`; §5, §6) |
| Compare two compilers | **Compare with…**, `:compare SPEC` (§11.7) |
| Manage downloaded compilers | **Compiler → Manage Compilers…**, `:compilers` |
| List lowering phases | Phase picker, `:phases` |
| Promote a snippet to a box test | **File → Export as Box Test…**, `:export-box` |
| Open a snippet file | **File → Open…**, drag and drop, `⌘P` |

**Compile options are not CLI arguments.** They live in the snippet as **real `kotlinc-js` arguments**, in `// KOTLINC_ARGS:` lines, so the document alone says how it is compiled: the app needs no flags toolbar, and a snippet behaves the same in the window, in a future headless session and when someone else opens it. There is no kbox option layer on top: what you'd type after `kotlinc-js` is what you write. Several lines are joined, so a long list can be split:

```
// KOTLINC_ARGS: -Xir-per-module -target es2015
// KOTLINC_ARGS: -Xphases-to-dump-after=ALL -Xir-dce-print-reachability-info
```

What isn't about the snippet (which compiler, comparison, refresh, offline mode) is workbench state, changed from the window or the palette. `:args` in the `⌘P` palette edits the `KOTLINC_ARGS` lines.

kbox reads the arguments only to know **which step** they belong to and **which output** they produce:

| Argument in `// KOTLINC_ARGS:` | Step | What kbox does |
|---|---|---|
| `-Xir-per-module` / `-Xir-per-file` | link | Groups `js` per module / per file |
| `-target es2015`, `-module-kind=…`, `-Xes-*` | link | Nothing special; the JS viewer shows the result |
| `-Xphases-to-dump-after=…`, `-Xphases-to-dump-before=…`, `-Xphases-to-dump=…` | link | Adds `-Xdump-directory=out/<compiler>/ir` and fills `ir` |
| `-Xir-dce-print-reachability-info` | link | Captures the report from stdout into `dce` |
| `-Xgenerate-dts` | link | Nests the `.d.ts` under its JS file |
| `-XXLanguage:+Feature` | both | Nothing special |
| Anything else | both | Passed as is; use `KOTLINC_KLIB_ARGS` / `KOTLINC_LINK_ARGS` to target one step (§9) |

That knowledge lives in `~/.config/kbox/outputs.toml`, so a renamed flag is a one-line fix, and it never rewrites what you wrote:

```toml
["-Xir-dce-print-reachability-info"]
step = "link"
output = "dce:stdout"                    # where the report comes from
["-Xphases-to-dump-after"]
step = "link"
adds = ["-Xdump-directory={out}/ir"]
output = "ir:dir"
```

## 9. Raw compiler arguments

Everything in `// KOTLINC_ARGS:` goes to the compiler unchanged. Based on `parseCommandLineArguments.kt` in `cli-base`:

| Compiler behaviour | Consequence |
|---|---|
| `--` is `FREE_ARGS_DELIMITER`: everything after it becomes a source file. | kbox never forwards a bare `--` from `KOTLINC_ARGS`. |
| Unknown `-X…` is added to `unknownExtraFlags`, which is only a **warning**. | kbox surfaces it prominently; with `strict = true` in `kbox.toml` it's an error. |
| A single-value argument passed twice keeps the last value and warns. | Your arguments are appended **after** the ones kbox generates, so you win. |
| Array arguments (for example `-Xphases-to-dump-after=A,B`) are **merged**. | `-Xphases-to-dump-after` in `KOTLINC_ARGS` *adds* to the phases from `// KBOX_DUMP:`; it doesn't replace them. |

```
// KOTLINC_ARGS: -Xir-per-module -Xfoo   # step from outputs.toml (§8), unknown ones to both steps
// KOTLINC_KLIB_ARGS: -Xfoo              # step 1 only
// KOTLINC_LINK_ARGS: -Xbar              # step 2 only
:args +-Xfoo  |  :args --link -Xbar  |  :args reset  |  :cmd   # edit these lines from the palette
```

Arguments kbox owns (`-ir-output-dir`, `-Xinclude`, `-libraries`, `-Xir-produce-*`, `-Xdump-directory`) can be overridden, but kbox warns that "artifacts view may break". `:cmd` and `result.json` always contain the exact final argument lists, so every run can be reproduced and pasted into a bug report.

## 10. Snippet model & directives

Instead of REPL cells, the state is **one document** that can contain several virtual files and modules. You can edit anything at any time, every compile is a whole-program compile (as Kotlin/JS needs anyway). Each compile **replaces** the previous output: kbox keeps only the latest run, with no history.

**Example snippet:**

```kotlin
// KOTLINC_ARGS: -Xir-per-module -target es2015
// LANGUAGE: +ContextParameters
// MODULE: lib
// FILE: lib.kt
package lib
inline fun twice(f: () -> Unit) { f(); f() }

// MODULE: main(lib)
// FILE: main.kt
import lib.twice
fun box(): String {
    var n = 0
    twice { n++ }
    return if (n == 2) "OK" else "fail: $n"
}
```

**Resulting VirtualProject:**

```
VirtualProject {
  args.klib = []  args.link = ["-Xir-per-module", "-target", "es2015"]
  language  = ["+ContextParameters"]
  modules = [
    lib  { deps: [],    files: [lib.kt  → lines 5..6]   }
    main { deps: [lib], files: [main.kt → lines 10..15] }
  ]
  entry = box()      // "OK" check
}
position map: (main.kt, 3, 5) ⇄ snippet line 12, col 5
```

### Supported directives (initial subset)

| Directive | Meaning | Origin |
|---|---|---|
| `// FILE: name.kt` | Starts a virtual file | box tests |
| `// MODULE: name(dep1, dep2)` | Starts a module; each module is a separate klib, linked in topological order | box tests |
| `// LANGUAGE: +F -G` | Language features | box tests |
| `// WITH_STDLIB`, `// ES_MODULES`, `// SPLIT_PER_MODULE`, `// TARGET_BACKEND: JS_IR` | Mapped to flags or ignored as needed | box tests |
| `// KOTLINC_ARGS:` / `// KOTLINC_KLIB_ARGS:` / `// KOTLINC_LINK_ARGS:` | Real `kotlinc-js` arguments, passed as is (§8, §9). Several lines are joined; the `KLIB` / `LINK` variants target one step | kbox |
| `// KBOX_DUMP: PhaseName` | Dump IR after this phase | kbox |
| `// KBOX_RUN: none\|main\|box` | Entry point | kbox |
| `// KBOX_COMPILER: 2.2.20` | Pin the snippet to a compiler (overridden by `:compiler`) | kbox |

Unknown box-test directives are kept and shown in grey with a hint ("ignored by kbox"), so pasting an existing test works without edits. **Export as Box Test…** (`:export-box`) strips the `KBOX_*` and `KOTLINC_*` directives and writes a test file in box-test format.

## 11. UI sketches

> 🖼 **The UI sketches are live HTML.** Open [`kbox-research.html`, §11](kbox-research.html#ui) to see them; in the main view (§11.2) the OUTPUTS tree and the viewer tabs can be clicked. This file has a plain-text layout, the descriptions and direct links for each sketch.
>
> The visual language is a **desktop app built with GPUI Kit**: a toolbar, three panels, real tabs, one status line, popovers, context menus and hover cards. It keeps the palette, the density and the **monospace font across the whole UI** (code, tree, tabs, toolbar, menus, popovers) of the first (terminal) sketches, and drops the terminal limits: there is no shortcut bar, no character-cell borders, and selection, wavy underlines and hit-testing are pixel-exact. Shortcuts are written in macOS notation; on Linux and Windows <kbd>⌘</kbd> is <kbd>Ctrl</kbd> and <kbd>⌥</kbd> is <kbd>Alt</kbd> (§11.11).

> **Why the UI is built around a tree.** One compile can produce a lot of output: a single JS file (whole program), one per module plus the stdlib (`-Xir-per-module`), or one per source file, hundreds of them for the stdlib alone (`-Xir-per-file`). Every JS file has a source map, and maybe a `.d.ts`. On top of that there are a klib per module, IR dumps per phase and per file, the DCE report, stdout / stderr, diagnostics and the exact command lines. A fixed set of tabs can't hold this. kbox therefore shows the output of the last compile the way an IDE shows a project: a **tree to browse** and a **viewer to read**, next to the source.

> **Design rule: low cognitive load.** Every element on screen has to help answer "what did the compiler do with this code?" *right now*. Anything else is shown on hover, on demand, or only when something is wrong. In practice: show only what you'd open, one status line instead of four bars, one popup for everything, one highlight colour, no focus changes or dimming you didn't ask for, and the expert views only where you ask for them.

### 11.1 The workbench: outputs · source · viewer

👉 **Sketch (numbered wireframe):** [kbox-research.html#ui-workbench](kbox-research.html#ui-workbench)

kbox has **one window** per snippet. The source you write is in the middle. On the left is the tree of what the compiler produced from it, and on the right are the outputs you opened from that tree, as tabs. Like an IDE: browse on the left, edit in the centre, read on the right. Explorers and comparisons are not separate screens. They are a maximized viewer tab.

#### The default experience

This is everything you see and do in the first five minutes.

```
┌───────────────────────────────────────────────────────────────────────────────────────────────────────────┐
│ lambda.kt   [dist:kotlin-alpha 2.5.255-SNAPSHOT ▾]                                             [▶ Run ⌘S] │
├─ OUTPUTS ─────────── ⋯ ┬─ [◆ SOURCE · lambda.kt ●] ─────────────────────────┬─ [main.mjs] [stdout]   ⌖ ───┤
│ ▾ js                   │  1 // KOTLINC_ARGS: -Xir-per-module -target es2015 │  5 function main$lambda() { │
│     main.mjs           │  2 // KOTLINC_ARGS: -Xphases-to-dump-after=ALL …   │  6   println(greet('kbox'));│
│     lib.mjs            │  3 // MODULE: lib                                  │  7   return Unit_instance;  │
│ ▾ ir                   │  4 // FILE: lib.kt                                 │  8 }                        │
│     main.kt            │  5 package lib                                     │  9 function main() {        │
│     lib.kt             │  6 inline fun twice(f: () -> Unit) { f(); f() }    │ 10   var l = main$lambda;   │
│   dce                  │  7 fun greet(name: String) = "hi"                  │ 11   l();                   │
│   run                  │  8                                                 │ 12   l();                   │
│   problems          ▲1 │  9 // MODULE: main(lib)                            │ 13 }                        │
│                        │ 10 // FILE: main.kt                                │                             │
│                        │ 11 import lib.*                                    │                             │
│                        │ 12 fun main() {                          → hi      │                             │
│                        │ 13     val l = { println(greet("kbox")) } ▲ inline │                             │
│                        │ 14     twice(l)          ← caret                   │                             │
│ ▸ Other versions       │ 15 }                                               │                             │
├────────────────────────┴────────────────────────────────────────────────────┴─────────────────────────────┤
│ ✔ 594 ms · ▲1                                                                              main.kt:4:5  ⚙ │
└───────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

Lines 1–4, 9 and 10 (the directives) are drawn dim; the two `l()` calls in the viewer are highlighted because the caret is on `twice(l)`. `●` after the SOURCE tab title means *unsaved changes*; when the snippet is saved, there is nothing there.

| Region | What it does |
|---|---|
| **Toolbar** | The snippet name, the **compiler** chip (a dropdown to switch provider or version, §6) and the **Run** button (<kbd>⌘</kbd><kbd>S</kbd> saves, compiles and runs; its tooltip shows the last timings per step). There is no flags chip: the compiler arguments are the snippet's `// KOTLINC_ARGS:` lines (§8), with completion (§11.9). While compiling, a **thin progress line** runs under the toolbar; nothing else on screen changes. |
| **OUTPUTS** | Only the outputs you'd open: **`js` for your own modules, `run`, `problems`**, plus `ir` and `dce` when the arguments ask for them. Rows have no size or count columns (hover shows them). The only badges are the ones that ask for action: errors and warnings on `problems` (`▲1`), and `run` turns red when the run fails. Source maps are not separate rows; they are a view of the JS tab. The `⋯` button in the header holds **Show all outputs** (libraries such as the stdlib, `klib`, `meta`, `.d.ts`) and the filter (<kbd>⌘</kbd><kbd>F</kbd>). Other compiler versions appear only after you've run them, collapsed into one `▸ Other versions` row (§11.1, power features). |
| **SOURCE** | kbox's own modeless editor over the one snippet document (§10), shown as a **fixed tab** (◆, no `×`, <kbd>⌘</kbd><kbd>W</kbd> does nothing). The tab title is followed by a round **`●` when there are unsaved changes, and by nothing otherwise**, as in any major editor. Directive lines (`// KOTLINC_ARGS`, `// MODULE`, `// FILE`) are dim, and get full colour under the caret or the pointer: they are settings, not code. The result of the run (`→ hi`) and the first diagnostic of a line are shown as a faint **inline hint** at the end of the line, so you often don't need to open `run` or `problems` at all. There are no per-file editor tabs, which keeps box-test copy/paste and `export-box` trivial. |
| **VIEWER tabs** | The opened outputs. A click in the tree opens it in a reused preview tab, a double click keeps the tab. The tab bar ends with one small toggle, **⌖ follows caret**: when on, the viewer highlights where the code under the caret ended up, in **one colour**, and only when the caret is on code that maps. Where the generated code came from is shown on hover (§11.12). There is no buffer line: the tab title and the tree already say which file it is. The viewer type depends on the output: code, IR browser, DCE browser, text. |
| **Status line** | The only bar at the bottom: `✔ 594 ms · ▲1` (result, total time, problem counts; a click on a count opens `problems`), the caret position as `main.kt:4:5`, and a **worker icon** `⚙`. The icon becomes text only when something is wrong (`worker cold · starting…`, `worker crashed · restart`). There is no shortcut bar: every action is in the menu bar and in the `⌘P` palette with `>`, and every button has a tooltip with its shortcut. |

The vertical lines between the panels are draggable splitters, `[…]` in the toolbar is a clickable chip, and `◆` marks the fixed SOURCE tab.

**Getting around:** <kbd>⌘</kbd><kbd>P</kbd> is the **one popup** for everything: plain text searches all outputs and source sections, `>` runs commands, `:` takes kbox commands (§11.4). <kbd>⌥</kbd><kbd>⌘</kbd><kbd>J</kbd> (or <kbd>⌥</kbd>-click) on a source position opens **the JS file that contains the generated code**, with the caret on it; in the viewer the same gesture jumps back. Tabs are bound to an artifact *path and kind*, so a recompile refreshes them in place; if the new compile no longer produces a file (for example after switching to `-Xir-per-file`), the tab says `not produced by the last compile` and offers the file that now holds the code under the caret.

#### How the window changes across a compile

Compile and run are **one action**, <kbd>⌘</kbd><kbd>S</kbd>, shown as the green **▶ Run** button. A `compile = "on-save" | "auto"` setting chooses between <kbd>⌘</kbd><kbd>S</kbd> only (the default, so the window doesn't change while you type) and <kbd>⌘</kbd><kbd>S</kbd> plus a 300 ms debounce. **Focus never moves on its own**: it stays where you are, usually SOURCE, and the tree and the status line show what changed.

| State | OUTPUTS | SOURCE | VIEWER | Status line |
|---|---|---|---|---|
| **Never compiled** | Empty | The template snippet (`fun main() { println("hi") }`) with the caret in it and one hint: `⌘S to run` | Empty | `○ not compiled` |
| **Compiling** | Unchanged | Still editable | Unchanged, not dimmed | A thin progress line under the toolbar; `compiling…` |
| **Success** | Refreshed in place | Inline hints: run result, warnings; gutter markers | Open tabs refreshed in place. The very first compile opens the main module's JS as a preview tab, without taking focus | `✔ 594 ms` |
| **Compile error** | Replaced: `problems` gets a red badge; outputs that weren't produced disappear | Wavy underlines, gutter `●`, the first error as an inline hint | Tabs say `not produced by the last compile`; nothing opens by itself | `✖ 2 errors` (click opens `problems`) |
| **Run failure / `box() != "OK"`** | `run` is red | The failing line is marked, with the exception as an inline hint (mapped through source maps) | Nothing opens by itself; `run/stderr` shows the stack trace mapped back to snippet lines (each frame is a link) | `✖ run failed · exit 1` |

#### Power features

None of these is visible until you ask for it.

- **Other compiler versions.** There is no revision history: a compile overwrites the previous run **of the same compiler**. Switching the compiler chip and pressing Run fills that compiler's folder; the others stay as they were. With one compiler, the tree has no version level at all. Once you've run more than one, the current compiler stays at the top level and the others are listed under `▸ Other versions` (`2.2.20`, `2.1.21`), so you can open `2.2.20 / js / main.mjs` next to the current `main.mjs`. Tabs from another version carry it in the title (`main.mjs · 2.2.20`). If a version folder was produced from an older text of the snippet, that is shown **only when you open something from it**, as a one-line banner in the tab (`from an older snippet text · Run with 2.2.20`). **Run with this compiler**, **Compare with…** and **Remove** are in the version's context menu.
- **Expert views.** The IR explorer (§11.5), the DCE explorer (§11.6) and compiler comparison (§11.7) have no buttons in the workbench. They open from the context menu of the matching output (*Open in IR explorer*, *Why is this kept?*, *Compare with…*) or from the palette.
- **Diffs: one action.** There are only two kinds of diff: the IR before and after a phase (§11.5) and two compiler versions (§11.7). Both are opened with the same **Compare with…** action, the same in the tree, the tab and the palette. Comparison mode (`--compare=local,2.2.20`, or `:compare 2.2.20`) compiles with both compilers on every run; the tree marks outputs that differ, and opening one shows the two versions side by side (unified when the viewer is narrow). <kbd>F7</kbd> / <kbd>⇧</kbd><kbd>F7</kbd> jump between changes; `:compare off` goes back to one compiler.
- **Source maps as data.** The JS tab has a *Map* view (also in the JS file's context menu): the mapping table, filtered to the caret.
- **Mine only.** In a JS tab, *Mine only* (<kbd>⌥</kbd><kbd>⌘</kbd><kbd>H</kbd>) folds every range that the source map attributes to libraries (§11.3).
- **Locate.** **Reveal in OUTPUTS** (<kbd>⌥</kbd><kbd>⌘</kbd><kbd>L</kbd>) in the tab's context menu selects the tab's artifact in the tree.

#### Small windows and layout

The first version has **three fixed panels plus maximize**. Panels are resized by dragging the splitters, <kbd>⌘</kbd><kbd>⇧</kbd><kbd>↩</kbd> maximizes the focused panel (or double-click a tab), and <kbd>⌘</kbd><kbd>0</kbd> collapses OUTPUTS. Below about 1 100 px of window width, OUTPUTS becomes a **slide-over** panel that closes again after you open something. The SOURCE tab can't be closed, so the snippet is always one click away.

*Later, when it's actually needed:* a rearrangeable dock (VIEWER below SOURCE, a second viewer group, the SOURCE tab moved into a viewer group) with the layout saved per snippet. GPUI Kit's dock supports it, so it can be turned on without redesigning anything.

| Sketch | What it shows in this layout |
|---|---|
| §11.2 Main view | The full workbench for a two-module snippet, per-module ES2015 (clickable in HTML) |
| §11.3 Outputs tree | The same snippet as whole program, per module and per file |
| §11.4 The `⌘P` palette | The one popup over the workbench, searching 300+ per-file outputs |
| §11.5 IR explorer | An IR tab, maximized, diff vs the phase before |
| §11.6 DCE explorer | The DCE tab, maximized |
| §11.7 Comparison | A JS tab, maximized: the same output from two compilers, side by side |
| §11.8, §11.9 Completion | Popovers over SOURCE |
| §11.10 Headless | The same engine without a window |
| §11.11–§11.13 | Keys and the palette; mouse, hover and context menus (sketch); visual style in GPUI Kit |

### 11.2 Main view: a two-module snippet, per-module ES2015 (use cases U1, U4)

👉 **Sketch (clickable):** [kbox-research.html#ui-main](kbox-research.html#ui-main)

- **OUTPUTS:** the default view: `js` with `main.mjs` and `lib.mjs` (the user modules), `ir` with `main.kt` and `lib.kt`, `dce`, `run` and `problems ▲1`. There are no sizes or counts. The stdlib JS, the maps, `klib` and `meta` are behind **Show all outputs** in the `⋯` menu. `▸ Other versions` at the bottom holds the last runs with `2.2.20` and `2.1.21`.
- **SOURCE:** the fixed tab (◆, no `×`), saved, so nothing follows its title. The first two lines are `// KOTLINC_ARGS: -Xir-per-module -target es2015` and `// KOTLINC_ARGS: -Xphases-to-dump-after=ALL -Xir-dce-print-reachability-info`, then `// MODULE: lib` (`inline fun twice`, `fun greet`) and `// MODULE: main(lib)`, all directive lines dim. Inline hints show the run result (`→ hi`) and the warning. The caret is on `twice(l)` in `main.kt`.
- **VIEWER:** tabs `main.mjs` and `stdout`, plus the reused preview tab when you click something else in the tree, and the ⌖ *follows caret* toggle at the end of the tab bar. Clicking any tree item opens it.
- **Caret linking:** the two `l()` calls that `twice(l)` was inlined into are highlighted in `main.mjs`, in one colour. Where an inlined call came from (`lib.kt:2`) is shown when you hover it.
- **Status line:** `✔ 594 ms · ▲1`, `main.kt:4:5` and the worker icon. Nothing else.

JS, IR and DCE content in the sketch is illustrative.

### 11.3 The OUTPUTS tree: one snippet, three granularities

👉 **Sketch:** [kbox-research.html#ui-outputs](kbox-research.html#ui-outputs)

The tree is grouped by **kind, then module, then file**. It doesn't copy the folder layout on disk, because that layout differs between granularities and module kinds (`.mjs` vs `.js`, flat vs nested). The snippet from §11.2, compiled three ways, with **Show all outputs** on so the library files are visible:

```
whole program (default)       -Xir-per-module                  -Xir-per-file · filter: coll
▾ js                          ▾ js                             ▾ js
  ▾ main (+ lib, stdlib)        ▾ main                           ▾ main
      main.mjs                      main.mjs                         main.kt.mjs
▸ ir                            ▾ lib                            ▾ lib
▸ dce · run · problems              lib.mjs                          lib.kt.mjs
                                ▸ kotlin-kotlin-stdlib           ▾ kotlin-kotlin-stdlib
viewer: "mine only" (⌥⌘H)     ▸ ir                               ▾ kotlin/collections
folds code the source map     ▸ dce · run · problems                 ArrayList.mjs
attributes to libraries:                                               AbstractList.mjs
3 100 lines → 40                                                       … 39 more
                                                               ▸ ir · dce · run · problems
```

- **Whole program:** one big file. The viewer's **mine only** mode (<kbd>⌥</kbd><kbd>⌘</kbd><kbd>H</kbd>, in the tab's context menu) folds every range whose source map points outside the snippet, so 3 100 lines become the 40 that came from `lib.kt` and `main.kt`.
- **Per module:** one file per `// MODULE:` plus one per library. With **Show all outputs** off (the default), only `main` and `lib` are listed.
- **Per file:** hundreds of files. Library groups stay collapsed, <kbd>⌘</kbd><kbd>F</kbd> filters in place, <kbd>⌘</kbd><kbd>P</kbd> searches everything (§11.4), and <kbd>⌥</kbd><kbd>⌘</kbd><kbd>J</kbd> from SOURCE opens the right file directly.

File names and counts are illustrative. kbox reads the real names from the output directory and maps each file to a module through the source maps and the link arguments.

| Tree group | Contents | Shown | Produced when | Viewer |
|---|---|---|---|---|
| `Other versions / <version>` | The last run with another compiler (`out/<compiler>/`); the groups below | After you've run a second compiler | When you run with that compiler | Context menu: run with this compiler, compare with…, remove |
| `js / <module>` | Each JS file of a user module | Always | Always | Code viewer: JS highlighting, caret linking through the map, *mine only* folding, find |
| `js / <library>`, `.map`, `.d.ts` | Library JS (stdlib, dependencies); source maps; declarations | Show all outputs | Always (kbox passes `-source-map`). `.d.ts` with `-Xgenerate-dts` | Code viewer; a `.map` opens the JS tab's *Map* view: the mapping table, filtered to the caret |
| `ir / <file>` | IR dumps of one source file, per phase | When dumped | `-Xphases-to-dump-*`, `// KBOX_DUMP:` | IR browser: phase picker (phases that changed the file are marked there), "after" dump; maximized: phase list + before + after (§11.5) |
| `dce` | Reachability graph, kept / removed sets | When dumped | `-Xir-dce-print-reachability-info` | Reachability browser, `:dce why` (§11.6) |
| `klib / <module>` | Step 1 output per module | Show all outputs | Always | Manifest, dependencies, file list |
| `run` | `stdout`, `stderr`, exit code, `box()` result; red when the run fails | Always | Unless `// KBOX_RUN: none` | Text; stack traces mapped back to snippet lines |
| `problems` | Compiler diagnostics, unknown-argument warnings; the only count badge (`▲1`, `✖2`) | Always | Always | List; <kbd>Enter</kbd> jumps to the source |
| `meta` | `result.json`, the exact command lines (`:cmd`) | Show all outputs | Always | JSON / shell text, copyable for bug reports |

Rows carry no size or count; hovering a row shows them (`main.mjs · 1.3 KB · 40 lines`, `dce · kept 214 · removed 3 891`). The sort order is by name or by size (`:sort size`). Every row has a stable address that is shared by the tree, the `⌘P` palette, comparison mode and the future headless results (§11.10), for example `js:main/main.mjs`, `ir:main.kt@InlineFunctionsLowering`, `run:stdout`, with an optional version prefix for other folders (`2.2.20/js:main/main.mjs`).

### 11.4 The `⌘P` palette: one popup for outputs, sections and commands

👉 **Sketch:** [kbox-research.html#ui-open](kbox-research.html#ui-open)

```
› arrlist
▸ js   kotlin-kotlin-stdlib/kotlin/collections/ArrayList.mjs
  js   kotlin-kotlin-stdlib/kotlin/collections/AbstractMutableList.mjs
  dce  kotlin.collections.ArrayList.<init>
  ir   main.kt after ArrayListLowering…
  src  main.kt:2 · arrayListOf(1, 2)
↩ open · > commands · : kbox commands · Esc close
```

There is **one popup**, <kbd>⌘</kbd><kbd>P</kbd>, as in Zed and VS Code; the prefix picks what it searches:

| Typed | Searches |
|---|---|
| plain text | Every output of the current compiler (also those hidden by the default tree view), IR phases per file, DCE declarations, run output and the snippet's own `// FILE:` sections and lines |
| `>` | Commands: every menu action, with its shortcut |
| `:` | kbox commands (`:compare 2.2.20`, `:dce why …`, `:args`, `:cmd`, `:compiler`, `:refresh`), with history and completion |

Picking an entry opens it in the right viewer at the right place; a DCE entry, for example, opens the DCE browser on that declaration. Outputs of other compiler versions are included when the query starts with the version (`2.2.20 main.mjs`). Rows show no sizes or badges. Phase and file names are illustrative.

### 11.5 IR explorer: an IR tab, maximized (use case U2)

👉 **Sketch:** [kbox-research.html#ui-ir](kbox-research.html#ui-ir)

*Layout: the `ir / main.kt` tab from §11.2, maximized (<kbd>⌘</kbd><kbd>⇧</kbd><kbd>↩</kbd>, or **Open in IR explorer** in the item's context menu or the palette): the IR before and after the selected phase, as a diff. In the workbench the same tab shows only the phase picker and the "after" dump. IR dumps are per source file, so the file picker in the header switches to `lib.kt` without leaving the explorer.*

- Three panes: a **phase list** (from `-Xlist-phases`, filterable), the IR **before** the selected phase and the IR **after** it, as a diff (`+4 −5`).
- Phases that changed the IR of *your* files are marked with `●` (stdlib filtered out).
- Controls: `F7` / `⇧F7` next / previous changed phase, toggles for "only the file under the caret" and "Kotlin-like dump", a filter field (`⌘F`), and `⌘⇧↩` / `Esc` back to the workbench.

The killer feature: **"which phases touched my code, and how?"** kbox dumps the IR before and after each phase, filters the dump down to the user's files, hashes each phase's output and marks the phases where it changed. Phase names in the sketch are only examples.

### 11.6 DCE explorer: the DCE tab, maximized (use case U3)

👉 **Sketch:** [kbox-research.html#ui-dce](kbox-research.html#ui-dce)

*Layout: the `dce` tab from §11.2, maximized (or **Why is this kept?** in a context menu, or `:dce why` in the palette).*

- **Left:** a reachability tree with tabs `kept (214)` / `removed (3 891)`.
- **Right:** `:dce why kotlin.io.println(Any?)`, the shortest path from a root, plus what the declaration keeps alive:

```
kotlin.io.println(Any?) is reachable:
  main                       entry point (exported main)
   └─ main$lambda            FUNCTION_REFERENCE in main
       └─ println(Any?)      CALL in main$lambda

keeps alive:
● kotlin.io.BaseOutput  (+11 transitively)
size: main.mjs 1.2 KB · stdlib 88 KB
```

kbox parses the reachability report (printed on stdout) into a graph. "Why" is the shortest path from a root. "Keeps alive" lists what the declaration pulls in, so the cost of one call is visible. The report format isn't a stable API, so the parser is kept separate and tolerant.

### 11.7 Compiler comparison: local branch vs release (use case U7)

👉 **Sketch:** [kbox-research.html#ui-compare](kbox-research.html#ui-compare)

*Layout: comparison mode (**Compare with…** on an output or a version, or `:compare 2.2.20`), with the viewer maximized to side by side. It compares two version folders; the tree merges them and lists only what differs.*

`:compare 2.2.20` (or **Compare with… → 2.2.20**) on `lambda.kt` shows three panes:

- **OUTPUTS · local vs 2.2.20:** per output, whether the two compilers differ: `main/main.mjs Δ 6`, `lib/lib.mjs Δ 1`, `kotlin-kotlin-stdlib.mjs Δ 412`, maps, IR phases (`●` differs / `○` same), DCE kept counts (`214` vs `229`), `run = identical`, and flag problems.
- **`release:2.2.20 · js/main.mjs`** and **`dist:kotlin-alpha@5c1e · js/main.mjs`** side by side with removed/added lines highlighted.
- **Status line:** both results (`✔ local 594 ms · ✔ 2.2.20 611 ms`); argument differences (`-Xfoo unknown to 2.2.20 (ignored)`) go to `problems`.
- Controls: `F7` / `⇧F7` next / previous change, a **Swap sides** button, a click (or <kbd>↩</kbd>) opens a file's diff, `:compiler …` in the palette, `⌘⇧↩` / `Esc` back to the workbench.

Both compilers get the same snippet, `KOTLINC_ARGS` included; arguments unknown to one of them are reported per side in `problems`. "What did my branch change compared to the release?" becomes one command instead of a box test plus a manual diff. The content is illustrative.

### 11.8 Completion & diagnostics in a multi-module snippet

👉 **Sketch:** [kbox-research.html#ui-completion](kbox-research.html#ui-completion)

*Layout: SOURCE maximized, popover over the editor.*

- A snippet with `// MODULE: lib` and `// MODULE: main(lib)`. A completion popup after `Greeter("OK").gr` offers `greet()`, `equals`, `hashCode` and `name`, with types.
- Calling an `internal` function from `lib` in `main` gets a live error: `Cannot access 'fun secret(): Int': it is internal in module 'lib'`.

Completion and the "internal" error are correct only because kbox knows that `main` and `lib` are separate modules. An external editor that sees one plain `.kt` file can't know that. That's the main argument for the built-in editor.

### 11.9 Directive and flag completion (syntactic, available from day one)

👉 **Sketch:** [kbox-research.html#ui-directives](kbox-research.html#ui-directives)

Typing `// KOTLINC_ARGS: -Xir-per-module -Xphases-to-dump-after=Inl` opens a popup with matching phase names (from `-Xlist-phases`, cached per compiler snapshot).

The same completion engine covers directive names, the arguments in `KOTLINC_ARGS` (from the active compiler's `-X` help, so they always match its version), `LANGUAGE:` features and phase names. No LSP will ever offer these, and they cost almost nothing to build. The phase names in the sketch are placeholders.

### 11.10 Headless mode (future)

There is no sketch for it on purpose: `kbox --headless` (§13) has no UI of its own. It runs the same workbench without a window, and a UI agent sees exactly what the window would show. An illustrative result of a "compile" action, with outputs addressed like the OUTPUTS tree (§11.3):

```json
{
  "schema": 1,
  "status": "ok",
  "compiler": { "id": "dist:kotlin-alpha@5c1e", "version": "2.5.255-SNAPSHOT",
                "source": "~/Work/kotlin/kotlin-alpha/dist/kotlinc", "outdated": false },
  "compilerArgs": { "klib": ["…"], "link": ["…"] },
  "diagnostics": [],
  "run": { "exitCode": 0, "stdout": "" },
  "outputs": { "js:main/main.mjs": "…/out/dist-kotlin-alpha/js/main.mjs",
               "dce": "…/out/dist-kotlin-alpha/dce.txt" },
  "timingsMs": { "klib": 142, "link": 388, "run": 61 }
}
```

The keys use the same addresses as the OUTPUTS tree, so `js:main/main.mjs` or `ir:main.kt@Inline…` picks exactly what the tree shows, and the compiler arguments come from the snippet's `KOTLINC_ARGS` lines. The protocol and its schema are open (§21).

### 11.11 Keys, menus and the palette

The editor stays **modeless**: typing inserts text, and the usual desktop editing keys work (<kbd>⌘</kbd><kbd>Z</kbd>, <kbd>⌥</kbd>+arrows by word, <kbd>⇧</kbd>+arrows to select, <kbd>⌘</kbd><kbd>/</kbd> to comment). What replaces the terminal's nano bar is the normal desktop trio: a **menu bar** (kbox · File · Edit · View · Compile · Go · Window · Help), **tooltips** on every button, and the **`⌘P` palette**, where `>` lists every action with its shortcut and `:` takes kbox commands (§11.4).

Only the **core keys** are worth learning; everything else is in the menus and in the palette, which always show the current binding.

| Key (macOS) | Action |
|---|---|
| <kbd>⌘</kbd><kbd>S</kbd> | **Run**: save, compile and run (with `compile = "auto"`, also after a 300 ms debounce) |
| <kbd>⌘</kbd><kbd>P</kbd> | **Open**: outputs and source sections; `>` commands, `:` kbox commands |
| <kbd>⌥</kbd><kbd>⌘</kbd><kbd>J</kbd> or <kbd>⌥</kbd>-click | **Jump to JS** for the caret through the source maps; in the viewer, jump back to the source |
| <kbd>F8</kbd> / <kbd>⇧</kbd><kbd>F8</kbd> | **Next / previous problem** (in diffs, <kbd>F7</kbd> / <kbd>⇧</kbd><kbd>F7</kbd> move between changes) |
| <kbd>F6</kbd> | **Focus** the next panel: OUTPUTS → SOURCE → VIEWER |
| <kbd>⌘</kbd><kbd>⇧</kbd><kbd>↩</kbd> | **Maximize** the focused panel / restore (also: double-click a tab) |
| <kbd>⌘</kbd><kbd>W</kbd> | **Close** the viewer tab (does nothing on the fixed SOURCE tab) |
| <kbd>Esc</kbd> | Close a popover or the palette, restore a maximized panel, return focus to SOURCE |

In OUTPUTS and the tab bar, the arrows, <kbd>↩</kbd> and <kbd>⌃</kbd><kbd>Tab</kbd> behave as in any tree or tab bar. The rest of the default keymap (completion <kbd>⌃</kbd><kbd>Space</kbd>, section navigation <kbd>⌥</kbd><kbd>⌘</kbd><kbd>↑</kbd>/<kbd>↓</kbd>, *mine only* <kbd>⌥</kbd><kbd>⌘</kbd><kbd>H</kbd>, reveal in OUTPUTS <kbd>⌥</kbd><kbd>⌘</kbd><kbd>L</kbd>, refresh the compiler <kbd>⌘</kbd><kbd>⇧</kbd><kbd>R</kbd>, toggle OUTPUTS <kbd>⌘</kbd><kbd>0</kbd>, find <kbd>⌘</kbd><kbd>F</kbd>, help <kbd>F1</kbd>) is listed in Help and in the palette, not here.

- **Platforms:** on Linux and Windows <kbd>⌘</kbd> becomes <kbd>Ctrl</kbd> and <kbd>⌥</kbd> becomes <kbd>Alt</kbd>, and the menu bar lives in the window. GPUI resolves platform-specific bindings, so one keymap file serves all three.
- **Keymap:** `~/.config/kbox/keymap.toml`, with bindings scoped to contexts (`Editor`, `OutputsTree`, `Viewer`, `Palette`), the same model as GPUI's `key_context`. The palette and the menus always show the current binding.
- **Web build (later):** the browser keeps <kbd>⌘</kbd><kbd>W</kbd>, <kbd>⌘</kbd><kbd>T</kbd> and <kbd>⌘</kbd><kbd>N</kbd>, so the web keymap moves those actions to <kbd>⌥</kbd> variants, and the palette covers the rest.

> ✅ **What the GUI fixes.** Every key combination can be told apart (<kbd>Ctrl</kbd>+<kbd>I</kbd> vs <kbd>Tab</kbd>, <kbd>⌘</kbd><kbd>⇧</kbd><kbd>R</kbd> vs <kbd>⌘</kbd><kbd>R</kbd>), <kbd>⌥</kbd> is a normal modifier with no "Option as Meta" setting, and dead keys, IME composition and emoji input work through GPUI's input handler. The `M-` fallbacks and the kitty-protocol workaround are gone.

### 11.12 Mouse, hover and context menus

👉 **Sketch:** [kbox-research.html#ui-mouse](kbox-research.html#ui-mouse): a context menu on a tree item, a hover card on a warning, a tab being dragged to split the viewer, and the Run button's tooltip, all frozen mid-gesture in one window.

In a window, the mouse is a first-class input instead of an add-on. Panels own their hit-testing, so selection can't leak into the gutter or the next panel.

- **Selection:** kbox's editor element owns its hit-testing (shaped lines → text index), so a drag selects text in one panel only and auto-scrolls past the edge. Double-click selects a word, triple-click a line, <kbd>⌥</kbd>-drag a rectangle. The same element in read-only mode gives the viewers identical selection (copying a JS fragment or a piece of an IR dump is the main use).
- **Copy:** through the system clipboard (GPUI's `ClipboardItem`). The **logical** text is copied: no line numbers, no fold markers, and soft-wrapped lines are joined. No OSC 52, no `arboard`, no <kbd>Shift</kbd>+drag workaround.
- **Hover cards:** on a diagnostic (message, quick fixes, "Show in problems"), on a symbol in SOURCE (type from the Analysis API, "Jump to JS"), on a JS range in the viewer (its source-map origin, `main.kt:4:5 · inlined from lib.kt:2`), on a DCE entry (why it's kept), and on OUTPUTS rows (size, line count, kept/removed counts, which the tree doesn't print).
- **Context menus:** this is where the expert views live. Tree items (open, keep open, **Compare with…**, *Open in IR explorer* on `ir`, *Why is this kept?* on `dce`, *Map view* on JS, copy address or path, reveal in Finder), tabs (close others, keep open, *mine only*, reveal in OUTPUTS; the SOURCE tab has no close items), the editor (jump to generated JS, show the IR of this file, "why is this kept?", copy as box test).
- **Drag and drop:** splitters resize panels and viewer tabs reorder; dropping a `.kt` snippet or a box-test file on the window opens it. Dragging tabs into new groups comes with the rearrangeable dock (§11.1, later).
- **Wheel and trackpad:** smooth, pixel-precise scrolling of the panel under the pointer, horizontal scrolling for wide JS lines, synchronized scrolling in side-by-side diffs.

### 11.13 Visual style in GPUI Kit

The sketches are the target, not an approximation: every element they use maps onto a GPUI Kit component or a few lines of GPUI painting. No capability detection or ASCII fallback is needed. The full specification (tokens, typography, every component and its states) is in [`kbox-visual-style.md`](kbox-visual-style.md).

| Element in the sketches | GPUI Kit / GPUI building block |
|---|---|
| Dark palette (`--t-*` CSS variables) | One kbox theme file mapped onto GPUI Kit's theme colours; the same file drives the editor's syntax colours. A light theme is a second file. |
| Fonts | One monospace font everywhere, code and chrome alike: JetBrains Mono (embedded), with the font family and sizes (editor / UI) configurable. No proportional system UI font; this is the look of the sketches |
| Panels, splitters, slide-over OUTPUTS | GPUI Kit's resizable panels: three fixed panels plus maximize in v1, 1 px separators; GPUI Kit's dock (rearranging, saved layouts) turned on later |
| Tabs (flat, a 2 px accent underline on the active one, close on hover, a round `●` after the title when unsaved and nothing otherwise) | GPUI Kit's tab bar. The SOURCE tab is non-closable (◆, no ×); its `●` takes the place a close button would have. The ⌖ *follows caret* toggle sits at the end of the viewer tab bar |
| Toolbar: compiler chip, Run button | Buttons (ghost / primary), dropdown menu for the compiler |
| OUTPUTS tree | GPUI Kit's tree / virtual list (hundreds of rows), icons; no meta column, only problem badges and a red `run` |
| Code: highlighting, gutter, current line, selection | kbox's own editor element: tree-sitter spans → `TextRun`s on shaped lines, quads for selection and current line |
| Diagnostics, run result | Wavy underline in the severity colour (`UnderlineStyle` with `wavy`), gutter dot, a faint inline hint at the end of the line (also for `→ hi`), hover card |
| Directive lines, caret linking | Dim `TextRun`s for directives (full colour under the caret or pointer); one highlight colour for "where this went" |
| The `⌘P` palette, completion, hover cards, menus | GPUI Kit's popover, context menu and list components; anchored to the caret or the pointer; square corners, a 1 px border and a light shadow |
| Map / DCE tables | GPUI Kit's table (virtualized, resizable columns) |
| Status line, progress, worker state | One status line; a thin progress line under the toolbar while compiling; a worker icon that turns into text only when something is wrong; a progress bar for compiler downloads |
| Icons | GPUI Kit's built-in icon set (no Nerd Font) |

- **Theme as data:** themes are plain GPUI Kit theme files (Kit's JSON `ThemeSet` format), with the palette of the HTML mockups' `--t-*` variables (`kw`, `fn`, `str`, `dim`, `accent`, `sel`, `err`, …) written straight into Kit's keys. No kbox-specific theme format.
- **What goes away:** the `Capabilities` struct (truecolor, undercurl, Nerd Font, OSC 8), the `ascii` icon fallback and the box-drawing font pitfalls. Wide characters, ligatures and HiDPI are handled by the text system.
- **Caveat:** accessibility in GPUI is still limited (screen readers especially). This matters less for a personal compiler lab, but it's worth tracking upstream.

## 12. Language intelligence

Everything goes through one **virtual-file mapping layer** (a snippet offset ⇄ (module, file, line, col)). Directive lines are the boundaries, so the mapping is a cheap offset table that can be rebuilt on every keystroke.

| Option | Kotlin/JS accuracy | Effort | Verdict |
|---|---|---|---|
| **C. Syntactic**: tree-sitter-kotlin, identifiers in scope, directives, flags, phases | ❌ no types | Low | ✅ Day one |
| **A. Analysis API in the worker**: `analysis-api-standalone` at exactly the compiler's version, taken from `~/.m2` after `./gradlew install` (or from the dev repo), never from `build/` folders; one JS-platform source module per `// MODULE:`, depending on the stdlib-js klib | ✅ real JS platform, your build | High | 🎯 Long-term target |
| **B. JetBrains Kotlin LSP**: kbox as an LSP client over the materialized files | ⚠️ JVM-centric today | Low–medium | ⚠️ Optional stopgap |

#### Why A matters for a compiler engineer

If your branch changes resolution or diagnostics, completion and red code in kbox change with it, because they come from the same build you're testing. That's impossible with any IDE plugin bundled with a released compiler.

#### Worker-side sketch (A)

```kotlin
// kbox-worker, loaded reflectively; names are illustrative
val session = buildStandaloneAnalysisAPISession {
    buildKtModuleProvider {
        platform = JsPlatforms.defaultJsPlatform
        val stdlib = addModule(buildKtLibraryModule { addBinaryRoot(stdlibKlib); libraryName = "stdlib-js" })
        val lib  = addModule(buildKtSourceModule { moduleName = "lib";  addSourceRoot(src("lib"));  addRegularDependency(stdlib) })
        addModule(buildKtSourceModule { moduleName = "main"; addSourceRoot(src("main")); addRegularDependency(lib); addRegularDependency(stdlib) })
    }
}
// complete(file, offset): scope symbols at caret + members of receiver type (analyze(ktFile) { … })
```

> ⚠️ The standalone Analysis API is internal and changes often. That's acceptable only because kbox loads it at **exactly the same version** as the compiler (for a local build, the matching `install` publication, if the repo publishes it there; check this in the spike). Keep the protocol to Rust tiny (`complete`, `diagnostics`, `hover`) so the churn stays inside the worker. For release compilers there's no matching stable artifact, so completion falls back to syntactic (C), or to dev-repo Analysis API artifacts of exactly the same version where they exist.

#### An LSP server (later, optional)

The same mapping layer plus intelligence, exposed as an LSP server over snippet files (started from the app or by the future headless server, not as a `kbox` subcommand). External editors with LSP support (VS Code, Zed, Helix, …) then get correct multi-module completion too. This is the escape hatch for anyone who prefers their own editor.

## 13. Headless mode for UI agents (future)

Not implemented yet. `kbox --headless` will start a **headless server**: the same workbench (snippet document, compiler selection, OUTPUTS, viewers, `⌘P` actions) without a window, driven over a protocol by UI agents.

- **Same model, no window:** every action an agent can take is a UI action (open a snippet, edit it, `⌘S` run, `:compiler`, `:compare`, `:refresh`, open an output, *Why is this kept?*). Nothing exists only in headless mode, so features are designed and tested in the window first.
- **Stable addresses:** outputs are read by their OUTPUTS-tree addresses (§11.3), with a versioned schema (§11.10).
- **Warm workers:** the server lives as long as the agent session, so compiles stay as fast as in the window.
- **Safety:** never builds the compiler; reports `"outdated": true` when `dist` changed after the daemon's snapshot, and the refresh action picks it up. Runs Node with a timeout (default 10 s).
- **Pinned compilers:** `// KBOX_COMPILER: 2.2.20` makes agent runs reproducible on any machine, even without the monorepo.
- **Open:** the transport (stdio, a local socket, or the existing gRPC stack), the exact action set and how an agent attaches to a running window are open questions (§21).

## 14. Architecture

| kbox (Rust) | kbox-worker (JVM) | Node.js |
|---|---|---|
| **providers**: `DistReader` (dist, path, release ZIP) and `MavenReader` (m2, dev); snapshots, fingerprints, manual refresh; 2.0+ version gate | Starts with only its own tiny jar (no compiler dependency) | `node --enable-source-maps` |
| **project**: directive parser, VirtualProject, position map | `URLClassLoader` over the resolved compiler classpath (a snapshot of `dist` / `~/.m2`, or a download) | Runs `main` or the harness for `box()` |
| **engine**: `KOTLINC_ARGS` step routing and owned arguments (`outputs.toml`), pipeline, one output folder per compiler and its index | `K2JSCompiler().exec(collector, services, args)` via reflection | Timeout and output limits |
| **views**: outputs index (OUTPUTS tree, the `⌘P` palette, stable artifact addresses), viewers (code, map, IR, DCE, run, problems), diff models (IR phases, compiler comparison) | Captures diagnostics and stdout (DCE report) | Later: d8 or browser runners |
| **app** (`kbox-app`, GPUI Kit): workbench panels, OUTPUTS tree, viewer tabs, kbox's own editor element, the `⌘P` palette, popovers, hover cards, theme | Optional Analysis API session | |
| **launcher** (`kbox`): clap, no subcommands; opens the workbench; `--headless` reserved for the future agent server (§13) | No hot reload: one compiler per process; refresh restarts the process | |

Process boundaries: Rust ⇄ worker over JSON-RPC on stdio (one worker per `CompilerId`, plus one per analysis session if needed); Rust ⇄ Node as a child process per run.

> **UI-agnostic core.** Everything except `kbox-app` is plain Rust with no GPUI types: the snippet and editor model (rope, selections, sections, undo), the outputs index, diffs and source-map lookups. Platform services sit behind small traits: a `DaemonClient` (local process today, WebSocket for a hosted version), storage, clipboard and "run JS". The window and the future headless server share the same engine, and `kbox-core` is kept compiling for `wasm32-unknown-unknown`, so the GPUI web target stays a cheap option (§20, step 10).

### Rust crate layout (cargo workspace)

```
kbox/
├─ crates/
│  ├─ kbox-app/        # `kbox` binary: GPUI Kit workbench (desktop; web entry point later); `--headless` agent server later
│  ├─ kbox-core/       # project + editor model, directives, outputs.toml, pipeline (no UI, no GPUI)
│  ├─ kbox-providers/  # DistReader, MavenReader, downloads, snapshots, version gate
│  ├─ kbox-worker-client/  # spawn, JSON-RPC, restart on refresh
│  └─ kbox-views/      # DCE graph parser, IR dump splitter, source map index, diffs
└─ worker/             # Kotlin/Java, built to kbox-worker.jar (embedded via include_bytes!)
```

## 15. Worker protocol

The app communicates with the worker daemon via gRPC (`dev.kbox.daemon.DaemonService`):

```protobuf
service DaemonService {
  rpc Compile(CompileRequest) returns (CompileResponse);
  rpc SubscribeLogs(LogsRequest) returns (stream LogMessage);
}

enum Compiler {
  COMPILER_UNSPECIFIED = 0;
  KT_TO_JS_KLIB = 1;  // inputs: .kt files         -> output_dir: JS klib directory
  KLIB_TO_JS    = 2;  // inputs: exactly 1 JS klib -> output_dir: JS
}

message CompileRequest {
  Compiler compiler = 1;
  oneof compiler_version {
    string from_sources = 2;
    string from_release = 3;
  }
  repeated string args = 4;      // extra user flags, appended
  string cwd = 5;
  repeated string inputs = 6;
  string output_dir = 7;
}

message CompileResponse {
  string exit_code = 1;
  int32 exit_code_value = 2;
  repeated CompilerDiagnostic diagnostics = 3;
  string stdout = 4;
  int64 time_ms = 5;
}
```

### Stages and flag generation
The daemon owns stage argument generation and stdlib injection:
- `KT_TO_JS_KLIB` (Stage 1): accepts one or more Kotlin source files (`inputs`), adds `-Xir-produce-klib-dir`, `-libraries <stdlib>`, `-ir-output-dir <output_dir>`, and extra user `args`.
- `KLIB_TO_JS` (Stage 2): accepts exactly one klib directory (`inputs`), adds `-Xir-produce-js`, `-Xinclude=<klib>`, `-libraries <stdlib>:<klib>`, `-ir-output-dir <output_dir>`, and extra user `args`.
- The daemon automatically locates and injects the Kotlin/JS standard library klib (`kotlin-stdlib.klib`) from the resolved distribution.
- Relative `inputs` and `output_dir` paths are resolved against `cwd`. The daemon creates `output_dir` if it does not exist.

### Validation
The daemon validates requests in order (returning `INVALID_ARGUMENT` on error):
1. Compiler version (`from_sources` must be specified and point to an existing directory; `from_release` returns `UNIMPLEMENTED`).
2. Stage and path arguments:
   - `COMPILER_UNSPECIFIED` stage
   - empty `inputs`
   - blank `output_dir`
   - any missing input file/directory
   - `KLIB_TO_JS` with more or fewer than one input
3. Distribution and classpath resolution.

- The worker loads the compiler reflectively in its own `URLClassLoader`, so one worker daemon works with any distribution.
- Compiles run per request with stdout/stderr and diagnostic capturing.

## 16. Tech stack

| Concern | Choice | Notes |
|---|---|---|
| Launcher arguments | `clap` (derive) | No subcommands; only `--port` and the reserved `--headless`. Compile flags live in `KOTLINC_ARGS` |
| Async runtime | `tokio` | Worker I/O, debounce, Node processes, snippet watching |
| Desktop UI | **GPUI Kit** (`gpui-kit`, which pins a matching `gpui-pre` snapshot of Zed's GPUI) | Dock, tabs, tree, table, popovers, menus, theme (§11). Lives only in `kbox-app`; pin the version and upgrade on purpose |
| Editor | kbox's own GPUI element over `ropey` | Modeless; shaped visible lines only, `TextRun`s from tree-sitter, wavy diagnostics, IME through GPUI's input handler. GPUI Kit's code editor is a reference and a stopgap |
| Clipboard, windows, menus | GPUI platform layer | System clipboard, native menu bar on macOS, file dialogs |
| Highlighting / parsing | `tree-sitter` + `tree-sitter-kotlin`, `tree-sitter-javascript` | Incremental; JS pane highlighting too |
| File watching | `notify` (+ `notify-debouncer-full`) | Reload the open snippet file when it changes on disk (the compiler is never watched) |
| Source maps | `sourcemap` | Caret linking, map viewer, hover origins, `⌥⌘J` across per-file outputs |
| Diffs | `similar` | IR phase diffs and compiler comparison |
| Serialization | `serde`, `serde_json`, `toml` | Protocol, config, `result.json` |
| Shell-like splitting | `shell-words` | `:args`, `KOTLINC_ARGS` |
| Fuzzy search | `nucleo` or `fuzzy-matcher` | The `⌘P` palette (outputs, `>` commands, `:` kbox commands), phase picker |
| Paths | `directories` | XDG-style config and cache |
| Compiler downloads | `reqwest` + `zip` + `sha2` + `indicatif` | Release ZIPs, checksums, progress bar; `coursier` as a stopgap for dev builds |
| Versions | Small custom parser (handles `-dev-`, `-SNAPSHOT`, `-Beta`) | 2.0+ gate, per-version `outputs.toml` overrides |
| Worker | Kotlin/JVM (or plain Java) | about 150–250 lines; built by the kbox repo, not the Kotlin repo |

## 17. Alternatives considered

| Alternative | Pros | Cons | Decision |
|---|---|---|---|
| Gradle init script (`-I`) that prints the `cli-js` classpath, so kbox runs from class outputs | No `dist` packaging step | Couples kbox to module paths, task names and the configuration cache; kbox drives Gradle; not portable | No; rejected |
| Read `build/` or IntelliJ `out/` folders directly | Fastest feedback | Undocumented layout, same coupling as above | No |
| **Require `dist` / `install` output** | Standard artifacts; same code path as releases; portable | `dist` repacks `kotlin-compiler.jar` after each change | **Yes** (§5) |
| Hot reload of the compiler (file watcher) | No manual step | Debounce on half-written JARs, classloader leaks, surprises mid-session | No; manual refresh (<kbd>Ctrl</kbd>+<kbd>R</kbd>) |
| Local builds only | Fewer moving parts | No "was it already like this in the release?"; useless without the monorepo | No; providers (§6) |
| Support pre-2.0 / the legacy JS backend | Wider history | Two backends, K1 branches, different flags and stdlib format | No; 2.0+ only, `:compiler!` escape hatch |
| Run through box-test infrastructure | Exact test semantics | Gradle configuration on every run (tens of seconds) | No; `export-box` instead |
| Everything in Kotlin (one JVM process) | No IPC, compiler in-process | Doesn't meet the "practise Rust" goal (Compose Desktop would be the UI) | No (valid if speed of delivery wins) |
| GraalVM native image of the compiler | Instant start | Reflection-heavy, churns with every build | No |
| Append-only REPL cells | Familiar | Can't edit earlier code; doesn't match whole-program compilation | No; one document, recompiled as a whole |
| Revision history with diffs between compiles | Answers "what did my edit change?" | Storage, a timeline, baselines in every view; most questions are about the current output | No, for now: each compile replaces the previous one |
| kbox's own flag names (`--per-module`, `--ir-dump`) mapped to compiler arguments | Shorter to type | A second vocabulary to learn and keep in sync with every compiler version; hides what the compiler really gets | No; the real arguments, with completion from the compiler's `-X` help |
| Compile flags as CLI options or toolbar toggles | Quick to toggle | The snippet alone doesn't say how it was compiled; copies, shared snippets and agent runs lose the flags | No; real compiler arguments in `// KOTLINC_ARGS:` in the snippet (§8) |
| External `$EDITOR` only | Your own editor | Doesn't understand virtual files and modules | Escape hatch (`:edit`) |
| Modal built-in editor | Fewer keystrokes for power users | Learning curve, hidden modes, key conflicts (e.g. <kbd>Ctrl</kbd>+<kbd>R</kbd>) | No; modeless editor with standard desktop keys |
| Terminal UI (ratatui + crossterm) | One binary, works over SSH and in tmux | Cell grid: no pane-limited selection without mouse capture, OSC 52 clipboard, undercurl and font detection, Meta-key problems on macOS; the sketches could only be approximated | No; desktop window |
| egui / eframe | Stable releases, fast builds, good docs | Immediate mode redraws need a manual layout cache for big files; no wavy underlines; less crisp text | Fallback if GPUI churn hurts too much (the core has no UI types) |
| Tauri + Monaco (web UI) | Reuses the HTML sketches, a real code editor and diff for free | The UI is TypeScript, not Rust | No |
| **GPUI Kit desktop app** | Zed-grade text rendering and performance, dock / tabs / tree out of the box, full control over a custom editor, a web target | Pre-1.0 API, thin docs, heavy builds | **Yes** (§11, §16) |

## 18. Prior art

| Tool | Local compiler build | Released versions | Kotlin/JS output | IR / DCE | Agent-friendly |
|---|---|---|---|---|---|
| play.kotlinlang.org / kotlin-compiler-server | ✖ | ✔ (a few) | ✔ (JS) | ✖ | ~ |
| Compiler Explorer (godbolt) | ✖ (self-hosting possible) | ✔ | ~ | ✖ | ~ |
| Kotlin REPL / scripting / ki shell | ~ | ✔ | ✖ (JVM) | ✖ | ✖ |
| Box tests + IDE devkit plugin | ✔ | ✖ | ✔ | ~ (via test directives) | ~ (slow) |
| **kbox** | ✔ | ✔ (2.0+, side by side) | ✔ | ✔ | ✔ |

## 19. Risks & mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| CLI flags and phase names change | Features silently stop working | `outputs.toml`, runtime discovery (`-Xlist-phases`, `-X` help), passthrough, prominent unknown-flag warnings |
| Linking moves out of the "compile" operation (in the Build Tools API, `-Xir-produce-js` and `-Xinclude` are restricted for compile operations starting with 2.6.0) | Step 2 breaks on future versions | Put the link step behind one `Linker` trait in Rust and one method in the worker; switch to a dedicated entry point when it appears |
| Forgot to run `dist` after a change | Testing an old compiler | "Outdated" hint when `dist` differs from the snapshot; compiler id, version and `build.txt` shown in the compiler chip's tooltip (and later in headless results). kbox can't know about sources you haven't built, by design |
| `dist` is slower than compiling only `cli-js` | Longer compiler edit → try loop | Measure in the spike; use `install` if faster; the snippet loop itself stays warm |
| `dist` rewrites JARs while the daemon runs | Crashes mid-compile | Load from a hard-linked or copied snapshot, never from `dist/` directly |
| Stdlib klib out of sync with the compiler | Klib ABI errors | Always take both from the same `dist` / `install` output, in the same snapshot |
| Analysis API churn | Completion breaks | Fall back to syntactic completion automatically; keep the protocol tiny |
| IR dumps are huge | Disk and slowness | Dump only the requested phases by default; "all phases" is opt-in; only the last run is kept on disk |
| Compiler writes to `System.out` | Corrupts the protocol | A separate protocol channel; per-request stdout capture |
| Memory: one warm worker per compiler, plus analysis | 2–4 GB RAM (more in comparison mode) | Shut down idle workers; worker state in the status line and `:compilers` |
| Flags differ between the two sides of a comparison | Misleading diffs | Resolve flags per compiler version; report flags unknown to one side next to the diff |
| Dev builds aren't available as ZIPs | Harder downloads | Start with release ZIPs; `coursier` as a stopgap; a minimal POM resolver later |
| Newer compilers require a newer JDK | Worker fails to start | `min_java` per resolved compiler; pick `JAVA_HOME` from `kbox.toml` or `/usr/libexec/java_home` |
| GPUI / GPUI Kit API churn | Upgrades break the app | Pin `gpui-kit`; upgrade on purpose; keep GPUI types inside `kbox-app` so the core never breaks; egui as a fallback |
| A custom editor element is real work | The editor lags behind the rest | Start from GPUI's `input` example and GPUI Kit's editor; shape only visible lines; GPUI Kit's editor as a stopgap |
| Someone points kbox at a pre-2.0 compiler | Broken pipeline | Explicit version gate with a clear error; `:compiler!` to bypass |

## 20. Roadmap

0. **Spike (1–2 evenings).** By hand: run `K2JSCompiler` twice (klib, then link) from `dist/kotlinc/lib` with a shell script, run the result with Node, and time an incremental `./gradlew dist` vs `install`. This confirms every assumption in this report.
1. **`DistReader`.** `local` / `dist:` / `path:` specs, checkout auto-detection, the "no dist" error, version from `build.txt`.
2. **Engine (cold JVM).** Directive parser (FILE, MODULE, KOTLINC_ARGS), materialization, two-step pipeline, Node run, `result.json`, output folder per compiler, driven from the window.
3. **Release provider + version gate.** Download the GitHub release ZIP, compiler cache, `:compilers`, 2.0+ check. An hour or two of work, and kbox becomes testable without a local build.
4. **Warm worker.** One worker per `CompilerId`; snapshot cache, manual refresh (<kbd>⌘</kbd><kbd>⇧</kbd><kbd>R</kbd>, `:refresh`) and the "outdated" hint; `:cmd`, `:args`.
5. **Desktop app v0 (GPUI Kit).** A 1–2 day spike first (dock + tree + tabs, a rope-backed editor element, scrolling the 88 KB stdlib). Then the §11.1 default experience: three fixed panels plus maximize, editor in the fixed SOURCE tab (unsaved `●`, dim directives, inline hints), the quiet OUTPUTS tree (js, ir, dce, run, problems; *Show all outputs*; *Other versions*) for all granularities, viewer tabs with preview and *follows caret*, the `⌘P` palette over all outputs and commands, the compile states without focus changes or dimming, one status line, `⌘S` run (optional debounce), syntactic completion for directives, compiler arguments and phases. Theme from the mockup palette, context menus, hover cards. The rearrangeable dock comes later, when it's needed.
6. **Inspection viewers.** IR viewer (changed-phase markers per file; maximized: phase list + before/after diff), DCE viewer (why), map viewer, caret linking and `⌥⌘J` across per-file outputs, *mine only* folding.
7. **Comparison mode.** **Compare with…** and `:compare`, with side-by-side views for JS, IR and DCE; `MavenReader` for `m2:` and `dev:`.
8. **Analysis API intelligence.** Live diagnostics and completion through the worker, multi-module aware (local compilers; syntactic fallback for releases).
9. **Headless server for UI agents.** `kbox --headless` (§13): the workbench without a window, driven over a protocol.
10. **Ecosystem.** Export as box test, Wasm, possibly an LSP server, and a **hosted web version**: the same GPUI Kit app built for the browser, with the daemon on a server behind `DaemonClient`.

## 21. Open questions

- Is there (or will there be) a stable linking entry point for Kotlin/JS that kbox should target instead of `-Xir-produce-js`?
- How much of the DCE reachability output format is stable enough to parse? Possibly a small structured-output flag would be worth proposing upstream later. That would be an optional repo change, not a requirement.
- Which box-test directives matter most beyond FILE, MODULE and LANGUAGE (for example `IGNORE_BACKEND`, `JS_MODULE_KIND`, `EXPECTED_REACHABLE_NODES`)?
- Should kbox also support Wasm (`K2JSCompiler` covers Wasm too)? The architecture allows it: a Wasm target with a different runner.
- Headless mode (§13): which transport (stdio, a local socket or the existing gRPC stack), which action set, and can an agent attach to an already open window instead of starting its own server?
- Editor: how long can GPUI Kit's code editor serve as a stopgap before kbox's own element (rope, sections, source-map highlights) replaces it?
- Which release range should kbox's own CI test against: every 2.x minor, or only the latest two plus the local snapshot?
- Dev builds: is `coursier` acceptable as an optional external dependency, or should kbox resolve POMs itself from day one?
- UI defaults (§11.1): is `compile = "on-save"` the right default, or does `auto` feel better in practice? Is one document with section jumps and narrowing enough, or do people want real per-file editor tabs? At which window width should OUTPUTS become a slide-over by default?
- Is overwriting every compile enough, or will people want to keep one earlier run around (for example "pin this output") to compare against later?
- Hosted version: where do daemons run (per user or pooled), how are user snippets sandboxed, and is GPUI's web target (single canvas, WebGPU / WebGL2) good enough for the editor?

---

*Generated 2026-10-08, updated with compiler providers, the 2.0+ scope, the nano-like editor, the "standard artifacts only" model (`dist` / `install` required) and manual refresh; updated 2026-10-12 with a reworked UI section (§11: a workbench with an OUTPUTS tree for every artifact and a tabbed viewer, plus mouse selection and visual style); updated again on 2026-10-12: the UI is a GPUI Kit desktop app, the CLI stays headless, and the sketches are restyled as desktop windows (toolbar, dock, real tabs, menus, hover cards); updated again: no revisions (each compile replaces the last one), compile options in the snippet instead of CLI flags, SOURCE as a fixed dock tab, and the revision-diff sketch removed; updated again: no section strip in SOURCE, real compiler arguments in `// KOTLINC_ARGS:` instead of kbox flags, and OUTPUTS grouped by compiler version folder; updated again: lower cognitive load (a quiet OUTPUTS tree, one status line, an unsaved `●` on the SOURCE tab, one `⌘P` palette, one highlight colour, inline hints, no automatic focus changes or dimming, fixed panels first, eight core keys). updated 2026-10-20: no subcommands, `--headless` reserved. Numbers marked as estimates and code samples marked as illustrative must be validated in the spike (roadmap step 0). Markdown version of [`kbox-research.html`](kbox-research.html).*
