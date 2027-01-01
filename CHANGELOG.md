# Changelog
## [Unreleased]

### Changed
- mcp: The agent setup prompt also installs kbox, and offers to install Java and Node.js

## [0.4.0] - 2026-12-28

### Added
- compile: Link Log diagnostics to their position in the snippet (#19)
- ui: Show compiler diagnostics in the Source editor
- mcp: Headless MCP server (`kbox-mcp`) and an agent skill to compile and run Kotlin from AI agents (#38)

### Removed
- cli: The `--headless` flag, which was reserved and never did anything

### Fixed
- compilers: Keep running downloads when another kbox starts

## [0.3.0] - 2026-12-18

### Added
- compile: Kotlin/JVM target on Kotlin 2.0.0+, compiled to per-module jars and run with `java` (#34)

### Changed
- ui: Bump the vendored gpui-kit to v1.0.0: closing the last file tab empties
the center as before, side docks now pin their last panel, and middle-click
closes a tab without the fork patch (#50)

### Fixed
- compile: Do not pass -Xir-produce-klib-file to Kotlin 2.4.21 and newer (#31)
- compile: Report a clear error when the runner's Java is older than Java 21 (#53 by @Beehtrix)

## [0.2.0] - 2026-12-16

### Added
- compile: Kotlin/Wasm targets: Wasm-JS on Kotlin 2.4.0+ and Wasm-WASI on Kotlin 2.4.20+ (#35)
- ui: Compiler arguments editors for the Wasm pipeline stages, shown for the selected target (#35)
- compile: Report an error when the selected compiler is older than the target's supported range
- docs: Limitations section in the README with the target support matrix and a security disclaimer

### Fixed
- compile: Resolve the run's output directory through symlinks on every platform, not only on Unix
- compile: Report an error when compilation succeeds but produces no `main.mjs` or `main.js` to run

## [0.1.3] - 2026-12-14

### Changed
- The compiler arguments editors grow with their content from 2 to 10 rows, then scroll, instead of staying
2 rows tall. ([#51](https://github.com/seclerp/kbox/issues/51))

## [0.1.2] - 2026-12-14

### Fixed
- Releases publish the Windows archive again and reach Homebrew and winget.

## [0.1.1] - 2026-12-14

### Added
- kbox is available from Homebrew on macOS: `brew install seclerp/tap/kbox`.
- kbox is available from winget as `seclerp.kbox` on Windows, installed as a portable package with `kbox` on
`PATH`.
- kbox writes its own log to `kbox.log` in its user data directory, next to `session-runner.log`. `KBOX_LOG`
moves the file and `RUST_LOG` sets the verbosity (`info` by default).
([#49](https://github.com/seclerp/kbox/issues/49))
- Windows release builds link the MSVC runtime statically, so `kbox.exe` runs without the VC++
Redistributable.
### Fixed
- kbox no longer opens a console window on Windows, and compiles no longer flash a terminal window for the
compiler runner or Node.js. `--help`, `--version` and argument errors still print to the terminal kbox was
started from. ([#48](https://github.com/seclerp/kbox/issues/48))
- kbox finds its session runner when it is started through a symlink.

## [0.1.0] - 2026-12-11

### Added
- Initial release of kbox

[Unreleased]: https://github.com/seclerp/kbox/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/seclerp/kbox/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/seclerp/kbox/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/seclerp/kbox/compare/v0.1.3...v0.2.0
[0.1.3]: https://github.com/seclerp/kbox/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/seclerp/kbox/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/seclerp/kbox/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/seclerp/kbox/releases/tag/v0.1.0
