# ADR-0047: MCP over Streamable HTTP (loopback, opt-in) next to stdio

> **Port range and reserved-port diagnosis are superseded by
> [ADR-0092](0092-mcp-port-range-and-reserved-ports.md).**

- Status: Accepted (owner, 2026-12-06). Amended 2026-12-06: the addendum's option 2 is chosen, so
  Peeper serves HTTP in-process and `peeper-mcp.exe` and stdio are gone (see Step 0 below).
  Amended 2026-12-07: Orca client (see the last section)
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
   no other process can share the port. The port is chosen once at first enable, saved in
   `config.toml [mcp] http_port`, shown in the panel, and never changed silently; if it is busy
   the panel says so and offers a new one. No `0.0.0.0`, no `::`, no LAN,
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

## Addendum (2026-12-06): dropping the stdio/exe path

- Status of this addendum: Proposed. It changes nothing above until the owner answers the one scope
  question in "Recommendation". Written the same day as the ADR, after the owner reported that MCP
  over HTTP works well and asked to remove `peeper-mcp.exe`.
- If accepted, it supersedes part of the Decision (host HTTP in the `peeper-mcp` sidecar, option 3
  of this ADR) and amends ADR-0045's rule against an HTTP server inside `peeper.exe`, for this one
  plain-HTTP loopback endpoint only. It also meets this ADR's own Revisit trigger for moving the
  listener into `peeper.exe`. The other Revisit trigger, "Drop stdio only if Claude Desktop (or its
  successor) documents a local `url` entry", is **not** met (see the matrix).
- Terms used below: "option 1/2/3" in this addendum are the new options in "Options", not the four
  numbered options earlier in this ADR.

### What the repo does today (read in this worktree, 0.5.9)

- `src/peeper-mcp` is a library plus one binary. The library holds the 13 tools (`PeeperMcp`), the
  pipe `Link` and the whole HTTP front (`http.rs`, 459 lines: Host, Origin, token, content type,
  limits). The binary adds `main.rs` (stdio or `--http`, exit codes 2 and 3), `owner.rs` (checks
  that the pipe server is the `peeper.exe` next to it) and `bind.rs` (exclusive loopback bind, the
  unsafe code).
- `peeper.exe` starts `peeper-mcp.exe --http --port <n> --pipe <name>` through `JobSpawner`
  (`camdeck-app/src/app.rs`, `mcp_http.rs`, 793 lines). The Job Object kills it with Peeper, caps
  it at 128 MiB, ends it on an unhandled exception, and the supervisor restarts it with backoff
  (5 crashes in 10 minutes stop it). The token goes in on stdin.
- The app side is unchanged by the transport: `mcp::connection(io, ctx)` is generic over any
  `AsyncRead + AsyncWrite`, so it can serve a named pipe, or an in-memory `tokio::io::duplex`.
  Gates are read live there.
- Shipped by: `installer/peeper.wxs` (component `PeeperMcpExeComponent`, plus an `Exclude` line),
  `scripts/installer.ps1`, `scripts/installer-smoke.ps1`, `scripts/package.ps1`,
  `scripts/check.ps1`. No file under `.github/` names it; the workflows call those scripts. The
  MSI has `MajorUpgrade`, so a file dropped from a new package disappears on upgrade.
- Sizes on this PC today (installed copy): `peeper-mcp.exe` 5.4 MB (3.7 MB before `--http`),
  `peeper.exe` 45.1 MB. RAM of the HTTP sidecar is **not measured**; the 7.7 MB working set and
  2.2 MB private bytes measured earlier in this ADR are for an idle stdio copy.
- `check-deps.ps1` rule 4 bans TLS crates from `camdeck-app`, nothing more. ADR-0045 says a rule
  also bans `axum`, `hyper` and `rustls`; the script does not do that for `hyper` or `axum`.
  `camdeck-app/Cargo.toml` has no HTTP crate today.
- `Cargo.toml` has no `panic = "abort"` and no release profile section, so release builds unwind.

### Client support (read 2026-12-06)

The web search tool returned no results for two queries, so every page below was fetched
directly. "Docs" means I read the page; "local help" means I ran only `--help` of the installed
CLI (Claude Code 2.1.337, Codex CLI 0.142.5). I did not connect any real client to a Peeper
server and I did not touch any user configuration.

| Client | Plain `http://127.0.0.1:<port>/mcp` | Bearer header | Token kept out of the config file | Spawns stdio | Evidence |
|---|---|---|---|---|---|
| Claude Code | Yes: `claude mcp add --transport http <name> <url>`; JSON `"type": "http"` (alias `streamable-http`); an entry with `url` but no `type` is skipped as an error | Yes: `--header "Authorization: Bearer ..."`, `headers`, `headersHelper` | `${VAR}` in `url` and `headers`. Variables that look like credentials (`ANTHROPIC_*`, `AWS_*`, `NPM_TOKEN`, `HTTPS_PROXY`, "other credentials your environment carries") read as empty in remote headers; `PEEPER_MCP_TOKEN` is not named, but the list is open, so test it | Yes | Docs, local help |
| Codex CLI | `url` under `[mcp_servers.<name>]`; docs show only `https` examples and do not say plain `http` on loopback is allowed or refused | Yes: `bearer_token_env_var`, `http_headers`, `env_http_headers`, `http_headers_helper` | Yes: environment variable | Yes | Docs; local help shows `codex mcp add <name> --url <URL> --bearer-token-env-var <VAR>` |
| VS Code (Copilot) | Yes: `"type": "http"`, `url` | Yes: `headers` | `${NAME}` or `${env:NAME}`; `${input:...}` prompts are editor-managed only and the Copilot harness does not forward them into an HTTP header | Yes | Docs |
| Cursor | **Unverified.** `cursor.com/docs/context/mcp` answers 308 to `docs.grok.com/build/agents-window/mcp`, titled "SpaceXSI Docs" and about "Grok Build". It lists stdio, SSE and Streamable HTTP with `url` + `headers` (example `http://localhost:3000/mcp`) and `${env:NAME}`. That is not a Cursor page | same page | same page | same page | Redirect page only |
| Gemini CLI | Yes: `httpUrl` (Streamable HTTP; `url` means SSE). Its example is `http://localhost:3000/mcp` with `Authorization: Bearer ...` | Yes: `headers` | I found no statement that `headers` expand variables (only `env` values do), so the token probably sits in `settings.json` | Yes | Docs (repo file, `main` branch) |
| Claude Desktop, `claude_desktop_config.json` | **No documented way.** The local-servers guide shows only `mcpServers` entries with `command` and `args`; I found no `url` entry on any Anthropic page | n/a | n/a | Yes, the only documented local path | Docs. Absence of text is not proof; the app itself was not checked |
| Claude Desktop, custom connector | **No.** Claude connects "from Anthropic's cloud infrastructure, rather than from your local device", the URL must be reachable from the public internet, on port 443 only ("Claude can't connect to a URL that specifies another port"); this applies to Desktop too | n/a | n/a | n/a | Docs |
| Claude Desktop via `mcp-remote` | Works around the gap: a third-party npm package run by `npx` as a stdio server that forwards to a URL. Its README says the destination "must be HTTPS, or HTTP on loopback", supports `--header` and `--header-file`, and warns of an `npx` argument-escaping bug on Windows. Needs Node on the PC | Yes | `--header-file` keeps the token out of the process list; the file still holds it | it is stdio | README on `main`; not run |

Other findings:

- Claude Desktop extensions (`.mcpb`) are the other local route. The manifest I read lists server
  types `node`, `python` and `binary`, all spawned locally; I found no remote-URL type. An
  extension is therefore not a way to avoid shipping a program.
- The spec text still points the same way as the ADR's first sections: Streamable HTTP servers
  "MUST validate the Origin header" and answer 403, "SHOULD bind only to localhost (127.0.0.1)", and
  "SHOULD implement proper authentication for all connections". Authorization is optional; stdio
  servers should take credentials from the environment. The Security Best Practices page has a
  "Local MCP Server Compromise" section about local servers. Spec revision read: 2026-07-28.
  Our server already does all three of Origin, loopback bind and token.
- Net result: **Claude Code, Codex CLI, VS Code and Gemini CLI can use an HTTP URL plus a bearer
  token; Cursor probably can, unverified; Claude Desktop cannot without third-party `mcp-remote`
  and Node.** Only Claude Desktop needs a local program.

### Options

1. **Keep the helper, drop only stdio.** `peeper-mcp.exe` serves HTTP only. Removes the stdio path
   but not the program, so it does not meet the owner's goal and it breaks Claude Desktop.
2. **Move the HTTP server into `peeper.exe` and delete the program.** The listener runs as a task
   on the app's runtime, reusing the library's `http.rs` and `PeeperMcp`, over an in-memory duplex
   into `mcp::connection`. The pipe can then go too.
3. **Keep both** (what 0.5.9 ships): sidecar HTTP plus stdio.

| | 1 helper, HTTP only | 2 in-process, delete exe | 3 keep both |
|---|---|---|---|
| Claude Desktop | no (needs `mcp-remote`) | no (needs `mcp-remote`) | yes, stdio |
| `peeper-mcp.exe` in the MSI | yes | no | yes |
| Extra processes | 1 sidecar | 0 | 1 sidecar, plus 1 per stdio session |
| Crash and abuse isolation | strong: Job Object, 128 MiB cap, restart | weaker: see below | strong for HTTP |
| Listening surface | TCP port, pipe, program | TCP port only (after the pipe goes) | TCP port, pipe, program |
| HTTP parser next to camera passwords | no | yes | no |
| Who can reach the port | any local user | any local user | any local user (HTTP); same user only (stdio pipe) |
| Windows-only code kept | pipe, owner check, job spawner, unsafe bind | one unsafe bind | all of it |
| Code deleted | stdio branch only | supervisor (793 lines), `main.rs`, `owner.rs`, `mcp_pipe.rs` (277), 2 test files, MSI component | none |
| macOS and Linux port | needs a Unix socket for the hop | no local IPC needed | needs a Unix socket |
| Friendly "Peeper is not running" text | lost for HTTP | lost | kept for stdio only |
| Cost (estimate, not measured) | S, 1-2 days | M, 3-5 days | 0 |

How option 2 weakens isolation, precisely:

- A panic inside a task spawned with `tokio::spawn` is caught by tokio (the join handle returns an
  error); it does not stop the app. Abort-class faults do: stack overflow, out-of-memory, a crash in
  a dependency, a bug that wedges a lock the UI thread also takes. A helper process contains those;
  `peeper.exe` (which records video) does not.
- The 128 MiB Job cap disappears. The bound becomes the limits in `http.rs`: 1 MiB body, 8 requests
  in flight, 32 connections, 10 s for headers, 60 s per request. A rough upper bound for the
  in-flight buffers is 8 x (1 MiB + 8 MiB reply cap) = 72 MiB. This is arithmetic, not a
  measurement.
- What does **not** change: the listener adds no tools, and the Allow and Control gates still run in
  the app per call. A holder of the token can do exactly the same through the sidecar and through
  the in-process listener. So the isolation benefit of the sidecar is against crashes and memory,
  not against a larger set of reachable actions.
- RAM and disk: option 2 saves the 5.4 MB program and one process (about 8 MB working set, from
  the stdio figure); peeper.exe grows by the HTTP and rmcp code (not measured).

### Recommendation

1. **Option 2, staged, but only after the owner accepts that Claude Desktop will need `mcp-remote`
   (third-party, needs Node) or will not be supported.** That is a product-scope decision, so it
   is the owner's, not an agent's. Until the owner answers, option 3 stays as shipped.
2. **Not option 1:** it keeps the program and removes the only path Claude Desktop has.
3. Why 2 over 3: one transport instead of two, about a thousand lines of Windows-only supervision
   and IPC removed, one installer component fewer, no port-busy exit codes or stdin hand-over, and a
   portable design. The price is real and stated above: HTTP faults can now reach the recording app,
   so the listener ships with its own bounded runtime and a panic test (see Tests).

If the owner says Claude Desktop must keep working with no extra install, the answer is option 3,
and stdio stays.

### Implementation plan (option 2)

Step 0, decision gate. Owner answers the Claude Desktop question; record the answer here. No code
before it. Any release or tag needs the owner's own approval (AGENTS.md).

**Step 0 answer (owner, 2026-12-06).** Option 2. The MCP server runs inside `peeper.exe` over
Streamable HTTP on `127.0.0.1`, with the bearer token from Settings; there is no helper binary.
Claude Desktop is supported, but not through `mcp-remote`: Peeper ships its own Claude Desktop
extension (`peeper.mcpb`, source in `extensions/claude-desktop/`). It is an MCPB bundle whose server
is a small dependency-free `node server/proxy.js` that relays stdio to the local URL. Claude Desktop
runs it with its built-in Node, asks for the port and the token in the install dialog, and keeps the
token as a sensitive value. Settings > MCP has an **Install in Claude Desktop** button that opens
the shipped file. Steps 1 to 3 below land in one release, as the owner wanted the removal at once.

Amendments to the plan below, as built:

- Step 2: there is no "older route" and no `mcp-remote` block. Settings shows HTTP blocks for
  Claude Code, Codex, Cursor and VS Code, and Gemini CLI, plus the Claude Desktop extension block.
  The stdio blocks are gone, and so is the stdio deprecation notice (there is no stdio left).
- Step 1, runtime: the listener runs on its own two-worker tokio runtime (`peeper-mcp-http`
  threads), not on the app's runtime, so a stuck request cannot starve camera tasks. A stop is
  synchronous: it cancels the server, waits up to two seconds for the listener to be dropped, and
  then the port can be bound again and connections that used the old token are gone.
- Step 3, config: `[mcp] http` stays in the file only for the migration and is written equal to
  `allow`. The single "Allow AI agents" switch starts and stops the listener.

Step 1, in-process listener, release A (the program still ships, stdio only):

- `src/peeper-mcp`: move `bind.rs` into the library (keep its `#[allow(unsafe_code)]`); the library
  keeps `http.rs`, `PeeperMcp`, `Link`. The binary loses `--http` and the `--port`, `--pipe` and
  token-on-stdin handling in `main.rs`.
- `src/camdeck-app/Cargo.toml`: depend on the `peeper-mcp` library. Check that no TLS crate enters
  the tree (rule 4 of `scripts/check-deps.ps1`).
- `src/camdeck-app/src/mcp_http.rs`: replace the process supervisor with an in-process host that
  keeps the same `sync(want)` and `status()` surface, so `app.rs` (`sync_mcp_gates`, `start_mcp`) and
  `state.mcp_http_status` barely change. It binds with the exclusive loopback bind, spawns
  `peeper_mcp::http::serve` on the app's runtime handle with a `CancellationToken`, and gives the
  `Link` a `Connector` that returns one end of a `tokio::io::duplex` whose other end goes to
  `mcp::connection`. Keep `new_token`, `ensure_token`, `stored_token`, `regenerate_token`,
  `random_port`, `HttpStatus`. `PortBusy` now comes from the bind error. Delete the exit-code
  constants, backoff, crash window, `JobSpawner` and `MEMORY_LIMIT_MB`.
- Run the listener on its own small runtime or a dedicated task group so that a stuck request cannot
  starve the app's other tasks; confirm the choice in review (not decided here).
- Config: no key changes in this step. `docs/mcp.md`, `CHANGELOG.md`.

Step 2, clients and docs, same release:

- `src/camdeck-app/src/ui/mcp_connect.rs`: HTTP becomes the first section. Add a Codex block
  (`codex mcp add peeper --url http://127.0.0.1:<port>/mcp --bearer-token-env-var PEEPER_MCP_TOKEN`,
  or the `config.toml` form) and a Gemini block (`httpUrl` + `headers`). Move the stdio blocks under
  "Claude Desktop (older route)". Add a `mcp-remote` block with `--header-file` and a plain note
  that it needs Node.
- `src/camdeck-app/src/i18n/en.rs` and `vi.rs` (the two strings that name `peeper-mcp`),
  `docs/mcp.md` (HTTP first, stdio marked deprecated, a Codex and a Gemini section, the
  `mcp-remote` route).
- stdio deprecation notice on stderr of `peeper-mcp.exe` (AI apps keep it in their server logs).

Step 3, removal, release B (or the same release if the owner wants it at once; the owner is the
only user today):

- Delete `src/peeper-mcp/src/main.rs`, `owner.rs`, `tests/http_process.rs`, `tests/http_job.rs`,
  the `[[bin]]` entry, the `transport-io` feature and the `camdeck-bridge` dev-dependency of the
  crate. Delete `src/camdeck-app/src/mcp_pipe.rs`, `mcp::serve` (the pipe loop) and the pipe-name
  helpers in `mcp.rs` and `camdeck-mcp-proto`.
- Installer: remove `PeeperMcpExeComponent` and its `Exclude` line from `installer/peeper.wxs`;
  remove the copy in `scripts/installer.ps1`, the build in `scripts/package.ps1` and
  `scripts/check.ps1`, and turn the `peeper-mcp.exe` entry of `scripts/installer-smoke.ps1` into an
  assertion that the file is absent after an upgrade from the previous MSI.
- Docs: `docs/testing.md`, `docs/research/desktop-macos-linux.md` (the Flatpak remark gets simpler),
  `docs/design/web-test-plan.md`, mark ADR-0038 superseded for transport, add a note to ADR-0045.
- Config migration, which must never open a port by surprise: the Allow switch now controls the
  listener and the separate HTTP switch goes away. A user with `allow = true` and `http = false`
  (a stdio user) gets Allow switched off once, with a notice that AI apps now connect by URL and
  token. Check that an old `config.toml` that still has `[mcp] http` loads (the existing test at
  `camdeck-config/src/model.rs` covers only the other direction).
- `scripts/check-deps.ps1`: keep rule 4 (no TLS crates in `camdeck-app`); add a rule that bans
  `axum` and the web stack from it, so the ADR-0045 text and the script agree again.

### Tests

- Keep as they are: `src/peeper-mcp/tests/http.rs` (the Host, Origin, token, content-type, method,
  size, log, delay and Control-gate tests with an `rmcp` client) and `tests/protocol.rs` (the tool
  contract). They test the library, not the program.
- Move to a library test: the busy port and "a wildcard neighbour cannot take its traffic" cases
  from `http_process.rs`.
- New in `camdeck-app`, crossing the real I/O boundary (loopback socket plus duplex into
  `mcp::connection`):
  - an `rmcp` HTTP client lists 13 tools and calls `app_status`;
  - a Control tool is refused over HTTP while Control is off, and works when it is on;
  - turning Allow off closes the listener and drops a connected client at once, and frees the port;
  - a busy port reports `PortBusy` and the app keeps running;
  - Regenerate makes the old token fail on the very next request;
  - a deliberately panicking request task leaves the app, the listener and other clients alive;
  - the token never appears in captured logs, including at debug level of `hyper` and `rmcp`.
- Installer smoke: after an upgrade from the previous MSI, `peeper-mcp.exe` is gone and `peeper.exe`
  starts.
- Not automatic, run by hand before release (Phase 3 of this ADR is still open): Claude Code, Codex
  CLI, VS Code and Gemini CLI each connect with a plain `http://127.0.0.1` URL and the header; Cursor
  is tested on a real Cursor install; Windows Defender Firewall shows no prompt; working set of
  `peeper.exe` idle, with 1 and with 3 clients, before and after.
- Gate: the full suite and `scripts/check-deps.ps1`; paste the summary line in the report.

### Security audit checklist for the HTTP surface

Tick each with a test or a stated evidence; unticked items block release.

1. **Bind.** `127.0.0.1` only, exclusive (`SO_EXCLUSIVEADDRUSE`), non-loopback addresses refused in
   code; the port is chosen once, saved and never changed silently; a busy port is shown in the
   panel. Port selection and Windows-reserved-port diagnosis are specified by ADR-0092. No
   `0.0.0.0`, `::`, LAN or TLS.
2. **Optional hardening, not prototyped:** for each accepted connection, find the owner of the
   client end (the loopback TCP table gives a process id) and refuse a process that runs as a
   different Windows user. It would bring back part of the same-user rule the pipe had. It does not
   stop a hostile process of the same user, which stays out of scope as in ADR-0038. Decide only
   after a prototype shows it is reliable.
3. **Token storage.** 256 bits from the OS CSPRNG, `pmcp_` prefix, kept in Credential Manager
   (`camdeck/mcp/http-token`), in memory as `SecretString`; never in `config.toml`, logs, a command
   line, a URL or a panic message; shown masked; revealed value hides after 30 s; copy clears the
   clipboard after 60 s; Regenerate takes effect on the next request. With the sidecar gone, the
   token no longer travels on stdin: confirm nothing else replaces that channel.
4. **Client config hygiene.** Docs and panel prefer `${VAR}`, `bearer_token_env_var` and
   `--header-file` over a literal token; no snippet with a real token is ever written to a file by
   Peeper.
5. **Origin and Host.** A request with any `Origin` is 403 even with a valid token; `Host` must be
   a loopback name with our port (DNS rebinding); a test sends `Host: evil.example:<port>` and an
   `Origin` from a browser page.
6. **Auth behaviour.** Constant-time comparison; 401 with `WWW-Authenticate: Bearer` and no detail;
   GET and DELETE without a token answer 401, not 405; failures are counted without values.
7. **Rate limits and bounds.** Keep: 8 in flight, 32 connections, 1 MiB body, 10 s headers, 60 s
   request, 1 s delay after 10 failures in a minute with at most 4 delayed. The failure counter is
   one counter for all clients (all come from `127.0.0.1`): confirm that a hostile local process
   cannot use it to slow the legitimate client, or accept and note it. Confirm the queue of jobs
   handed to the UI thread is bounded.
8. **Tool scoping.** Gates stay in the app and are read per call; a test drives them through HTTP.
   Annotations (`read_only_hint`) stay published. A read-only second token (so one client can never
   control, even when Control is on) is a cheap follow-up; it is not part of this change.
9. **Data exposure.** `snapshot` and `recent_alarms` return live camera pictures to whoever holds the
   token. Say so in the panel; log tool names only, never arguments or results.
10. **Port squatting.** A program that binds the port before Peeper starts can collect tokens sent
    to it. Mitigation is a random port, early bind and the visible "port busy" state; a residual
    risk to document.
11. **Dependencies.** `cargo deny` and `cargo tree -p camdeck-app` show no TLS crate and no `axum`;
    the new crates (`hyper`, `hyper-util`, `rmcp`, `subtle`, `socket2`) are already in the lockfile.
12. **Failure containment.** The panic test above passes; no `panic = "abort"` is set; the
    listener's bounds hold with 8 parallel 1 MiB requests (measure the working set).
13. **Lifecycle.** Allow off, HTTP off or app exit closes the port and every connection; clients see
    "connection refused" when Peeper is closed (document; tray mode keeps it up).

### Not verified

- No real client was connected to a Peeper listener. Every "Yes" in the matrix comes from the
  vendor docs and, for Claude Code and Codex CLI, from local `--help` output only.
- Codex CLI on a plain `http://127.0.0.1` URL: the docs show only `https`; not tested.
- Cursor: no first-party page was reachable; the matrix row is the redirect target's text.
- Gemini CLI: whether `headers` expand environment variables is not documented in what I read.
- Claude Desktop: no `url` entry is documented for `claude_desktop_config.json`, but I did not
  open the app or read its settings; a newer build might accept one. `mcp-remote` was not run.
- Claude Code's `${VAR}` rule for credential-like names: `PEEPER_MCP_TOKEN` is not on the named
  list, but the list is open-ended.
- How each client behaves when the URL is down at start-up, and whether their Streamable HTTP
  versions (stateful or the 2026-07-28 stateless mode) work against our stateless server beyond
  what `tests/http.rs` shows with `rmcp`.
- RAM and disk deltas are estimates; the HTTP sidecar's own working set and the growth of
  `peeper.exe` were not measured. The day figures are estimates, not measurements.
- The same-user check by TCP table (checklist item 2) is not prototyped.

### Sources (read 2026-12-06)

- Claude Code MCP: https://code.claude.com/docs/en/mcp
- Claude custom connectors, network requirements: https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp
- Claude Desktop local servers and extensions: https://modelcontextprotocol.io/docs/develop/connect-local-servers , https://modelcontextprotocol.io/docs/develop/connect-remote-servers , https://support.claude.com/en/articles/10949351-getting-started-with-local-mcp-servers-on-claude-desktop
- MCPB manifest: https://github.com/modelcontextprotocol/mcpb/blob/main/MANIFEST.md
- `mcp-remote`: https://github.com/geelen/mcp-remote
- Codex CLI MCP: https://developers.openai.com/codex/mcp
- VS Code MCP configuration: https://code.visualstudio.com/docs/copilot/reference/mcp-configuration , https://code.visualstudio.com/docs/copilot/customization/mcp-servers
- Gemini CLI MCP servers: https://github.com/google-gemini/gemini-cli/blob/main/docs/tools/mcp-server.md
- Cursor (redirects, 308): https://cursor.com/docs/context/mcp to https://docs.grok.com/build/agents-window/mcp
- MCP specification 2026-07-28: https://modelcontextprotocol.io/specification/latest/basic/transports/streamable-http , https://modelcontextprotocol.io/specification/latest/basic/transports/stdio , https://modelcontextprotocol.io/specification/latest/basic/authorization , https://modelcontextprotocol.io/specification/latest/basic/security_best_practices
- This repo: `src/peeper-mcp`, `src/camdeck-app/src/mcp*.rs`, `installer/peeper.wxs`, `scripts/*.ps1`.

### Summary for the owner (addendum, 5 lines)

1. Claude Code, Codex, VS Code and Gemini can connect to Peeper's local web address with a secret token; Cursor probably can (I could not confirm from Cursor's own pages).
2. Claude Desktop cannot: its connectors are called from Anthropic's cloud (public HTTPS only), and its config file documents only local programs. It needs the third-party `mcp-remote` tool and Node.
3. So removing `peeper-mcp.exe` means Claude Desktop loses direct support. That is your decision.
4. If you accept it, I recommend moving the web address into `peeper.exe` and deleting the program in two steps. It removes about a thousand lines and an installer part, and the cost is that a bug in that code can now crash Peeper itself.
5. If you want Claude Desktop to keep working with no extra install, keep things as they are.

## Amendment (2026-12-07): Orca client

### Problem

Orca 1.4.292 could not add Peeper over HTTP, although the old stdio `peeper-mcp.exe` worked in it.

### What Orca supports (read from its installed bundles, reproduced 2026-12-07)

- Agents connect with the TypeScript MCP SDK's `StreamableHTTPClientTransport`. The URL policy
  allows `https:` anywhere and `http:` only on `localhost`, `127.0.0.1` and `[::1]`.
- A server is added in **Settings > MCP servers > Add a server** by pasting a URL, a command or a
  JSON config (Claude-style `{"mcpServers": {...}}`, with `type`, `url` and `headers`), or through
  **Custom server**, which has header key/value rows. Headers go to Orca's credential store, not
  to its server list or to the agents' config files.
- Agents get a local Orca relay URL and a short-lived relay header. The relay adds the saved
  headers upstream and sends `Host: 127.0.0.1:<port>` and no `Origin`, so Peeper's Host and Origin
  checks pass.

### Root cause

Adding the bare URL makes Orca send an unauthenticated `initialize` probe. Peeper answers 401 with
`WWW-Authenticate: Bearer`, which is correct. Orca then tries OAuth discovery
(`/.well-known/oauth-protected-resource/mcp`, `/.well-known/oauth-protected-resource`,
`/.well-known/oauth-authorization-server`, `/.well-known/openid-configuration`). Peeper offers no
OAuth, so Orca reports "This app isn't supported yet" and does not save the server. Reproduced with
a fake loopback server that logged the same request sequence.

With the header supplied (pasted JSON or Custom server), Orca saves the server without a probe, and
`initialize` (200), `notifications/initialized` (202), `tools/list` (200) and a read-only
`list_cameras` call (200) all succeed through the relay against the installed Peeper 0.5.11.

### Options

- (a) Docs and a **Connect Orca** setup in **Connect an AI app**: a pasteable JSON with the
  `Authorization` header and a `<token>` placeholder.
- (b) A stdio bridge exe that reads the token from Credential Manager.
- (c) OAuth on Peeper's server, so the bare URL works.

### Decision

(a). The server is correct and needs no change: no server bug was found. Orca already stores the
header in its own credential store and keeps it away from the agents, which is what (b) would add,
without a new exe, installer part or token reader. (c) adds an authorization server to a
loopback-only tool for one client's paste flow. The snippet carries only a placeholder, like the
other setups; a unit test checks it never holds a real token.

### Consequences

- The user must paste the JSON (or use Custom server) and put the token in; a bare URL still fails,
  and `docs/mcp.md` says so.
- After **Regenerate** or **New port**, the user edits the server in Orca; Orca keeps the old
  token until then.
- The token passes through the clipboard once (Copy token, then paste); `docs/mcp.md` says not to
  save the filled-in JSON and to clear clipboard history.

### Residual risk

- The Orca relay header is bearer-equivalent while it is valid: a same-user process that obtains
  the relay URL and header can call Peeper with the token's authority, including the control tools
  when **Let AI agents control Peeper** is on. The Host and Origin checks do not stop it. This adds
  no new boundary beyond the same Windows user, who can already read Credential Manager and Orca's
  store.
- Option (a) adds no per-client rate or scope limit on Peeper's side; every client has the same
  token and the same switches.
