# ADR-0047: MCP over Streamable HTTP (loopback, opt-in) next to stdio

- Status: Accepted (owner, 2026-12-06); Phase 3 pending
- Date: 2026-12-06
- Relates to: ADR-0038 (MCP over stdio and a named pipe), ADR-0045 (Web UI sidecar), ADR-0012
  (no TLS in `camdeck-app`), ADR-0007 (secrets in Credential Manager), ADR-0010 (supervision)

## Context

Today an AI app starts `peeper-mcp.exe` as a child process and talks MCP over stdin and stdout.
`peeper-mcp` holds no state and relays every call over the same-user named pipe
`\\.\pipe\peeper-mcp-<hash>` to the running `peeper.exe`, which applies the two switches
(Allow, Control) on every call (`docs/mcp.md`, ADR-0038). The owner asks whether an MCP HTTP
server hosted **inside `peeper.exe`** would be better, and what current best practice is.

Facts from this repo (checked in the worktree at 0.5.5):

- Tool code is transport-neutral. `peeper-mcp` exposes `PeeperMcp` (13 tools, six with
  `read_only_hint = true`), which calls `Link::call(Call)` over a `Connector` that returns a
  `Box<dyn Duplex>`. Only `src/peeper-mcp/src/main.rs` and `owner.rs` are stdio and pipe specific.
- The app side (`camdeck-app/src/mcp.rs`, `mcp_pipe.rs`) serves one JSON-lines connection per
  agent, at most 8 at once, 20 s call timeout, request line cap 1 MiB, reply cap 8 MiB, idle
  close after 5 min, gates read live. The listener exists only while Allow is on.
- `peeper-mcp` uses `rmcp` 3.12.1 with `server`, `macros`, `transport-io`, `schemars`: no HTTP
  and no TLS crate. `camdeck-app` has no HTTP-server code and no TLS crate (`check-deps.ps1`
  rule 4; ADR-0045 says the app must stay free of both).
- Measured once on this PC on 2026-12-06 with the installed binary: an idle `peeper-mcp.exe`
  (stdio, no request) uses 7.7 MB working set and 2.2 MB private bytes; the file is 3.7 MB.
  Each AI app (and each session of it) spawns its own copy.

## What the sources say (read 2026-12-06)

MCP spec and versions (modelcontextprotocol.io, "latest" = revision **2026-07-28**):

- Revisions are dated by the last breaking change. Streamable HTTP appeared in 2025-03-26 and
  replaced HTTP+SSE (2024-11-05, now Deprecated). The `MCP-Protocol-Version` header exists from
  2025-06-18. Revision 2026-07-28 made the protocol stateless: no `initialize` handshake, no
  `Mcp-Session-Id`, no standalone GET stream, no `Last-Event-ID` resume, new `server/discover`,
  and `Mcp-Method` / `Mcp-Name` request headers on each POST. A server that sees GET or DELETE
  answers 405. (Spec: Versioning, Changelog, Transports > Streamable HTTP.)
- Streamable HTTP security text: servers **MUST validate the `Origin` header** on all incoming
  connections to prevent DNS rebinding and answer 403 when it is present and invalid; servers
  running locally **SHOULD bind only to 127.0.0.1**; servers **SHOULD implement proper
  authentication for all connections**.
- stdio text: the client launches the server; the server exits when stdin closes; stdio
  implementations "SHOULD NOT follow" the authorization spec and "retrieve credentials from the
  environment" instead.
- Authorization spec: optional. HTTP transports "SHOULD" conform to it: the MCP server is an
  OAuth 2.1 resource server that MUST publish RFC 9728 Protected Resource Metadata and validate
  token audience (RFC 8707); clients use PKCE and Client ID Metadata Documents (or Dynamic Client
  Registration, deprecated); tokens only in the `Authorization` header, never in the query string;
  authorization-server endpoints MUST be HTTPS (redirect URIs may be localhost).
- Security Best Practices names "an insecure local server that's left running on localhost via
  DNS rebinding" as a local-server attack.

Clients, late 2026:

| Client | HTTP to a local URL | stdio | Source |
|---|---|---|---|
| Claude Code | Yes. `claude mcp add --transport http <name> <url> --header "Authorization: Bearer ..."`; HTTP is the recommended remote transport, SSE deprecated; `headers`, `headersHelper` and `${VAR}` expansion in `url`/`headers` | Yes | code.claude.com/docs/en/mcp |
| Claude Desktop | **Not through connectors.** Custom connectors are called from Anthropic's cloud and need a public HTTPS URL on port 443, so `127.0.0.1` is unreachable. Local servers in `claude_desktop_config.json` use `command` (stdio); I found no documentation of a `url` entry there | Yes, the only documented local path | support.claude.com custom connectors; modelcontextprotocol.io connect-local-servers |
| VS Code (Copilot) | Yes. `"type": "http"`, `url`, optional `headers`, `${NAME}` references | Yes | code.visualstudio.com MCP configuration reference |
| Cursor | **Unverified.** `cursor.com/docs/mcp` and `docs.cursor.com` redirected to `docs.grok.com` ("Grok Build"), whose page lists stdio, SSE and Streamable HTTP with `url` + `headers` in `mcp.json`. I could not read a first-party Cursor page | Yes (same page, and `docs/mcp.md` already documents it) | docs.grok.com/build/agents-window/mcp |

The SDK we already use, `rmcp` 3.12.1 (Apache-2.0), has the feature
`transport-streamable-http-server`: a Tower service, no TLS crate, serves 2026-07-28 statelessly
and older clients with sessions unless `legacy_session_mode` is turned off. Its safe defaults
help but have one trap: `allowed_hosts` defaults to loopback names (DNS rebinding protection is
on), but `allowed_origins` defaults to an **empty list, which disables Origin validation**; it
must be set, or `enforce_origin_validation()` called.

## Options

1. **Status quo**: stdio and pipe only.
2. **HTTP inside `peeper.exe`** (the owner's question): a tokio task on the app's runtime serving
   `/mcp` on 127.0.0.1 and calling the existing `answer()` path directly.
3. **HTTP in a supervised sidecar**: `peeper-mcp.exe --http` listens on 127.0.0.1 and relays over
   the existing pipe with the same `PeeperMcp` and `Link`; `peeper.exe` starts it only while the
   HTTP switch is on (Job Object, backoff, as in ADR-0010 and ADR-0045).
4. **`peeper-mcp.exe` as a thin stdio-to-HTTP shim**: the pipe goes away, the HTTP endpoint is the
   only way in.

### Weighing

| | 1 stdio | 2 in-process HTTP | 3 sidecar HTTP | 4 shim |
|---|---|---|---|---|
| Works with Claude Desktop (config file) | yes | no | no (stdio stays) | yes |
| Works with Claude Code, VS Code, maybe Cursor without an install path or env var in their config | no | yes | yes | no |
| Extra processes while in use | 1 per AI app session (about 2 MB private each) | 0 | 1 shared (about 8 MB working set, estimated from the stdio figure) | 1 per session |
| Relay hop | pipe | none | pipe | HTTP |
| New code in `peeper.exe` | none | HTTP server, auth, Host and Origin checks, new deps | settings, token, supervisor only | HTTP server |
| Memory-disclosure blast radius of an HTTP parser or logic bug | none | the process that holds camera passwords | the sidecar (it can only make the same calls an agent can) | the app |
| Needs a secret in the AI app's config | no (pipe DACL) | yes (token) | yes (token) | yes (token, in the stdio `env`) |
| Look-alike server threat | pipe owner check (ADR-0038) | port squatting | port squatting | port squatting |
| Needs ADR-0045 constraint relaxed | no | **yes** | no | yes |
| Portable to macOS and Linux without IPC code | no (named pipe, `GetNamedPipeServerProcessId`) | yes | needs a Unix socket in place of the pipe | no |

Reading of the table:

- **The relay hop is not a cost worth optimizing.** It is a local pipe carrying JSON lines for
  calls that take milliseconds to seconds (snapshots, PTZ). Saved processes are real but small:
  a few MB, and only when several AI apps run at once.
- **HTTP is not better than stdio for security, it is slightly worse.** The pipe has a same-user
  DACL, `reject_remote_clients`, no port, and the client checks who owns the pipe. A TCP port on
  loopback is reachable by every local process and every local user, by browsers (CSRF, DNS
  rebinding) and by any program that squats the port first. Authentication then becomes the only
  gate. HTTP does add one thing the pipe lacks: any same-user process can open the pipe, but only
  a holder of the token can call HTTP (a hostile same-user process can still read the token,
  which stays out of scope as in ADR-0038).
- **Stdio cannot be dropped**: Claude Desktop's documented local path is a spawned stdio server.
  So HTTP is a second path to build, test and document, not a replacement.
- **In-process hosting is the weakest placement.** It saves one process and one hop, and costs
  the isolation ADR-0045 chose for the web stack (parser and auth code next to camera
  passwords), the `camdeck-app` dependency rule, and a compile-time dependency on hyper or axum
  in the app. The sidecar costs one supervised process, but changes nothing in the app's trusted
  handlers or gates, so HTTP and stdio callers get identical policy by construction.
- **A shim (option 4) makes stdio worse**: Claude Desktop would need the bearer token in the
  `env` of its config file (the spec's stdio guidance), where today it needs no secret.

## Decision (proposed)

Add Streamable HTTP as an **extra, opt-in, loopback-only** transport. **Keep stdio and the pipe
as the default and as the only path for spawn-only clients.** Host HTTP in the existing
`peeper-mcp` binary (`--http`, option 3), not inside `peeper.exe`. Revisit in-process hosting
only if sidecar supervision proves to be a burden (see Revisit).

Details:

1. **Listener.** `127.0.0.1:<port>`, path `/mcp` only. Bind with an exclusive-address option so
   no other process can share the port. The port is chosen once at first enable (dynamic range
   49152-65535), saved in `config.toml [mcp] http_port`, shown in the panel, and never changed
   silently; if it is busy the panel says so and offers a new one. No `0.0.0.0`, no `::`, no LAN,
   no Tailscale, no TLS (ADR-0012 and ADR-0045's HTTPS rule are about non-loopback listeners).
2. **Switches.** A third switch in Settings > Advanced, **Allow AI apps to connect over HTTP**
   (default off, needs Allow). The Allow and Control gates stay the only policy; they are read
   live in the app, so they apply to HTTP callers exactly as to pipe callers. Turning HTTP or
   Allow off stops the sidecar and drops every connection. `peeper.exe` exit kills it (Job
   Object `KILL_ON_JOB_CLOSE`).
3. **Read-only policy.** No new per-tool permissions (ADR-0038 keeps two switches). Tool
   annotations (`read_only_hint`) are already published so clients can show their own approval
   prompts. Over HTTP there is no extra "control" flag: Control tools work only when the Control
   switch is on, which is off by default.
4. **Browser defences (all three, because the spec makes Origin a MUST).**
   - `Host` must be `127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>`; else 403.
   - `Origin`: set `allowed_origins` to an empty list **and** call `enforce_origin_validation()`,
     so any request that carries an `Origin` is refused with 403 (non-browser clients send none).
   - `Content-Type: application/json` and the spec's `Accept` are required (415/406 otherwise),
     the custom `Authorization` header forces a CORS preflight, and the server sends no
     `Access-Control-Allow-*`. GET and DELETE answer 405. Body cap 1 MiB; at most 8 requests in
     flight; the existing 20 s call timeout. Stateless mode (`legacy_session_mode(false)`,
     `json_response(true)`): no session table to exhaust.
5. **Authentication: one static bearer token, not OAuth, in v1.**
   - 256-bit random, from the OS CSPRNG, shown as `pmcp_` plus base64url (the prefix lets
     secret scanners find leaks). Generated once per install when HTTP is first enabled; stored
     in `SecretStore` (Credential Manager, ADR-0007) as `mcp/http-token`; never in `config.toml`,
     logs or the command line. `peeper.exe` passes it to the sidecar on stdin at spawn.
   - Sent only as `Authorization: Bearer <token>`, never in the URL (spec). Compared in constant
     time. Missing or wrong token: 401 with `WWW-Authenticate: Bearer`, no detail, failure count
     logged without any value, a 1 s delay after 10 failures in a minute.
   - The **Connect an AI app** panel (`ui/mcp_connect.rs`) gets an HTTP section: URL, token
     (masked, Reveal, Copy, **Regenerate**, which invalidates at once), and ready snippets: the
     `claude mcp add --transport http` command, the VS Code and Cursor `mcp.json` block, with a
     `${PEEPER_MCP_TOKEN}` variant so the token need not sit in the client's JSON. Docs and
     tests use placeholders only.
   - Why not OAuth now: the spec's flow needs an authorization server, PRM and AS metadata, PKCE
     and (CIMD or DCR) on a listener with no TLS and no accounts; that is a large security
     surface to protect a loopback port that a static secret protects as well, for one user.
     Authorization is optional in the spec and the clients above accept a configured header.
     The static token is outside the OAuth profile; a client that insists on OAuth discovery
     will not work (none of those listed does so when headers are configured, to be confirmed
     in the Phase 1 client test).
6. **Lifecycle.** The sidecar lives only while Peeper runs and both switches are on. When Peeper
   is closed the port is closed and clients see "connection refused" instead of the friendly
   "Peeper is not running" text of stdio. Peeper's tray mode (`tray.rs`) keeps it running in the
   background, which softens this; Claude Code reconnects dropped HTTP servers by itself
   (documented; its exact behavior for a server that is down at startup is not verified).
7. **Dependencies.** `peeper-mcp` adds the `transport-streamable-http-server` feature of `rmcp`
   plus a small server loop (axum, or hyper with hyper-util). No TLS crate, so `deny.toml` and
   `check-deps.ps1` stay as they are. `camdeck-app` gains nothing. `peeper-mcp` keeps its own
   cargo invocation so features never unify into `peeper.exe`. Expect the binary to grow by a few
   MB (not measured).

## Consequences

- Good: Claude Code, VS Code and (to be verified) Cursor can use Peeper with a URL and a token,
  with no install path, no `CAMDECK_HOME` in their config, and one shared server process.
- Good: no change to the app's trusted code; both transports share handlers, gates, limits and
  logging, so a policy change cannot diverge between them.
- Good: a path to macOS and Linux that does not depend on Windows named pipes for the AI side
  (the sidecar still needs a local link to the app; see `docs/research/desktop-macos-linux.md`).
- Bad: a new always-listening (while enabled) loopback port. **Any local user or process on this
  PC can reach 127.0.0.1, so the bearer token is the only barrier.** Unlike the stdio pipe there is
  no per-user ACL. A holder of the token can call every tool the gates allow: with only Allow on,
  the read-only tools (app and update status, Eco mode, the camera list with names, opaque ids,
  state, PTZ and preset names, live `snapshot` pictures of any camera, recent alarms with
  pictures); with Control on as well, also open cameras, layout, recording, Eco, detection and PTZ.
  A program that grabs the port before Peeper starts can
  capture the token sent by an AI app. This is why it is opt-in and off by default, why the
  panel warns against enabling it on shared Windows accounts, and why stdio stays the default.
- Bad: a second transport to test and document; one more secret (the token) that lives in the AI
  app's config files.
- Bad: on a closed Peeper the HTTP client error is less friendly than the stdio message.
- Not done: remote or LAN agents, TLS, OAuth, per-agent identity, per-tool permissions, MCP
  resources or prompts. Each needs its own decision.

## Revisit

- Move the listener into `peeper.exe` (option 2, amending ADR-0045's constraint) if the sidecar's
  supervision causes real problems, or if the macOS/Linux port wants no local IPC at all.
- Add OAuth (PRM, CIMD, PKCE) only if a client that matters requires it, and only together with a
  decision on TLS.
- Drop stdio only if Claude Desktop (or its successor) documents a local `url` entry.

## Phased plan

| Phase | Work | Size |
|---|---|---|
| 0 | Owner decides. Nothing ships; stdio stays as documented. | - |
| 1 | `peeper-mcp --http`: rmcp HTTP service over the existing `Link`; Host, Origin, content-type, size and auth checks; token in `SecretStore`; stdin hand-over; exclusive bind. Tests: unit for each check (wrong Host, `Origin: https://evil.example`, no token, wrong token, `text/plain`, GET, oversize body, token not in logs) and an integration test with an `rmcp` HTTP client against a fake app on a test pipe, like `tests/protocol.rs` | M, about 4-6 person-days |
| 2 | App side: `[mcp] http` and `http_port` config, third switch, supervisor (reuse the ADR-0045 `web_host` pattern when it exists), kill-on-close, Regenerate, panel section with snippets, i18n, `docs/mcp.md` | M, about 3-4 person-days |
| 3 | Client matrix on real clients (Claude Code, VS Code, Cursor, Claude Desktop expected stdio-only); firewall prompt check; RAM with 1 and 3 clients against 3 stdio copies; mark this ADR accepted or amend it | S, about 1-2 person-days |
| 4 | Only on demand: OAuth resource-server mode, or in-process hosting (see Revisit) | L |

## Sources (all read 2026-12-06)

- MCP specification 2026-07-28: Versioning, Changelog, Basic > Transports, Streamable HTTP, stdio,
  Authorization and its Security Considerations; Security Best Practices (modelcontextprotocol.io).
- Claude Code MCP docs (code.claude.com/docs/en/mcp); Claude custom connectors network
  requirements (support.claude.com); "Connect to local MCP servers" (modelcontextprotocol.io).
- VS Code MCP configuration reference (code.visualstudio.com); the Cursor-named page that
  redirected to docs.grok.com.
- `rmcp` 3.12.1 README and `streamable_http_server/tower.rs` (crates.io, published 2026-12-02);
  this repo: `docs/mcp.md`, ADR-0038, ADR-0045, `src/peeper-mcp`, `src/camdeck-app/src/mcp*.rs`.

## Summary for the owner (5 lines)

1. An HTTP server inside Peeper itself is not worth it: it saves about one small process (a few MB) and a local hop, but puts web-server code next to your camera passwords.
2. The current stdio helper must stay: Claude Desktop can only start a local program, it cannot reach a local web address.
3. Proposed: add an optional, off-by-default local web address (127.0.0.1 only) for Claude Code, VS Code and maybe Cursor, run by the same small helper program, protected by a secret token shown in Peeper's connect panel.
4. Risk you accept by switching it on: other programs or users on the same PC can reach that port, and only the token stops them, so keep it off on shared computers.
5. Cost is about 8-12 person-days in three phases; nothing changes until you say yes.
