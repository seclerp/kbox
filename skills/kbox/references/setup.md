# Set up kbox

Install kbox, then register its MCP server: the `kbox-mcp` command, which talks MCP over stdin and stdout. Skip the steps that are already done.

## 1. Install or update kbox

```
kbox-mcp --version
```

If it prints 0.4.0 or newer, go to step 2. Older versions of kbox do not have this command: if it is missing but `kbox --version` works, update kbox instead of installing it.

Ask the user before you install or update, unless they already asked you to install kbox.

### macOS

| Install | Update |
|---|---|
| `brew install seclerp/tap/kbox` | `brew update`, then `brew upgrade seclerp/tap/kbox` |

Keep the full name `seclerp/tap/kbox`: Homebrew refuses the short one until the user trusts the tap.

### Windows

| Install | Update |
|---|---|
| `winget install --id seclerp.kbox --exact` | `winget upgrade --id seclerp.kbox --exact` |

If winget can't find the package, unpack the latest release with PowerShell. The same commands update it:

```powershell
$version = (Invoke-RestMethod https://api.github.com/repos/seclerp/kbox/releases/latest).tag_name
$name = "kbox-$version-x86_64-pc-windows-msvc"
$dir = "$env:LOCALAPPDATA\Programs\kbox"
Invoke-WebRequest "https://github.com/seclerp/kbox/releases/download/$version/$name.zip" -OutFile "$env:TEMP\$name.zip"
Expand-Archive "$env:TEMP\$name.zip" $env:TEMP -Force
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item "$env:TEMP\$name\*" $dir -Recurse -Force
```

The command is then `%LOCALAPPDATA%\Programs\kbox\kbox-mcp.exe`.

winget changes `PATH`, but your running shell keeps the old one. Refresh it before the next check, also after installing Java or Node.js:

```powershell
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
```

### Linux

Releases are for x86_64 only. On another architecture, stop and point the user to https://github.com/seclerp/kbox/blob/main/CONTRIBUTING.md to build kbox from source.

These commands install and update:

```sh
version=$(curl -fsSLI -o /dev/null -w '%{url_effective}' https://github.com/seclerp/kbox/releases/latest | sed 's|.*/||')
mkdir -p ~/.local/share/kbox ~/.local/bin
curl -fsSL "https://github.com/seclerp/kbox/releases/download/$version/kbox-$version-x86_64-unknown-linux-gnu.tar.gz" |
  tar -xz --strip-components=1 -C ~/.local/share/kbox
ln -sf ~/.local/share/kbox/kbox ~/.local/share/kbox/kbox-mcp ~/.local/bin/
```

The command is then `~/.local/bin/kbox-mcp`.

## 2. Check Java and Node.js

Look for both. If one is missing, ask the user whether to install it, and show the command. Ask about Java and Node.js separately, and install only what the user agreed to.

| | Java 21 or newer | Node.js |
|---|---|---|
| Needed to | Compile anything | Run JS and Wasm programs |
| Look for | `JAVA_HOME`, else `java -version`. On macOS also `brew --prefix --installed openjdk@21` | `KBOX_NODE`, else `node --version` |
| macOS | `brew install openjdk@21` | `brew install node` |
| Windows | `winget install --id EclipseAdoptium.Temurin.21.JDK --exact` | `winget install --id OpenJS.NodeJS.LTS --exact` |
| Linux | the distribution's OpenJDK 21 package | the distribution's Node.js package |
| If the user says no | Go on, and tell them that kbox can't compile without it | Go on: JVM programs run, JS and Wasm only compile |

- An older Java counts as missing. Install Java 21 beside it and don't remove it.
- kbox uses `JAVA_HOME` first. If that, or `java` on `PATH`, still is an older Java, set `JAVA_HOME` to the Java 21 directory for the MCP server only, in step 3.
- On macOS, `java -version` can still fail after `brew install openjdk@21`. That is fine: kbox finds it.
- If a command needs a `sudo` password, ask the user to run it.

## 3. Register the server

Ask the user before changing their agent's configuration, unless they already asked you to set up the server. Then register a user-level MCP server in the agent you are running in:

- name: `kbox`
- transport: stdio
- command: `kbox-mcp`, no arguments. Use its absolute path if `kbox-mcp` is not on `PATH`

Use your agent's own command for adding MCP servers if it has one. Otherwise edit its configuration file and keep the existing entries. Don't guess the format: check the command's help or the agent's documentation first.

Afterwards, check that the agent's configuration lists `kbox`.

### Fallback

Use this only if you can't find out how your agent registers MCP servers. It may be out of date.

| Agent | How |
|---|---|
| Claude Code | `claude mcp add --scope user kbox -- kbox-mcp` |
| Codex | `codex mcp add kbox -- kbox-mcp` |
| OpenCode | `opencode mcp add kbox -- kbox-mcp` |
| Pi | `pi mcp add kbox -- kbox-mcp` |
| Junie | the JSON below in `~/.junie/mcp/mcp.json` |

```json
{
  "mcpServers": {
    "kbox": { "command": "kbox-mcp" }
  }
}
```

## 4. Check and restart

1. Run the registered command with `--version`. It must print 0.4.0 or newer.
2. Ask the user to restart the agent, because most agents load MCP servers at startup. If an installer changed `PATH`, they need to start it from a new terminal.
3. After the restart, `list_compilers` must answer.

## Options

- `--kotlinc-sources /path/to/kotlin` or `KOTLINC_SOURCES`: a Kotlin checkout that calls can name as `local`. It also becomes the default compiler.
- `KBOX_COMPILERS_DIR`: where downloaded compilers are stored.
- `KBOX_JAVA`, `KBOX_NODE`: the Java and Node.js that run compiled programs.

Logs are in `~/.cache/kbox/kbox.log` and `~/.cache/kbox/session-runner.log`.
