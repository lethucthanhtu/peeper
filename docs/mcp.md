# Peeper and AI agents (MCP)

Peeper can be used by AI apps such as Claude Code, Claude Desktop and Cursor through the
[Model Context Protocol](https://modelcontextprotocol.io). You can ask "which cameras are live?",
"show me the front door", "what were the last alarms?" or "turn Eco mode on".

It is **off by default**. Nothing is exposed until you switch it on.

## Turn it on

Open **Settings > Advanced** in Peeper. There are two switches:

| Switch | What it allows |
|--------|----------------|
| **Allow AI agents (MCP)** | Read-only tools: status, camera list, pictures, alarms, update status. |
| **Let AI agents control Peeper** | Actions: open a camera, change the layout, start or stop recording, change Eco mode, turn local detection on or off, move a PTZ camera. Needs the first switch as well. |

Both apply at once, even to an agent that is already connected. When an agent is connected,
Settings shows "An AI agent is connected." while one is. Every tool call is written to the log
(in `<data folder>\logs`) with the tool name only, never the arguments or the result.

## Connect your AI app

`peeper-mcp.exe` is installed next to `peeper.exe` (for example
`C:\Program Files\Peeper\peeper-mcp.exe`). The AI app starts it when it needs it; you do not run
it yourself. Peeper must be running, because the server only relays calls to the open app.

### Claude Code

```powershell
claude mcp add peeper -- "C:\Program Files\Peeper\peeper-mcp.exe"
```

Use the folder Peeper is installed in. Check with `claude mcp list`.

### Claude Desktop

Add this to `claude_desktop_config.json` (**Settings > Developer > Edit Config**), then restart
Claude Desktop:

```json
{
  "mcpServers": {
    "peeper": {
      "command": "C:\\Program Files\\Peeper\\peeper-mcp.exe"
    }
  }
}
```

### Cursor

Add the same `mcpServers` block to `%USERPROFILE%\.cursor\mcp.json`.

## Tools

Cameras are named by their display name and an opaque id such as `cam-0123456789`. Agents never
see serial numbers, IP addresses, account names or picture links.

| Tool | Needs | What it does |
|------|-------|--------------|
| `app_status` | Allow | Version, Eco mode, camera counts, layout and page, connected agents. |
| `list_cameras` | Allow | Each camera: id, name, state, recording, detection mode, PTZ and preset names, page. |
| `snapshot` | Allow | A picture from one camera, as an image. |
| `recent_alarms` | Allow | The newest alarms (1 to 50) with camera, kind, time and, up to 6 of them, the picture. |
| `get_eco_mode` | Allow | Whether Eco mode is on. |
| `update_status` | Allow | The update state and, when there is one, the newer version. It does not install anything. |
| `focus_camera` | Control | Opens the camera's page in the main window and brings the window forward. |
| `set_layout` | Control | Grid of 1, 4, 9 or 16 tiles, and/or a page number. |
| `recording` | Control | Start or stop recording one camera. Starting needs the camera to be live. |
| `set_eco_mode` | Control | Turn Eco mode on or off. |
| `set_detection` | Control | Turn local detection on or off for one camera. |
| `ptz_move` | Control | Pan, tilt and zoom from -1 to 1 for up to 5 seconds, then it always stops. |
| `ptz_goto_preset` | Control | Go to a saved preset by name. |

## How it stays private

- The server and Peeper talk over a Windows named pipe, `\\.\pipe\peeper-mcp-<hash>`. Only your
  Windows user can open it, remote machines are refused, and there is no network port.
- If Peeper is not running, the tools answer "Peeper is not running. Start Peeper, then try
  again."
- Anything an agent reads goes to the AI app you connected, and from there to its provider. Camera
  pictures and alarm pictures included. Switch **Allow AI agents** off when you do not want that.

## Troubleshooting

- **"Peeper is not running"**: start Peeper. The server reconnects by itself.
- **"AI agents are switched off" / "control is switched off"**: turn on the matching switch in
  **Settings > Advanced**.
- **A snapshot fails**: the camera must be live or reachable. See **Tile status** in the
  [user guide](user-guide.md#tile-status).
- **Two Peeper copies**: each data folder has its own pipe. `peeper-mcp.exe` picks the folder the
  same way Peeper does: `CAMDECK_HOME` if set, else the `data` folder next to it. Set
  `CAMDECK_HOME` in the AI app's server `env` to reach a copy that uses it.

Design notes: [ADR-0035](adr/0035-mcp.md).
