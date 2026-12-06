# Peeper extension for Claude Desktop

An [MCPB](https://github.com/anthropics/mcpb) extension (`peeper.mcpb`) that lets Claude Desktop
use the MCP server built into the running Peeper app: list cameras, take snapshots, read alarms,
change the layout, start recording and move PTZ cameras. What Claude may do is still decided in
Peeper, by Settings > MCP > Allow AI agents and the control switch next to it.

## Why a proxy

Peeper listens on Streamable HTTP at `http://127.0.0.1:<port>/mcp` and wants
`Authorization: Bearer <token>`. Claude Desktop connectors cannot reach localhost, so this
extension runs `server/proxy.js` with the Node that Claude Desktop bundles. It reads JSON-RPC
messages from stdin (one per line), POSTs each to Peeper and writes the answers to stdout. It has
no dependencies, only Node built-ins.

## Install

The Peeper installer (MSI) puts `peeper.mcpb` next to `peeper.exe`. Open it (double-click, or
drag it into Claude Desktop > Settings > Extensions), then fill in:

- Port: shown in Peeper Settings > MCP.
- Token: copy it with Copy token in Peeper Settings > MCP.

## Security

- The proxy connects to `127.0.0.1` only; the host is fixed in code, only the port is a setting.
- The token is a sensitive setting: Claude Desktop keeps it in its secure store and hands it to
  the proxy in the `PEEPER_MCP_TOKEN` environment variable. It is never on the command line (other
  processes can read arguments), never logged and never put in an error message. Request bodies
  are not logged either.
- A wrong or missing setting, or a Peeper that is not running, becomes a JSON-RPC error with a
  plain explanation; it does not crash the extension.

## Develop

Files: `manifest.json` (MCPB manifest 0.3), `icon.png`, `server/proxy.js`, `test/`.

```powershell
pwsh scripts/test-extension.ps1                 # node --test extensions/claude-desktop/test/*.test.js
pwsh scripts/build-mcpb.ps1 -OutDir <folder>    # writes <folder>\peeper.mcpb ( -Test runs the tests first)
```

The build zips the manifest and `server/` (not `test/`) with forward-slash entry names and fixed
timestamps, so the same input gives the same file. It stamps the manifest `version` from
`[workspace.package] version` in the root `Cargo.toml`; keep the `version` in `manifest.json`
equal to it so the source reads the same as the package.
