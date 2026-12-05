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

You do not have to type the path. While **Allow AI agents (MCP)** is on, **Settings > Advanced**
shows **Connect an AI app** under the two switches: the exact path of `peeper-mcp.exe` for the
Peeper that is running, the `claude mcp add` command for Claude Code, the `mcpServers` block for
Claude Desktop, and the plain values (stdio, command, no arguments) for any other MCP app. Each has
a **Copy** button. If Peeper was started with `CAMDECK_HOME` set, the same variable is added to
each setup, because the AI app does not inherit Peeper's environment and the pipe name depends on
the data folder. The examples below are what the panel gives for a default install.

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

### Any other MCP app

Add a local server that talks over stdio, with the command `C:\Program Files\Peeper\peeper-mcp.exe`
and no arguments.

## Tools

Cameras are named by their display name and an opaque id such as `cam-0123456789`. Agents never
see serial numbers, IP addresses, account names or picture links. A camera that has no name of its
own is shown as "Camera 1", "Camera 2" and so on (its place in the list), never as the model and
the last digits of the serial that the Peeper window uses.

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
  Windows user can open it, remote machines are refused, and there is no network port. The pipe
  exists only while **Allow AI agents** is on; turning it off closes the pipe and every connection
  at once, and an idle connection is closed after 5 minutes.
- Before it sends anything, `peeper-mcp.exe` checks that the pipe belongs to the `peeper.exe` in
  its own folder. Another program on that pipe is refused.
- If Peeper is not running, or **Allow AI agents** is off, the tools answer "Peeper is not
  running, or its AI agent access is off. Start Peeper and turn on Settings > Advanced > "Allow AI
  agents (MCP)", then try again."
- Anything an agent reads goes to the AI app you connected, and from there to its provider. Camera
  pictures and alarm pictures included. Switch **Allow AI agents** off when you do not want that.

## Troubleshooting

- **"Peeper is not running, or its AI agent access is off"**: start Peeper and turn on **Allow AI
  agents (MCP)**. The server reconnects by itself.
- **"AI agent access is off. In Peeper, open Settings > Advanced and turn on "Allow AI agents
  (MCP)"."** (Peeper switched it off while the AI app was connected): turn the switch back on.
- **"This tool changes something and control is off. ..."**: turn on **Let AI agents control
  Peeper** in **Settings > Advanced**.
- **"The program on Peeper's pipe is not the peeper.exe installed next to peeper-mcp.exe"**: the
  pipe belongs to another program, so nothing was sent. Make sure `peeper-mcp.exe` and `peeper.exe`
  are from the same install, and close any other program using the pipe.
- **"Peeper did not answer, so it is not known whether the action ran"**: an action such as a PTZ
  move is never sent twice. Check with `list_cameras` or `app_status`, then try again.
- **"Eco mode has stopped this camera's stream ..."**: Eco stops cameras while the Peeper window
  is hidden or not in focus. Turn Eco mode off (`set_eco_mode`) or bring the window back.
- **A snapshot fails**: the camera must be live or reachable. See **Tile status** in the
  [user guide](user-guide.md#tile-status).
- **Two Peeper copies**: each data folder has its own pipe. `peeper-mcp.exe` picks the folder the
  same way Peeper does: `CAMDECK_HOME` if set, else the `data` folder next to it. Set
  `CAMDECK_HOME` in the AI app's server `env` to reach a copy that uses it.

Design notes: [ADR-0038](adr/0038-mcp.md).
