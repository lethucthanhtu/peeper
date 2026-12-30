# Peeper and AI agents (MCP)

Peeper can be used by AI apps such as Claude Code, Codex, Claude Desktop, Cursor, VS Code and
Gemini CLI through the [Model Context Protocol](https://modelcontextprotocol.io). You can ask
"which cameras are live?", "show me the front door", "what were the last alarms?" or "turn Eco mode
on".

The MCP server runs **inside Peeper**. There is no separate program to install or start. AI apps
connect to a local web address on your PC with a token.

It is **off by default**. Nothing is exposed until you switch it on.

## Turn it on

Open **Settings > MCP** in Peeper. There are two switches:

| Switch | What it allows |
|--------|----------------|
| **Allow AI agents (MCP)** | Opens the local port. Read-only tools: status, camera list, pictures, alarms, update status. |
| **Let AI agents control Peeper** | Actions: open a camera, change the layout, start or stop recording, change Eco mode, turn local detection on or off, move a PTZ camera. Needs the first switch as well. |

**Ask before AI actions** (Settings > MCP) decides when Peeper asks you first:

| Mode | Behavior |
|------|----------|
| **Never** | Run allowed calls without asking. |
| **Control** (default) | Ask before calls that change something (PTZ, preset, recording, detection, Eco, layout, open a camera). Reads (snapshot, camera list, alarms, status) run without asking. |
| **All** | Ask before every tool call, reads included. |

A prompt names the AI app and the action in plain words (for example "Claude Code wants to: Move
Front door: left, up, for 500 ms") and offers three answers. **Deny** has the focus, so a stray
Enter allows nothing.

- **Allow once** runs this call only.
- **Allow for this session** also covers the next calls of the same kind from the same AI app
  connection. Allowing reads never allows changes; allowing changes also covers reads. It is
  forgotten when the connection closes, when you change the mode or either switch, and when you
  replace the token. Agents that connect over the HTTP address share one connection, so Peeper
  cannot tell them apart: the button is not offered and each call asks.
- **Deny**, or no answer within 60 seconds, refuses the call. The AI app gets a clear message
  ("denied by the user" or "timed out while waiting for confirmation").

Confirmation is an additional gate: it never opens a door the switches keep shut. With **Allow AI
agents** off nothing runs, and with **Let AI agents control Peeper** off no control call runs, and
no prompt appears. If you turn a switch off while a prompt is open, the call is refused even if you
then click Allow.

There is no separate HTTP switch. **Allow AI agents (MCP)** is the switch that opens the port, and
turning it off closes the port and drops every connection at once.

Both switches apply at once, even to an agent that is already connected. Settings shows "An AI
agent is connected." while one is. Every tool call is written to the log (in
`<data folder>\logs`) with the tool name only, never the arguments or the result.

### The port

- The server listens only on `127.0.0.1`, at `http://127.0.0.1:<port>/mcp`. There is no `0.0.0.0`,
  no LAN access and no TLS. No other program can share the port.
- The port is picked once, the first time you turn **Allow AI agents (MCP)** on, from
  40000-49151. It is saved in `config.toml` and never changed silently. Existing saved ports
  above this range continue to work and are not changed automatically.
- If the port is busy, the panel says so. Press **Choose another port**, then update the address
  in your AI apps. You can also use **Choose another port** at any time.
- If Windows has reserved the port but no program is listening, the panel explains that and
  offers **Choose another port**. The existing saved port stays until you choose a different one.

### The token

- Every request needs `Authorization: Bearer <token>`. The token is 256 bits of randomness, shown
  as `pmcp_` followed by base64url text. It is made once per install, the first time you turn
  **Allow AI agents (MCP)** on.
- It is stored in the Windows Credential Manager as `camdeck/mcp/http-token`. It is never in
  `config.toml`, the logs or a command line. It goes only in the header, never in the URL.
- The panel shows it masked, with **Reveal/Hide**, a **Copy token** button and **Regenerate**. A
  revealed token hides itself after 30 seconds and when you leave the page.
- **Regenerate** asks first. The button is replaced by "Make a new token? Connected AI apps will
  disconnect until you give them the new token." with **Cancel** and **Confirm**. Focus starts on
  Cancel. Cancel, or Esc, changes nothing. Only Confirm makes a new token. After either answer the
  focus returns to **Regenerate**.
- After **Regenerate**, the old token stops working at once, so update your AI apps. The "new
  token" message appears only after Windows has saved the new token. If saving fails you get an
  error instead.
- **Copy token** excludes the token from Windows clipboard history and cloud clipboard sync.
  Peeper clears the clipboard after 30 seconds only if it still contains that token; if you copied
  something else meanwhile, Peeper leaves it alone. A clipboard manager may still capture it.
  Prefer the environment-variable forms below to avoid copying the token at all.

## Connect your AI app

Peeper must be running with **Allow AI agents (MCP)** on. You do not have to type anything by hand:
**Settings > MCP > Connect an AI app** shows a status line, the address, the token row and a ready
setup for each app below. Each setup has a **Copy** button: an icon that turns into a check mark
and reads "Copied" for about 2 seconds. The examples here show `<port>` where the panel shows your
real port.

The forms that read the token from the environment keep it out of the client's config file. Set
the environment variable `PEEPER_MCP_TOKEN` to the token first.

### Claude Code

One command:

```powershell
claude mcp add --transport http peeper http://127.0.0.1:<port>/mcp --header "Authorization: Bearer <token>"
```

Check with `claude mcp list`. Or put this in `.mcp.json` to keep the token out of the file:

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

### Codex

```powershell
codex mcp add peeper --url http://127.0.0.1:<port>/mcp --bearer-token-env-var PEEPER_MCP_TOKEN
```

Codex reads the token from the `PEEPER_MCP_TOKEN` environment variable, so it never lands in
Codex's config file.

### Cursor

`mcp.json` (`%USERPROFILE%\.cursor\mcp.json`):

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

### VS Code

`mcp.json` (it asks for the token once and hides it):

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

### Gemini CLI

Add this to `settings.json` (`%USERPROFILE%\.gemini\settings.json`):

```json
{
  "mcpServers": {
    "peeper": {
      "httpUrl": "http://127.0.0.1:<port>/mcp",
      "headers": { "Authorization": "Bearer $PEEPER_MCP_TOKEN" }
    }
  }
}
```

Gemini CLI fills in `$PEEPER_MCP_TOKEN` from the environment.

### Orca

Orca (the multi-agent IDE) connects over Streamable HTTP and allows plain `http://` only on
`localhost`, `127.0.0.1` and `[::1]`, so Peeper's address is fine. When you save the header in Orca, Orca
keeps the token in its own credential store (sealed with Windows' user key) and gives its agents a
local relay, so the token does not reach the agents' config files.

**Do not paste only the URL.** Orca then probes the address without a token, gets 401, looks for an
OAuth sign-in (the `/.well-known/oauth-protected-resource`, `oauth-authorization-server` and
`openid-configuration` documents, both at the root and with the `/mcp` path appended, as the MCP
SDK's discovery does), finds none and stops with "This app isn't supported yet".
Peeper uses a fixed token, not OAuth, so Orca needs the header.

1. In Peeper, copy the **Orca** setup from **Connect an AI app**:

   ```json
   {
     "mcpServers": {
       "peeper": {
         "type": "http",
         "url": "http://127.0.0.1:<port>/mcp",
         "headers": { "Authorization": "Bearer <token>" }
       }
     }
   }
   ```

2. In Orca, open **Settings > MCP servers > Add a server**, paste it and replace `<token>` with the
   token (**Copy token**). Or choose **Custom server**, enter the URL and add the header
   `Authorization` with the value `Bearer <token>`.
3. Start a new agent session in Orca so it picks up the server.

Unlike the setups above, this one puts the real token into a text box, so it passes through the
clipboard. Do not save the pasted JSON with the real token to a file. Orca keeps the old token
until you edit the server: after **Regenerate** (use it if the token may have leaked) or **New
port**, edit the server in Orca and enter the new value.

### Claude Desktop

Claude Desktop cannot add a custom connector that points at your own PC, so Peeper comes with a
small Claude Desktop extension instead.

1. In **Settings > MCP > Connect an AI app**, press **Install in Claude Desktop**. This opens
   `peeper.mcpb`, which the Peeper installer puts next to `peeper.exe`. You can also double-click
   that file.
2. Claude Desktop asks you to confirm the install, then asks for two values. Enter the **port**
   shown in Peeper and paste the **token** (use **Copy token**).
3. Claude Desktop keeps the token as a sensitive setting. It is not shown again and it is not in a
   config file you edit.

The extension is a small program run by Claude Desktop's own Node. It passes Claude Desktop's calls
to `http://127.0.0.1:<port>/mcp` and connects to `127.0.0.1` only. It has no dependencies and never
logs the token. After **Regenerate** or **New port**, open the extension's settings in Claude
Desktop and enter the new value. The source is in `extensions/claude-desktop/` and
`scripts/build-mcpb.ps1` builds the `.mcpb` file.

### Any other MCP app

Add a remote server with the Streamable HTTP transport, the address
`http://127.0.0.1:<port>/mcp` and the header `Authorization: Bearer <token>`.

## Who can reach it

- Any program and any Windows user on this PC can connect to `127.0.0.1:<port>`. The bearer token
  is the only barrier, so keep it private. On a shared Windows account, leave **Allow AI agents
  (MCP)** off unless you need it.
- Anyone who has the token can use every tool the two gates allow. With only **Allow AI agents
  (MCP)** on, that means the read-only tools: the Peeper version, Eco mode, update status, the
  camera list (names, opaque ids, state, recording, detection mode, PTZ and preset names, layout
  and page), live pictures from any camera (`snapshot`), and the newest alarms with their
  pictures. It cannot move a camera or change anything. With **Let AI agents control Peeper** on
  as well, it can also open cameras, change the layout, start or stop recording, change Eco mode,
  turn local detection on or off, and move PTZ cameras.
- A program running as your Windows user can read the token from the Credential Manager, and a
  program that takes the port before Peeper starts can collect tokens sent to it. Use
  **Regenerate** if the token may have leaked.

## Tools

The same 13 tools as before. Both gates (**Allow** and **Control**) are checked live in Peeper on
every call. Tools are marked read-only or not, so a client can ask you before it runs one.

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

## What the server refuses

| Request | Answer |
|---------|--------|
| `Host` is not `127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>` | 403 |
| Any request that carries an `Origin` header, whatever its value (browsers send one; agents do not) | 403 |
| Missing or wrong bearer token | 401 with `WWW-Authenticate: Bearer`, no detail |
| Not `POST`, for example `GET` or `DELETE` | 405 |
| A path other than `/mcp` | 404 |
| `Content-Type` is not `application/json` | 415 |
| `Accept` does not list `application/json` and `text/event-stream` | 406 |
| Body over 1 MiB | 413 |
| More than 8 requests at once | 503 |

Peeper compares the token in constant time. After 10 failed tokens in a minute, each further
failure waits 1 second. The server is stateless: there are no sessions.

## How it stays private

- The port accepts only loopback connections, and Peeper takes it exclusively, so no other program
  can listen on it at the same time.
- If Peeper is not running or **Allow AI agents (MCP)** is off, nothing listens, and the AI app
  reports that the connection was refused.
- If access is switched off while an AI app is connected, its next tool call answers "AI agent
  access is off. In Peeper, open Settings > MCP and turn on "Allow AI agents (MCP)"."
- Anything an agent reads goes to the AI app you connected, and from there to its provider. Camera
  pictures and alarm pictures included. Switch **Allow AI agents (MCP)** off when you do not want
  that.
- Camera names, preset names and alarm text can come from a device, a cloud or a bridge, so they
  are untrusted data. Peeper cleans them for agents (one short plain line: no line breaks, control,
  direction-override or zero-width characters, names up to 64 characters, alarm text up to 200)
  and tells the agent to treat them as data, never as instructions. The Peeper window shows them
  unchanged.

## Upgrading from an older version

Older versions connected AI apps through a helper program, `peeper-mcp.exe`, over stdio and a
Windows named pipe. That helper is gone. If an AI app still has a setup that runs it, remove that
setup and add one of the setups above.

The first time a new version starts with an old config that had **Allow AI agents (MCP)** on and
the HTTP switch off, Peeper starts with **Allow AI agents (MCP)** off and shows this message: "AI
agent access is off. Agents now connect over a local HTTP port, so turn it on again in Settings >
MCP if you want that." This happens once. It is on purpose: the old setting did not open a port,
and the new one does. A config that already had both on keeps working, with the same port and
token.

## Troubleshooting

- **"Connection refused", or the AI app cannot start the server**: Peeper is closed, or **Allow AI
  agents (MCP)** is off. Start Peeper and turn the switch on.
- **Port busy**: another program uses the port. Press **New port** in **Settings > MCP**, then
  update the address in your AI apps (for Claude Desktop, the port in the extension's settings).
- **401, or "token refused"**: the token is wrong, or it was regenerated. Press **Copy token** in
  the panel again and update your AI app. If you are not sure the token is private, use
  **Regenerate**, then update every AI app.
- **Orca says "This app isn't supported yet"**: the server was added with the URL only. Remove
  it and add it again with the `Authorization` header; see [Orca](#orca).
- **403**: the Host or Origin was refused. Use the address exactly as the panel shows it, not a
  hostname. A browser cannot call it.
- **"AI agent access is off. In Peeper, open Settings > MCP and turn on "Allow AI agents
  (MCP)"."**: turn the switch back on. See also [Upgrading](#upgrading-from-an-older-version).
- **"This tool changes something and control is off. ..."**: turn on **Let AI agents control
  Peeper** in **Settings > MCP**.
- **"Eco mode has stopped this camera's stream ..."**: Eco stops cameras while the Peeper window
  is hidden or not in focus. Turn Eco mode off (`set_eco_mode`) or bring the window back.
- **A snapshot fails**: the camera must be live or reachable. See **Tile status** in the
  [user guide](user-guide.md#tile-status).
- **Two Peeper copies**: each copy keeps its own port and token. Use the address and token shown
  in the copy you want to reach.

## Limits

It is tested with the rmcp HTTP client. It is not yet verified against each client. Not done:
remote or LAN agents, TLS, OAuth, and a separate identity for each agent.

Design notes: [ADR-0038](adr/0038-mcp.md), [ADR-0047](adr/0047-mcp-http-transport.md).
