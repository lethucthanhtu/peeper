# ADR-0045: Web UI (peeper-web sidecar, LAN and Tailscale, full feature parity)

- Status: accepted
- Date: 2026-12-05
- Amends: ADR-0012 (TLS crates allowed only in bridges and mobile)
- Companion docs: `docs/design/web-api.md`, `docs/design/web-test-plan.md`,
  `docs/design/web-workplan.md`; research in `docs/research/web-ui.md`

> **Note, 2026-12-06: amended by ADR-0047 in two places.** (1) The rule that `camdeck-app` must
> stay free of HTTP-server code now has one exception: the MCP endpoint, plain HTTP on
> `127.0.0.1` only, hosted inside `peeper.exe`. TLS crates are still banned from `camdeck-app`,
> and this Web UI still runs as the separate `peeper-web.exe`. (2) `peeper-mcp.exe`, its pipe
> owner check (`owner.rs`) and the MCP pipe are removed, so the sections below that reuse or
> copy them ("like `peeper-mcp`", "reuse `owner.rs`") describe the code as of 0.5.x; the web
> pipe needs its own copy of that code. The Web UI decision itself is unchanged.

## Context

The owner wants to use Peeper from a phone or a second PC through a browser. Owner decisions
(final, 2026-12-05):

- The Web UI must work on the LAN and over Tailscale (the 100.64.0.0/10 CGNAT range and the
  tailnet's MagicDNS name).
- It needs full feature parity, not only live view: admin, settings, accounts, presets, the
  preset schedule, the detection area editor, notifications, playback, PTZ, and talk if
  feasible.
- It is off by default, needs an explicit opt-in, always requires auth, and never writes a
  secret to disk in plain text.
- Frontend and backend tests are mandatory.

Constraints from the codebase:

- `peeper.exe` (`camdeck-app`) owns all state. The egui UI thread is the single writer: every
  change goes through `Msg` and `update()` (ADR-0002). The MCP endpoint (`camdeck-app/src/mcp.rs`)
  already shows how an external client can drive the app: a tokio pipe server sends a
  `Job { call, reply }` to the UI thread, `handle()` turns it into the same `Msg`s a button
  produces, and replies through a oneshot.
- `camdeck-mcp-proto` is a small, dependency-light crate with JSON-lines framing, a size cap
  per line, a closed `ErrorCode` set and a gate per call (`allow`/`control`).
- `mcp_pipe::new_server` creates a named pipe with a same-user DACL, `reject_remote_clients`
  and `first_pipe_instance`; `peeper-mcp/src/owner.rs` checks that the pipe server is the
  `peeper.exe` next to the client.
- Secrets live only in the Windows Credential Manager through `SecretStore` (ADR-0007).
- TLS crates are allowed only in bridges and mobile (ADR-0012, ADR-0043, `deny.toml` wrappers).
  `camdeck-app` must stay free of TLS and HTTP-server code.
- RAM budget: under 200 MB with 2 cameras. The desktop app with 2 live 2K streams measures
  about 124 MB. MediaMTX measures 30-45 MB.
- Browsers cannot play RTSP. Live video needs WebRTC (WHEP) or HLS, so a media server is
  needed. MediaMTX (MIT, single exe) is already used as a test fixture
  (`tests/support/mediamtx.rs`).

## Decision

### 1. Process model: a sidecar `peeper-web.exe`

- New crate `src/peeper-web` (binary `peeper-web.exe`): axum + hyper + tokio + tokio-rustls +
  rcgen + argon2 + rust-embed. It depends on `camdeck-mcp-proto` and small crates only. It
  never depends on `camdeck-app`, `camdeck-core`, `camdeck-config` or any bridge.
- It is built in its own cargo invocation (like `peeper-mcp`) so that its features never unify
  into `peeper.exe`.
- `peeper.exe` starts it only when `[web] enabled = true`. It runs in a Job Object with
  `KILL_ON_JOB_CLOSE`, so it dies with `peeper.exe`. The supervisor restarts it with backoff
  (1 s, 2 s, 4 s ... capped at 60 s; give up after 5 failures within 10 min and show a
  desktop banner), the same pattern as the bridge supervisor (ADR-0010).
- Why a sidecar: a crash, a parser bug or a TLS bug in the web stack cannot take down the
  desktop app or reach its memory (camera passwords live in the app process). The HTTP and
  TLS dependency tree stays out of `peeper.exe`. Disabling the Web UI removes the listening
  process completely.
- The Web UI works only while `peeper.exe` runs. A tray/background mode is a separate
  decision and is out of scope.

### 2. Link to the app: a dedicated web pipe with protocol v2

- Pipe name `\\.\pipe\peeper-web-<hash16>` (same `data_dir_hash16` as MCP). It exists only
  while the Web UI is enabled. It is created with `mcp_pipe::new_server` (same-user DACL,
  remote clients rejected, first instance).
- Mutual checks:
  - `peeper-web` checks that the pipe server is the `peeper.exe` next to it (reuse the
    `owner.rs` `Peer`/`check_peer` logic, moved into a shared module of `camdeck-mcp-proto`
    behind a `windows` feature, or copied with its tests).
  - `peeper.exe` checks the client with `GetNamedPipeClientProcessId` +
    `QueryFullProcessImageNameW`: the image must be the `peeper-web.exe` next to `peeper.exe`.
  - `peeper.exe` creates a 256-bit random spawn token for each start and writes it to the
    child's stdin (never on the command line, never in the environment, never on disk). The
    child sends it in `WebHello`. A connection without the right token is closed.
- `camdeck-mcp-proto` gets a new module `web` with `WebRequest { id, call: WebCall }`,
  `WebResponse { id, outcome }` and `WebEvent`. `PROTOCOL` becomes `2`. The MCP `Call` enum
  and its replies do not change, so `peeper-mcp` keeps working. `ErrorCode` gains `Conflict`,
  `Busy`, `Unauthorized` and `Forbidden` (additive; old clients map unknown codes to
  `Internal`).
- Two connections per `peeper-web` run:
  1. Request connection: `WebRequest` lines in, `WebResponse` lines out. Concurrent requests
     are matched by `id`.
  2. Event connection: after `WebHello { subscribe: true }`, the app pushes `WebEvent` lines
     (camera state, alarms, settings changed, schedule fired, update progress, login-flow
     steps). `peeper-web` fans them out to browsers over SSE.
- In the app, a new module `camdeck-app/src/web_api/` maps each `WebCall` to the existing
  `Msg`s, like `mcp.rs` does, and runs on the UI thread through the same `Job` channel
  pattern. A new module `camdeck-app/src/web_host.rs` owns the pipe server, the supervisor
  and the spawn token. MCP gates (`[mcp] allow/control`) do not apply to web calls; the web
  has its own enable switch and auth.
- Limits: request line 1 MiB, reply line 8 MiB (snapshots), call timeout 20 s, at most 64
  calls in flight; above that the app replies `Busy`.

### 3. Auth

- One web password for the owner. There are no web user accounts and no roles.
- The password is set, changed and cleared only in desktop Settings. There is no first-run
  setup page in the browser, so an attacker on the LAN cannot claim an unconfigured
  instance. The Web UI cannot be enabled until a password is set.
- The hash is Argon2id in PHC string form (m = 19 MiB, t = 2, p = 1, 16-byte salt). It is
  stored in `SecretStore` under `peeper/web/password`. It is never in `config.toml`.
  `peeper-web` receives it from the app over the pipe at start and after every change
  (`WebEvent::AuthChanged`). It verifies on a blocking thread, one hash at a time (a
  semaphore of 1) so a login flood cannot use more than about 20 MB.
- Sessions live only in `peeper-web` memory: a 256-bit random token; the server keeps only its
  SHA-256. Cookie: `__Host-peeper_session`, `HttpOnly; Secure; SameSite=Strict; Path=/`
  (on loopback HTTP the cookie name is `peeper_session` without `Secure`). Idle timeout 24 h,
  absolute lifetime 7 days, at most 16 sessions (oldest evicted). A password change or
  "Sign out everywhere" in the desktop clears all sessions. Restarting `peeper-web` signs
  everyone out; this is accepted.
- Rate limits: 5 failed logins per source IP within 15 min lock that IP for 15 min. 20 failed
  logins in total within 1 h disable login for 1 h for everyone and raise a desktop
  notification. Every failure costs a fixed delay of 1 s plus the hash time. Successful
  logins and lockouts go to the log with the source IP masked to /24 (/48 for IPv6).
- Step-up: account login/logout, adding or removing a camera, installing an update and
  changing web settings that the browser may change require a password entered in the last
  10 min (`POST /api/auth/reauth`).
- Desktop-only settings (never writable from the browser): web enable, interfaces, port,
  HTTPS mode, the web password, and the MCP gates. The browser can read them.

### 4. Bind policy

- `[web] interfaces` is a set of `loopback`, `lan`, `tailscale`. Default `["loopback"]`
  once enabled. Port default 8443 (8080 when only loopback and HTTP).
- `peeper-web` resolves each choice to concrete adapter addresses with
  `GetAdaptersAddresses` and binds each address. It never binds `0.0.0.0` or `::`.
  - `loopback`: `127.0.0.1` and `::1`.
  - `lan`: the IPv4 address of each up, non-virtual Ethernet or Wi-Fi adapter that is
    RFC 1918, plus IPv6 ULA (`fc00::/7`) on the same adapters. Link-local is not bound.
  - `tailscale`: the adapter whose description is "Tailscale Tunnel" (or the `Tailscale`
    alias), addresses in `100.64.0.0/10` and `fd7a:115c:a1e0::/48`.
- Every accepted connection is checked again against the peer address before TLS starts:
  loopback peers only on loopback listeners; LAN peers must be inside the adapter's own
  prefix (`OnLinkPrefixLength`); Tailscale peers must be in `100.64.0.0/10` or
  `fd7a:115c:a1e0::/48`. Anything else is closed with no reply and counted.
- Adapter changes (DHCP renew, Tailscale up/down) are picked up with
  `NotifyIpInterfaceChange`; listeners are added or removed without a restart.
- The `Host` allow-list is: `localhost`, every bound address (IPv6 in brackets), the
  computer name, `<computer>.local`, and the Tailscale MagicDNS name. The MagicDNS name comes
  from `[web] tailscale_name` or, if empty, from `tailscale status --json` (`Self.DNSName`)
  read once at start if `tailscale.exe` exists. Requests with any other `Host` get
  `421 Misdirected Request`, which blocks DNS rebinding.

### 5. CSRF and Origin

- `SameSite=Strict` cookie.
- All non-GET requests and the SSE/WebSocket upgrade must send an `Origin` header whose
  host is in the Host allow-list and whose scheme matches the listener. Missing or other
  Origin gives `403 forbidden_origin`.
- All non-GET requests must send `X-CSRF-Token` equal to the per-session token returned by
  `GET /api/session`. Mutations accept only `Content-Type: application/json` (and
  `application/octet-stream` for the talk upload, which is WebSocket anyway).
- No CORS: the server never sends `Access-Control-Allow-*`.
- Security headers on every response: `Content-Security-Policy: default-src 'self';
  img-src 'self' blob: data:; media-src 'self' blob:; connect-src 'self';
  style-src 'self'; script-src 'self'; frame-ancestors 'none'; base-uri 'none';
  form-action 'self'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`,
  `Cache-Control: no-store` on `/api/*`, `Strict-Transport-Security: max-age=31536000` on
  HTTPS, `Permissions-Policy: camera=(), geolocation=(), microphone=(self)`.

### 6. HTTPS

- HTTPS is mandatory on every non-loopback listener. Plain HTTP is allowed only on loopback.
  This is also needed by the browser: `getUserMedia` (talk) and `__Host-` cookies need a
  secure context.
- Default mode `self-signed`: on first enable `peeper-web` creates a key pair with rcgen
  (ECDSA P-256, 825-day validity, SANs = the Host allow-list) and hands it to the app over the
  pipe (`WebCall::StoreTls`), so rcgen stays out of `peeper.exe`. The private key PEM is
  stored in `SecretStore` under `peeper/web/tls-key` (DPAPI-protected by the Credential
  Manager); the certificate (public) is stored in `config.toml` `[web] tls_cert`. The SHA-256
  fingerprint is shown in desktop Settings with a QR code, so the owner can compare it with
  the browser's warning page once. "Regenerate certificate" in desktop Settings makes a new
  pair. SANs change when adapters change only on regenerate; a missing SAN still works with
  the warning.
- Recommended mode for Tailscale `tailscale-serve`: the owner runs
  `tailscale serve --bg https+insecure://127.0.0.1:8443` (documented in the Settings help
  text). Tailscale gives a trusted Let's Encrypt certificate for the MagicDNS name. In this
  mode `peeper-web` listens on loopback only and never trusts `Tailscale-User-Login`
  headers; it still requires the web password. Peeper does not call `tailscale serve` or
  change tailscaled settings itself.
- Mode `custom`: the owner gives a certificate and key file path; the key is imported into
  `SecretStore` and the file is not read again.
- rustls with the `ring` provider; TLS 1.2 and 1.3 only.

### 7. Live video

- `peeper-web` runs MediaMTX as its own child (Job Object, restart with backoff) only while a
  browser watches a stream. MediaMTX stops 60 s after the last viewer leaves.
- MediaMTX listens on loopback only for its API, RTSP, HLS and WHEP HTTP ports (random free
  ports chosen per run). The config file is written to a per-run temp directory under the
  data dir and contains no camera URLs and no credentials.
- When a browser opens a camera, `peeper-web` asks the app over the pipe for a stream source
  (`WebCall::StreamSource { camera, quality }`). The app returns the RTSP URL with
  credentials (or a bridge stream URL). `peeper-web` adds the path through the MediaMTX API
  (`source`, `sourceOnDemand: yes`) and keeps the URL only in memory. The URL is never
  logged and never sent to the browser.
- MediaMTX auth uses `authMethod: http` pointing at a loopback endpoint of `peeper-web`, with
  a per-run random user/password. Only `peeper-web` itself can read paths.
- The browser talks only to `peeper-web`: WHEP signalling (`POST` offer, `PATCH` ICE,
  `DELETE`) and HLS playlists/segments are proxied through authenticated routes under
  `/api/live/`. The SDP answer from MediaMTX is passed through; its ICE candidates come from
  `webrtcAdditionalHosts` set to the bound LAN and Tailscale addresses, and
  `webrtcLocalUDPAddress`/`webrtcLocalTCPAddress` bind only those addresses. WebRTC media
  goes directly between the browser and MediaMTX (DTLS-SRTP), so it is encrypted.
- Codec: the sub stream (H.264) by default; the main stream when the browser reports H.265
  WebRTC support or the owner picks HQ. HLS is the fallback when WebRTC fails (e.g. a
  network that drops UDP and TCP ICE); latency is higher.
- If MediaMTX is missing, the Live page falls back to snapshot refresh (1 fps from the
  existing snapshot path).
- MediaMTX ships in the release zip as `mediamtx.exe` next to `peeper-web.exe`, pinned by
  version and SHA-256 in `tools/mediamtx/`, with its MIT licence in
  `THIRD_PARTY_NOTICES.md`.

### 8. Event stream and talk

- One event stream per tab: Server-Sent Events at `GET /api/events` (auto-reconnect,
  `Last-Event-ID`, works through `tailscale serve`, no extra framing). A 25 s comment
  heartbeat keeps proxies open.
- Talk is the only WebSocket: `GET /api/cameras/{id}/talk` upgrades. The browser captures
  the microphone with an AudioWorklet, encodes G.711 (mu-law or A-law per the camera) at
  8 kHz, and sends 20 ms binary frames (160 bytes). `peeper-web` forwards them over the
  pipe (`WebCall::TalkFrames`, base64, up to 10 frames per call) to the existing talk
  pipeline (ADR-0017). Talk is phase W6 and optional: if the camera has no backchannel the
  button is hidden.

### 9. Playback

- Segment lists come from the existing `Playback` trait through the app.
- Local recordings: the app returns an opaque clip id. `peeper-web` asks the app for the path
  of that id, checks that the canonical path is inside the recordings root, and serves the
  file with HTTP Range (`video/mp4`). No path ever comes from the browser.
- SD-card and cloud playback: the app opens the session as today and returns a stream
  source; `peeper-web` adds a temporary MediaMTX path and the browser plays it like live.

### 10. SPA

- Preact + TypeScript (strict) + Vite, managed by pnpm, in `web/` at the repo root.
  `web/node_modules` and `web/dist` are gitignored. Routing with `preact-iso`; state with
  `@preact/signals`; no UI framework, plain CSS with the brand tokens from
  `docs/design/brand.md`.
- Pages: Login, Live (grid + single camera + PTZ pad), Alarms, Playback, Cameras, Accounts,
  Presets & schedule, Detection (settings + area editor), Notifications, Settings, About.
- The API client is generated by hand from TypeScript types in `web/src/api/types.ts`; the
  Rust side keeps the same shapes in `peeper-web/src/api/types.rs`. A contract test (see the
  test plan) checks both against JSON fixtures in `web/tests/fixtures/api/`.
- Strings come from the same locales as the desktop where possible (English and Vietnamese).
- Size target: under 150 KB gzipped for JS + CSS on first load.
- Embedding: release builds embed `web/dist` into `peeper-web.exe` with `rust-embed`
  (`build.rs` fails with a clear message if `web/dist` is missing and the `embed-spa`
  feature is on). Debug builds and tests serve from `PEEPER_WEB_DIST` or a stub page.
  Hashed asset names get `Cache-Control: public, max-age=31536000, immutable`;
  `index.html` gets `no-cache`.

### 11. Memory budget

| Part | Estimate |
|------|----------|
| `peeper.exe`, 2 live 2K streams | about 124 MB (measured) |
| `peeper-web.exe` idle / with 4 sessions | 8-15 MB |
| Argon2id verify (one at a time) | +19 MB peak, 1 s |
| MediaMTX while a browser watches | 30-45 MB |
| Total while a browser watches | about 175-200 MB |

`peeper-web` reports its working set in `/api/system`; a test keeps idle RSS under 20 MB.
When the total would exceed the budget, the owner can choose "Pause desktop decode while a
browser watches" (a later option, not part of W1-W5).

### 12. Config

New `[web]` table in `config.toml` (no secrets):

```toml
[web]
enabled = false
interfaces = ["loopback"]   # any of "loopback", "lan", "tailscale"
port = 8443
https = "self-signed"       # "self-signed" | "tailscale-serve" | "custom"
tailscale_name = ""         # optional MagicDNS name override
tls_cert = ""               # PEM of the public certificate
live = "webrtc"             # "webrtc" | "hls" | "snapshot"
```

Secrets in `SecretStore`: `peeper/web/password` (Argon2id PHC), `peeper/web/tls-key`.

### 13. Dependency policy changes

- `deny.toml`: add `peeper-web` to the wrappers of `tokio-rustls`, `rustls` and
  `hyper`/`axum` alongside bridges and mobile. `camdeck-app` stays free of them; a
  `check-deps` rule fails if `camdeck-app` depends on `axum`, `hyper`, `rustls`.
- New crates (all MIT or Apache-2.0): `axum`, `tower`, `tower-http` (only `set-header`,
  `limit`, `timeout`), `tokio-rustls`, `rustls` (ring), `rcgen`, `argon2`, `rust-embed`,
  `rand`, `sha2`, `subtle`, `ipnet`. Checked by `scripts/deny.ps1` and `check-deps`.
- `scripts/check.ps1` gains a `web` step (pnpm) that is skipped with a clear message when
  pnpm is absent.

## Consequences

- Good: full parity reuses the existing `Msg` paths, so desktop and web behave the same and
  the UI thread stays the single writer.
- Good: the web stack (HTTP, TLS, Argon2, MediaMTX) is outside `peeper.exe`; a web crash
  never stops recording or detection.
- Good: camera credentials and RTSP URLs never reach the browser or disk; secrets are in the
  Credential Manager only.
- Good: Tailscale works both directly (self-signed + fingerprint) and through
  `tailscale serve` (trusted certificate).
- Bad: one more process and one more pipe to supervise; MediaMTX adds 30-45 MB while
  watching.
- Bad: the self-signed mode shows a browser warning once per device; the owner must compare
  the fingerprint.
- Bad: two type definitions (Rust and TypeScript) for the API; the contract test is the
  guard.
- Bad: the Web UI is down whenever `peeper.exe` is closed, until a tray mode exists.
- Bad: a Node/pnpm toolchain becomes part of the build. CI and `check.ps1` skip the web step
  cleanly when pnpm is absent, but a release build needs it.

## Alternatives considered

1. **In-process HTTP server in `peeper.exe`.** Rejected: brings TLS and HTTP into the app
   (against ADR-0012), shares the address space with camera secrets, and a web bug can stop
   the desktop app.
2. **Reuse the MCP pipe and `Call` enum.** Rejected: MCP gates are for AI agents and are off
   by default; the web needs many more calls (settings, accounts, area, schedule) and a push
   event channel. Extending `Call` would widen the AI attack surface. A separate pipe and
   `web` module keep both narrow.
3. **WebSocket for everything.** Rejected: SSE is simpler, reconnects on its own and passes
   through `tailscale serve`; only talk needs a binary upstream channel.
4. **Browser-side RTSP/HTTP-FLV with a JS decoder, or MJPEG transcode.** Rejected: high CPU
   (transcode) or no H.265; MediaMTX gives WebRTC and HLS without transcoding.
5. **Tailscale identity headers instead of a password.** Rejected: only valid in
   `tailscale serve` mode and the owner asked for mandatory auth everywhere.
6. **First-run password setup in the browser.** Rejected: a LAN attacker could claim the
   instance between enable and setup.
7. **Bind `0.0.0.0` and filter.** Rejected: exposes the port on every adapter (VPNs, Hyper-V
   switches, public Wi-Fi); binding specific addresses plus a peer filter is defence in
   depth.
8. **React or Svelte.** Rejected for size and toolchain: Preact keeps the bundle small with a
   familiar API; Svelte needs its own compiler step and tooling in the test stack.

## Sources

Owner decisions 2026-12-05 (orca brief task_bd1d10f7cbe3); `docs/research/web-ui.md`;
ADR-0002, ADR-0007, ADR-0010, ADR-0012, ADR-0017, ADR-0027, ADR-0029, ADR-0036, ADR-0043;
`src/camdeck-mcp-proto/src/lib.rs`; `src/camdeck-app/src/mcp.rs`, `mcp_pipe.rs`;
`src/peeper-mcp/src/owner.rs`; `deny.toml`; MediaMTX docs (WHEP, `authMethod: http`,
`webrtcAdditionalHosts`); OWASP Password Storage Cheat Sheet (Argon2id m=19 MiB, t=2, p=1);
Tailscale docs (`tailscale serve`, MagicDNS, 100.64.0.0/10, fd7a:115c:a1e0::/48).
