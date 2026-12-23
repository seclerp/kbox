# Set up the kbox MCP server

The server is the `kbox-mcp` command, installed together with kbox. Version 0.3.0 and older do not have it. It talks MCP over stdin and stdout.

## 1. Check the command

```
kbox-mcp --version
```

If it is missing, ask the user to install or update kbox:

- macOS: `brew install seclerp/tap/kbox`
- Windows: `winget install seclerp.kbox`
- Linux: unpack the archive from https://github.com/seclerp/kbox/releases, keep its files together, and put its directory on `PATH`

It also needs Java 21: `JAVA_HOME`, or `java` on `PATH`.

## 2. Register the server

Ask the user before changing their agent's configuration.

| Agent | How |
|---|---|
| Claude Code | `claude mcp add --scope user kbox -- kbox-mcp` |
| Codex | `codex mcp add kbox -- kbox-mcp` |
| OpenCode | `opencode mcp add kbox -- kbox-mcp` |
| Pi | `pi mcp add kbox -- kbox-mcp` |
| Junie | the JSON below in `~/.junie/mcp/mcp.json` |
| Others | command `kbox-mcp`, no arguments, stdio transport |

Junie, and most other agents with a JSON file:

```json
{
  "mcpServers": {
    "kbox": { "command": "kbox-mcp" }
  }
}
```

If the file exists, add the `kbox` entry to it.

## 3. Restart

Most agents load MCP servers at startup: ask the user to restart the agent.

## Options

- `--kotlinc-sources /path/to/kotlin` or `KOTLINC_SOURCES`: a Kotlin checkout that calls can name as `local`. It also becomes the default compiler.
- `KBOX_COMPILERS_DIR`: where downloaded compilers are stored.
- `KBOX_JAVA`, `KBOX_NODE`: the Java and Node.js that run compiled programs.

Logs are in `~/.cache/kbox/kbox.log` and `~/.cache/kbox/session-runner.log`.
