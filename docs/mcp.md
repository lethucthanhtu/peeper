# Peeper and AI agents (MCP)

Peeper can be used by AI apps such as Claude Code, Claude Desktop and Cursor through the
[Model Context Protocol](https://modelcontextprotocol.io). You can ask "which cameras are live?",
"show me the front door", "what were the last alarms?" or "turn Eco mode on".

It is **off by default**. Nothing is exposed until you switch it on.

## Turn it on

Open **Settings > MCP** in Peeper. There are two main switches (a third, for HTTP, is described under [HTTP (optional)](#http-optional)):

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

You do not have to type the path. While **Allow AI agents (MCP)** is on, **Settings > MCP**
shows **Connect an AI app** under the two switches: the exact path of `peeper-mcp.exe` for the
Peeper that is running, the `claude mcp add` command for Claude Code, the `mcpServers` block for
Claude Desktop, and the plain values (stdio, command, no arguments) for any other MCP app. Each has
a **Copy** button: an icon that turns into a check mark and reads "Copied" for about 2 seconds.
If Peeper was started with `CAMDECK_HOME` set, the same variable is added to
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

## HTTP (optional)

By default AI apps reach Peeper over stdio (see above). Some apps, such as Claude Code, VS Code and
Cursor, can also connect to a local web address. Claude Desktop cannot, so it stays on stdio.

It is **off by default**. To use it, open **Settings > MCP** and turn on **Allow AI apps to
connect over HTTP**. It needs **Allow AI agents (MCP)**; turning that off turns HTTP (and
**Let AI agents control Peeper**) off too. The switch applies at once. Turning it off stops the
server and drops every connection.

**Other programs and users on the same PC can reach this port, and only the token stops them, so keep it off on a shared Windows account.**

### Who can reach it

- Any program and any Windows user on this PC can connect to `127.0.0.1:<port>`. The bearer token
  is the only barrier. The stdio pipe is different: it has a per-user access list, so only your
  Windows user can open it. The HTTP port has nothing like that.
- Anyone who has the token can use every tool the two gates allow. With only **Allow AI agents
  (MCP)** and HTTP on, that means the read-only tools: the Peeper version, Eco mode, update
  status, the camera list (names, opaque ids, state, recording, detection mode, PTZ and preset
  names, layout and page), live pictures from any camera (`snapshot`), and the newest alarms with
  their pictures. It cannot move a camera or change anything. With **Let AI agents control
  Peeper** on as well, it can also open cameras, change the layout, start or stop recording,
  change Eco mode, turn local detection on or off, and move PTZ cameras.
- A program running as your Windows user can read the token from the Credential Manager, and a
  program that takes the port before Peeper starts can collect tokens sent to it. Keep HTTP off
  unless you use it, and use **Regenerate** if the token may have leaked.

### How it works

- While both switches are on, Peeper starts its helper
  `peeper-mcp.exe --http --port <n> --pipe <peeper pipe>` inside a Windows Job Object, so closing
  or killing Peeper ends it. After a crash it restarts with growing waits (2, 5, 15, 30, 60
  seconds) and gives up after 5 crashes in 10 minutes. The panel says so.
- It listens only on `127.0.0.1`, port `<port>`, path `/mcp`, and no other program can share the
  port. There is no `0.0.0.0`, no LAN access and no TLS.
- The port is picked once, the first time you turn HTTP on, from 49152-65535. It is saved in
  `config.toml` (`[mcp] http = true` and `[mcp] http_port`) and never changed silently. If the port
  is busy, the panel says so and offers **Choose another port**.
- The tools are the same 13 tools, and both gates (**Allow** and **Control**) are checked live in
  Peeper, exactly as for stdio. HTTP adds no tool and no write access. Control tools work only
  while **Let AI agents control Peeper** is on, which is off by default. Tools are marked read-only
  or not, so a client can ask you before it runs one.

### The token

- Every request needs `Authorization: Bearer <token>`. The token is 256 bits of randomness, shown
  as `pmcp_` followed by base64url text. It is made once per install, the first time you turn HTTP
  on.
- It is stored in the Windows Credential Manager as `camdeck/mcp/http-token`. It is never in
  `config.toml`, the logs or a command line; Peeper gives it to the helper on stdin. It goes only
  in the header, never in the URL.
- The panel shows it masked, with **Reveal/Hide**, a **Copy token** button and **Regenerate**. A
  revealed token hides itself after 30 seconds and when you leave the page.
- **Regenerate** asks first. The button is replaced by "Make a new token? Connected AI apps will
  disconnect until you give them the new token." with **Cancel** and **Confirm**. Focus starts on
  Cancel. Cancel, or Esc, changes nothing. Only Confirm makes a new token. After either answer the
  focus returns to **Regenerate**.
- After **Regenerate**, the old token stops working at once, so update your AI apps. The "new
  token" message appears only after Windows has saved the new token; if saving fails you get an
  error instead and HTTP stays off until you turn the switch off and on.
- A **Copy** button that includes the token puts it on the clipboard. Peeper clears the clipboard
  after 60 seconds if it still holds that token. It cannot remove it from **Windows clipboard
  history (Win+V)** or from a clipboard manager, which may keep a copied token. Turn clipboard
  history off, delete the entry, or prefer the `${PEEPER_MCP_TOKEN}` forms below, which keep the
  token out of the clipboard and out of the client JSON file.

### Connect an AI app over HTTP

While the HTTP switch is on, **Settings > MCP > Connect an AI app** also shows a status line,
the URL `http://127.0.0.1:<port>/mcp`, the token row and ready snippets. The `${...}` forms keep the
token out of the client's JSON file: set the environment variable `PEEPER_MCP_TOKEN` to the token
first.

Claude Code, one command:

```powershell
claude mcp add --transport http peeper http://127.0.0.1:<port>/mcp --header "Authorization: Bearer <token>"
```

Claude Code, `.mcp.json`:

```json
{
  "mcpServers": {
    "peeper": {
      "type": "http",
      "url": "http://127.0.0.1:<port>/mcp",
      "headers": { "Authorization": "Bearer ${PEEPER_MCP_TOKEN}" }
    }
  }
}
```

VS Code, `mcp.json` (it asks for the token once and hides it):

```json
{
  "inputs": [
    { "type": "promptString", "id": "peeper-token", "description": "Peeper token", "password": true }
  ],
  "servers": {
    "peeper": {
      "type": "http",
      "url": "http://127.0.0.1:<port>/mcp",
      "headers": { "Authorization": "Bearer ${input:peeper-token}" }
    }
  }
}
```

Cursor, `mcp.json`:

```json
{
  "mcpServers": {
    "peeper": {
      "url": "http://127.0.0.1:<port>/mcp",
      "headers": { "Authorization": "Bearer ${env:PEEPER_MCP_TOKEN}" }
    }
  }
}
```

### What the server refuses

| Request | Answer |
|---------|--------|
| `Host` is not `127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>` | 403 |
| Any `Origin` header (browsers always send one) | 403 |
| Missing or wrong bearer token | 401 with `WWW-Authenticate: Bearer`, no detail |
| Not `POST`, for example `GET` or `DELETE` | 405 |
| A path other than `/mcp` | 404 |
| `Content-Type` is not `application/json` | 415 |
| `Accept` does not list `application/json` and `text/event-stream` | 406 |
| Body over 1 MiB | 413 |
| More than 8 requests at once | 503 |

After 10 failed tokens in a minute, each further failure waits 1 second. The server is stateless:
there are no sessions.

### Limits

It is tested with the rmcp HTTP client; it is not yet verified against each client (Claude Code,
VS Code, Cursor). Not done: remote or LAN agents, TLS, OAuth, and a separate identity for each
agent.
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
  Windows user can open it, remote machines are refused, and over stdio and the pipe there is no
  network port. (With the HTTP switch on there is a loopback port; see [HTTP (optional)](#http-optional).)
  The pipe exists only while **Allow AI agents** is on; turning it off closes the pipe and every
  connection at once, and an idle connection is closed after 5 minutes.
- Before it sends anything, `peeper-mcp.exe` checks that the pipe belongs to the `peeper.exe` in
  its own folder. Another program on that pipe is refused.
- If Peeper is not running, or **Allow AI agents** is off, the tools answer "Peeper is not
  running, or its AI agent access is off. Start Peeper and turn on Settings > MCP > "Allow AI
  agents (MCP)", then try again."
- Anything an agent reads goes to the AI app you connected, and from there to its provider. Camera
  pictures and alarm pictures included. Switch **Allow AI agents** off when you do not want that.

## Troubleshooting

- **"Peeper is not running, or its AI agent access is off"**: start Peeper and turn on **Allow AI
  agents (MCP)**. The server reconnects by itself.
- **"AI agent access is off. In Peeper, open Settings > MCP and turn on "Allow AI agents
  (MCP)"."** (Peeper switched it off while the AI app was connected): turn the switch back on.
- **"This tool changes something and control is off. ..."**: turn on **Let AI agents control
  Peeper** in **Settings > MCP**.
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

- **"Connection refused" over HTTP**: Peeper is closed, or the HTTP switch is off. Start Peeper and
  turn on **Allow AI apps to connect over HTTP**. (Over stdio, the message says Peeper is not
  running instead.)
- **401 over HTTP**: the token is wrong, or it was regenerated. Copy the current token from the
  panel and update your AI app.
- **403 over HTTP**: the Host or Origin was refused. Use the URL exactly as the panel shows it, not
  a hostname. A browser cannot call it.
- **Port busy**: choose another port with **Choose another port** in the panel, then update the URL
  in your AI apps.

Design notes: [ADR-0038](adr/0038-mcp.md), [ADR-0047](adr/0047-mcp-http-transport.md).
