# Releasing

Releases are made with [cargo-release](https://github.com/crate-ci/cargo-release), run from `kbox-desktop/`. Pushing a `v*.*.*` tag starts the release workflow (`.github/workflows/release.yml`), which builds all targets and publishes the GitHub release.

## Making a release

Before releasing:

- Be on `main` with a clean tree. cargo-release refuses modified or untracked files.
- Summarize the changes since the last release under `## [Unreleased]` in `CHANGELOG.md`. These bullets become the release notes. `cargo release changes` lists the commits since the last tag.

```
cd kbox-desktop
cargo release <version> --execute --no-confirm
```

Drop `--execute` for a dry run. With it, cargo-release:

1. Inserts `## [<version>] - <date>` below `## [Unreleased]` in `CHANGELOG.md`, and updates the compare links at the bottom of the file: `[Unreleased]` now compares from `v<version>`, and a new `[<version>]` line compares the previous tag with `v<version>`.
2. Bumps `version` in the root `Cargo.toml`; all crates inherit it through `version.workspace = true`. `Cargo.lock` is updated. This is a no-op when the version does not change, as in the first release: `cargo release 0.1.0` commits only the changelog heading.
3. Creates one commit, `misc: Release v<version>`.
4. Tags it `v<version>`.
5. Pushes `main` and the tag to `origin`. The tag push starts the release workflow.

## The two `release.toml` files

The root `release.toml` holds the shared settings: `allow-branch`, `shared-version`, `consolidate-commits`, `publish = false` (no crates.io), `tag = false`, and the release commit message. `kbox-desktop/release.toml` overrides them for the binary crate: it enables the tag named `v{{version}}` and the `CHANGELOG.md` rewrite. cargo-release merges both files when run from `kbox-desktop/`, which is why releases start there. Only the desktop crate is tagged, so the whole workspace releases under one tag.

## Changelog rules

The workflow takes the release notes from `CHANGELOG.md` and fails the build unless there is exactly one `## [<version>] - YYYY-MM-DD` heading with content. Don't write this heading by hand; cargo-release inserts it with the current date. Collect notes under `## [Unreleased]` between releases.

The link definitions at the end of the file turn the headings into compare links, newest first:

```
[Unreleased]: https://github.com/seclerp/kbox/compare/v<latest>...HEAD
[<latest>]: https://github.com/seclerp/kbox/compare/v<previous>...v<latest>
```

Don't edit them by hand either. cargo-release rewrites the `[Unreleased]` line on each release and adds the new version's line below it. It stops the release unless there is exactly one `...HEAD` link and one `[Unreleased]: ` line, so keep both. Labels match the heading text without the `v` (`[0.1.1]`, not `[v0.1.1]`). The definitions sit after the oldest section, so they never end up in a release's notes.

## The release workflow

Runs on a `v*.*.*` tag push, or manually via `workflow_dispatch` (builds every target and uploads no release assets). Four targets:

| OS | Target | Artifact |
|---|---|---|
| Ubuntu | `x86_64-unknown-linux-gnu` | `tar.gz`: `kbox`, `kbox-mcp` and session-runner dist |
| macOS 15 | `aarch64-apple-darwin` | `zip`: `kbox.app` from `scripts/bundle-macos.sh`, with `kbox-mcp` beside `kbox` |
| macOS 15 (Intel) | `x86_64-apple-darwin` | `zip`: `kbox.app` |
| Windows | `x86_64-pc-windows-msvc` | `zip`: `kbox.exe`, `kbox-mcp.exe` and session-runner dist |

Each target runs `./gradlew installDist`, builds `kbox` and `kbox-mcp` with `cargo build --release --locked -p kbox-desktop -p kbox-mcp`, packages the result, and uploads it to the GitHub release with the extracted notes. The Windows build links the MSVC runtime statically (`-C target-feature=+crt-static`), so both executables run without the VC++ Redistributable. After the upload, the Windows leg renders the winget manifests, updates winget (the runner's copy can be too old for the manifest schema), runs `winget validate`, and uploads them as the `winget-manifests` workflow artifact.

## The website

`.github/workflows/website.yml` publishes `website/` to https://kbox.seclerp.me after every run of the release workflow, and after a push to `main` that changes the site. It replaces `{{VERSION}}` in `index.html` with the latest release. If a download link on the page doesn't work, it publishes nothing and the old site stays online.

The Windows tab offers the zip until winget-pkgs accepts the first `seclerp.kbox` PR. After that, change the tab to `winget install seclerp.kbox` by hand.

## Package managers

Two jobs publish the release after the builds succeed:

- `bump-homebrew-tap` runs the tap's `scripts/bump.sh` and pushes the updated `Formula/kbox.rb` to `seclerp/homebrew-tap`. It needs the `HOMEBREW_TAP_TOKEN` secret, which is used only to push. Release downloads are public, so `bump.sh` needs no token to read them.
- `publish-winget` (tags only) installs the `seclerp.kbox` manifest from the `winget-manifests` artifact, checks that `kbox --version` and `kbox-mcp --version` exit with 0 and that `session-runner\bin\kbox-session-runner.bat` sits beside the installed `kbox.exe`, then runs `wingetcreate submit` to open a PR in `microsoft/winget-pkgs`. It needs the `WINGET_TOKEN` secret. The test install passes `--ignore-local-archive-malware-scan` and enables the `LocalArchiveMalwareScanOverride` setting it requires: winget's archive scan for local manifests rejects the bundled Java jars (compressed directory entries, sticky mode bits), and installs from the winget source don't run that scan.

The job skips submission when an open winget-pkgs PR titled `seclerp.kbox <version>` or an existing `manifests/s/seclerp/kbox/<version>` already exists, so a re-run is safe.

### Secrets

- `HOMEBREW_TAP_TOKEN`: pushes the formula update to `seclerp/homebrew-tap`.
- `WINGET_TOKEN`: a classic PAT from `seclerp` with `public_repo` scope. `wingetcreate` forks `microsoft/winget-pkgs` into that account if needed. The job fails with a clear message when it is missing.

### Winget templates and moderation

The manifest templates live in `packaging/winget/` (`seclerp.kbox.yaml`, `seclerp.kbox.installer.yaml`, `seclerp.kbox.locale.en-US.yaml`). Placeholders are `{{VERSION}}`, `{{TAG}}`, `{{INSTALLER_SHA256}}`, `{{RELEASE_DATE}}` and `{{RELEASE_NOTES}}`. `scripts/winget-manifests.sh --tag vX.Y.Z --version X.Y.Z --zip <path> [--release-notes <file>] --out <dir>` renders them into `<dir>/manifests/s/seclerp/kbox/<version>/`. Edit the templates there, not the rendered output. The script also writes the `# yaml-language-server: $schema=...` header that `winget validate` expects at the top of each rendered file, built from the template's `ManifestType` and `ManifestVersion`. The templates leave it out so editors don't check the placeholders against the schema.

The first `seclerp.kbox` PR in `microsoft/winget-pkgs` needs moderator review before `winget install seclerp.kbox` works. Later versions go through the same path, and winget-pkgs' automated checks review them.
