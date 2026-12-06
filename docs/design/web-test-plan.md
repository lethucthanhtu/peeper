# Web UI test plan

> Superseded for MCP by ADR-0047: agents connect over the in-process HTTP server described in `docs/mcp.md`, not the web UI.

Decided by ADR-0045; endpoints in `docs/design/web-api.md`. Backend and frontend tests are
both mandatory. Each work package in `docs/design/web-workplan.md` lists the tests below that
it must add. No test logs in to a real account, calls a vendor cloud, or moves a real camera.

## 1. Layers

| Layer | Where | Tool | Runs in |
|-------|-------|------|---------|
| Proto unit | `src/camdeck-mcp-proto/src/web/**` (`#[cfg(test)]`) | cargo nextest | check.ps1 `nextest` step |
| App mapping unit | `src/camdeck-app/src/web_api/**`, `web_host.rs` (`#[cfg(test)]`) | cargo nextest | `nextest` |
| peeper-web unit | `src/peeper-web/src/**` (`#[cfg(test)]`) | cargo nextest | new `nextest peeper-web` step |
| peeper-web integration | `src/peeper-web/tests/*.rs` | cargo nextest + `FakeApp` | `nextest peeper-web` |
| End-to-end pipe | `tests/web_pipe.rs` (workspace tests) | real `peeper-web.exe` + app test harness | `nextest` |
| FE unit/component | `web/src/**/*.test.tsx` | vitest + @testing-library/preact + happy-dom | new `web` step |
| FE contract | `web/tests/contract.test.ts` + `src/peeper-web/tests/contract.rs` | vitest + nextest, shared fixtures | both |
| FE E2E | `web/e2e/*.spec.ts` | Playwright (Chromium) against `peeper-web --mock` | `web` step (`-E2E` switch) |
| Accessibility | `web/e2e/a11y.spec.ts` + component `axe` checks | @axe-core/playwright, vitest-axe | `web` step |

## 2. Backend

### 2.1 `FakeApp`

`src/peeper-web/tests/support/fake_app.rs` implements the app side of the web pipe in
process:

- A pipe server with a test-unique name (`\\.\pipe\peeper-web-test-<random>`), or an
  in-memory duplex when the test only needs framing. `peeper-web` takes the pipe name and a
  spawn token through a test-only constructor (`Server::for_test(cfg)`), not the CLI.
- A scripted state: cameras, settings, presets, schedules, alarms, accounts, area grids,
  playback segments. Each `WebCall` gets a canned `WebReply` or an `ErrorCode`, and the fake
  records every call it got (`fake.calls()`), so tests assert the mapping.
- Event injection: `fake.push(WebEvent::...)` writes to the subscribe connection.
- Fault injection: delay (timeouts), drop connection (reconnect), `Busy`, garbage line,
  line over the size cap.
- The owner check is replaced by a `Peer` stub; the real check is unit-tested in 2.3.

`peeper-web --mock` (feature `mock`, never in release builds) starts the same `FakeApp`
with a fixed fixture set from `web/tests/fixtures/state.json`, the password `test-password`,
loopback HTTP on a given port, and a fake MediaMTX that answers WHEP with a canned SDP.
Playwright uses this.

### 2.2 Proto (`camdeck-mcp-proto::web`)

- Round trip every `WebCall`, `WebReply`, `WebEvent` variant through `write_frame` /
  `read_frame`; check the JSON tag names against the fixtures (`insta` snapshot or a fixed
  string per variant).
- Unknown `call` and unknown `ErrorCode` decode to `Invalid` / `Internal`, never panic.
- Lines over `MAX_REQUEST_LINE` / `MAX_REPLY_LINE` are rejected.
- `{:?}` of every secret-carrying variant contains `[redacted]` and not the value.
- The MCP `Call` JSON is unchanged (existing tests stay green; one test pins a v1 `hello`).

### 2.3 App side (`camdeck-app`)

- `web_api::plan` maps each `WebCall` to the expected `Msg` list. Table test: input call,
  fixture `App`, expected `Vec<Msg>` (same style as the existing `mcp.rs` tests).
- Gates: settings patch with `mcp.*` or `web.*` gives `Forbidden`; invalid schedule, area
  and detection payloads give `Invalid` with the field; unknown camera gives `NotFound`;
  missing capability gives `Unsupported`.
- PTZ: move schedules a stop; a newer move cancels the older stop (generation counter).
- Area: `SaveArea` produces one save and replies only on `AreaMsg::Saved`; a second save
  while the desktop editor is open gives `Conflict`.
- Async replies (area read, segments, update check) time out after 20 s with `Timeout` and
  drop stale jobs.
- `web_host`: client image check (`GetNamedPipeClientProcessId` behind a trait, stubbed);
  wrong spawn token closes the connection; token compare is constant time; pipe DACL SDDL
  read back like the existing `mcp_pipe` test; the pipe is absent when `[web] enabled =
  false`.
- Supervisor: backoff sequence and give-up after 5 crashes in 10 min, with a fake child.
- Secrets: the password hash and TLS key are read from and written to an in-memory
  `SecretStore`; `config.toml` written after enabling the web contains no hash, key or
  token (grep the serialized string).

### 2.4 peeper-web unit

- Auth: Argon2id parameters are exactly m=19456 KiB, t=2, p=1; verify accepts the right
  password and rejects others; at most one verify runs at a time (semaphore test with a slow
  hasher stub).
- Sessions: token is 32 random bytes, stored as SHA-256; idle (24 h) and absolute (7 d)
  expiry with a fake clock; cap of 16 sessions evicts the oldest; `AuthChanged` clears all.
- Rate limit: 5 failures per IP in 15 min locks that IP for 15 min (fake clock); 20 total in
  1 h locks everyone for 1 h and emits a desktop-notify call; a success does not reset the
  global counter; IPv6 is keyed per /64.
- Bind policy (pure functions over a fake adapter list):
  - `loopback` yields only `127.0.0.1` and `::1`.
  - `lan` yields RFC 1918 and ULA addresses of up, physical adapters; skips Hyper-V, VPN,
    link-local and public addresses.
  - `tailscale` yields only `100.64.0.0/10` and `fd7a:115c:a1e0::/48` on the Tailscale adapter.
  - Never yields `0.0.0.0` / `::`.
  - Peer filter: table of (listener kind, adapter prefix, peer ip) -> accept/reject, with
    edge addresses (`100.63.255.255`, `100.128.0.0`, `172.32.0.1`, `192.168.1.1` on a
    `10.0.0.0/8` adapter, mapped IPv4-in-IPv6).
- Host allow-list: computer name, `.local`, MagicDNS name, bound IPs, bracketed IPv6;
  anything else -> 421; `Host` with port handled.
- Origin/CSRF: matrix of (method, Origin present/absent/foreign/`null`, scheme mismatch,
  token right/wrong/missing, content type) -> expected status.
- Security headers present on every route (HTML, assets, API, errors).
- TLS: rcgen cert has the right SANs and P-256 key; the server refuses TLS 1.0/1.1; a
  non-loopback listener refuses to start without TLS material.
- Clip paths: `..`, absolute paths, UNC paths, symlink/junction outside the recordings root
  are refused (tested on a temp dir).
- Error mapping: every `ErrorCode` -> HTTP status and JSON `code` per the API table.
- MediaMTX config writer: the generated YAML contains no `source` URLs and only loopback
  listen addresses for API/RTSP/HLS/WHEP; `webrtcAdditionalHosts` equals the bound
  non-loopback addresses.

### 2.5 peeper-web integration (axum over a real socket, `FakeApp` behind)

One test file per phase, so packages do not edit the same file:

| File | Covers |
|------|--------|
| `tests/w1_auth.rs` | login/logout/reauth, cookie flags (`__Host-`, HttpOnly, Secure, SameSite=Strict), CSRF, Origin, Host 421, lockout over HTTP, SSE connect/replay/`resync`/heartbeat/`signedOut`, SPA fallback, `/healthz` only on loopback, HTTPS with a self-signed cert via a rustls client |
| `tests/w2_live.rs` | camera list/snapshot, PTZ routes -> fake calls, WHEP proxy against a stub MediaMTX (POST/PATCH/DELETE, header rewrite, `Link` dropped), HLS proxy file-name validation, no credentials or RTSP URL in any response body or header, snapshot fallback when MediaMTX is absent |
| `tests/w3_admin.rs` | settings GET/PATCH incl. forbidden fields and all-or-nothing, camera admin CRUD with step-up, password never echoed, accounts login flow via `loginStep` events, update routes |
| `tests/w4_presets.rs` | preset CRUD, schedule PUT validation errors with `field`, detection PATCH, area GET/PUT round trip and `409` |
| `tests/w5_playback.rs` | alarm list paging, picture bytes, read/read-all, notifications PUT, playback days/segments, session open/close/limit, clip Range requests (`206`, `416`) |
| `tests/w6_talk.rs` | WS upgrade needs Origin + CSRF first frame, frame size/rate limits, close maps to `TalkStop` |
| `tests/resilience.rs` | app pipe drop -> `503 unavailable` then recovery; `Busy`; 20 s timeout -> `504`; idle RSS under 20 MB after 1000 requests (Windows `GetProcessMemoryInfo`) |
| `tests/contract.rs` | every fixture in `web/tests/fixtures/api/*.json` deserializes into the Rust type and re-serializes to the same JSON |

### 2.6 End-to-end pipe (`tests/web_pipe.rs`)

Builds `peeper-web.exe` (`--features mock` off) and runs it as a child of a test app
harness that uses the real `web_host` supervisor with an in-memory config and secret
store. Checks: spawn token over stdin, mutual image checks pass for the real exes and fail
for a renamed copy, kill-on-close when the harness exits, restart after the child is killed.
Marked `#[ignore]` on non-Windows.

## 3. Frontend

### 3.1 Tooling

- `web/package.json` scripts: `dev`, `build`, `typecheck` (`tsc --noEmit`), `lint`
  (eslint with `eslint-plugin-jsx-a11y`), `format:check` (prettier), `test` (vitest run),
  `test:e2e` (playwright test), `size` (checks the gzipped bundle is under 150 KB).
- `pnpm-lock.yaml` is committed; installs use `pnpm install --frozen-lockfile`.
- An MSW (`msw`) handler set in `web/src/test/handlers.ts` serves the same fixtures as
  `peeper-web --mock`, for component tests.

### 3.2 Component tests (vitest)

Per page/component, in the package that owns it:

- Login: submit, error per code (`unauthenticated`, `locked` with countdown), no password
  left in the DOM after submit, autofocus.
- App shell: redirect to Login on `401`; `signedOut` event returns to Login; step-up dialog
  appears on `step_up_required` and retries the action once after reauth.
- API client: adds `X-CSRF-Token` to non-GET, never to GET; parses the error model; SSE
  reconnect with `Last-Event-ID`; `resync` triggers a reload.
- Live: grid renders tiles from `/api/cameras`; WHEP client state machine (connecting, live,
  failed -> HLS -> snapshot) with a mocked `RTCPeerConnection`; PTZ pad sends move every
  300 ms while held and stop on release, keyboard arrows do the same.
- Settings: form shows read-only desktop-only fields; PATCH sends only changed fields.
- Cameras admin: password field is write-only; delete needs confirmation and step-up.
- Accounts: login flow renders `form` fields from `loginStep`, handles `code`, `image`,
  `failed`, `cancelled`.
- Presets & schedule: editor validates `HH:MM`, days, duplicates; shows server `field`
  errors on the right row.
- Area editor: paint with mouse/touch and keyboard (arrow keys move, Space toggles), fill,
  clear, save sends the full grid; rows/cols bounds.
- Alarms: list paging, mark read, live `alarm` events prepend; Notification API permission
  request only on a user click.
- Playback: calendar days, timeline segments, local clip uses `<video src>`, SD/cloud uses
  the WHEP client.
- Talk: hold-to-talk opens the WS, AudioWorklet mocked, frames are 160 bytes.
- `vitest-axe` on each page component in its main states (zero violations).

### 3.3 Contract tests

`web/tests/fixtures/api/` holds one JSON file per response type and per event (e.g.
`camera.json`, `settings.json`, `event.alarm.json`). `web/tests/contract.test.ts` checks each
fixture satisfies the TypeScript type (a tiny runtime validator generated from the types, or
`zod` schemas living next to the types). `src/peeper-web/tests/contract.rs` checks the same
files against the Rust types. A change to one side without the other fails one of them.

### 3.4 Playwright E2E

Runs against `peeper-web --mock --port 0` (the test reads the chosen port from stdout),
Chromium only, headless. Fixtures: two cameras (one PTZ), one bridge account, three alarms,
one local clip (a 2 s test MP4 generated at build time).

| Spec | Flow |
|------|------|
| `auth.spec.ts` | login fails then succeeds, logout, lockout message, step-up dialog |
| `live.spec.ts` | grid shows both cameras, open single view, video element gets a stream from the fake WHEP (canned media from a fake track) or falls back to snapshot, PTZ pad issues calls (checked through `/__mock/calls`) |
| `settings.spec.ts` | change theme and language, desktop-only fields are read-only |
| `admin.spec.ts` | add, edit, delete camera; account login flow with a code step |
| `presets.spec.ts` | save, rename, delete preset; edit schedule; area paint and save |
| `alarms.spec.ts` | an injected alarm (`/__mock/push`) appears live; mark read; open playback at alarm time |
| `playback.spec.ts` | pick a day, play the local clip, seek (Range request seen) |
| `a11y.spec.ts` | axe scan of every page (no serious or critical violations), keyboard-only walk through Login -> Live -> PTZ -> Settings, visible focus |
| `mobile.spec.ts` | same core flows at 390x844 viewport with touch |

`/__mock/*` routes exist only with the `mock` feature.

### 3.5 Manual checks (once per phase, not in CI)

Real browser on a phone over LAN and over Tailscale with a test camera owned by the
developer (never the owner's real accounts): self-signed warning and fingerprint compare,
`tailscale serve` mode, WebRTC on cellular via Tailscale, talk on Android Chrome and iOS
Safari. Results go into the package's PR notes.

## 4. `scripts/check.ps1`

Two new steps, added after the existing `nextest camdeck-mobile` step:

1. **`nextest peeper-web`**: `peeper-web` is excluded from the workspace nextest run (like
   the bridges) and built in its own cargo invocation so its features (`axum`, `rustls`,
   `mock`) never unify into `peeper.exe`:

   ```powershell
   Invoke-Step 'nextest peeper-web' {
       cargo nextest run -p peeper-web --features mock --profile ci
   }
   ```

   The workspace step adds `--exclude peeper-web`. Test binaries for `peeper-web` join the
   "build test binaries" step as a separate cargo call, like each bridge crate.

2. **`web`**: runs the frontend checks, or skips with a clear message when pnpm is absent:

   ```powershell
   if (-not (Get-Command pnpm -ErrorAction SilentlyContinue)) {
       Write-Host 'SKIPPED: web (pnpm not found; install Node 22 LTS and pnpm 9 to run the Web UI checks)' -ForegroundColor Yellow
   } else {
       Invoke-Step 'web' {
           Push-Location (Join-Path $root 'web')
           try {
               pnpm install --frozen-lockfile
               pnpm typecheck; pnpm lint; pnpm format:check
               pnpm test
               pnpm build; pnpm size
               if ($E2E) { pnpm exec playwright test }
           } finally { Pop-Location }
       }
   }
   ```

   Each `pnpm` call checks `$LASTEXITCODE` the same way the existing steps do. A new switch
   `-E2E` on `check.ps1` runs Playwright (it needs the `peeper-web --mock` binary from the
   step above and installed browsers: `pnpm exec playwright install chromium`). Without
   `-E2E` the step prints `SKIPPED: web e2e (pass -E2E to run Playwright)`.

   If pnpm exists but `web/package.json` does not (before the skeleton package lands), the
   step prints `SKIPPED: web (no web/package.json yet)`.

3. The existing `deny` and `check-deps` steps gain the rules from ADR-0045 section 13; the
   third-party notices step adds `web/` npm licences (`pnpm licenses list --prod --json`)
   and MediaMTX, also skipped with a message when pnpm is absent.

Release builds (`scripts/package.ps1`) require pnpm and fail with a clear message if it is
missing, because the SPA must be embedded.

## 5. Coverage and gates

- Every endpoint in `web-api.md` has at least one integration test for success and one for
  each auth failure class (no session, bad CSRF/Origin, step-up where required).
- Every `WebCall` has an app-side mapping test.
- Every page has a component test and an axe check; every phase has a Playwright spec.
- A package is done only when its tests pass in `scripts/check.ps1` (with pnpm present and
  `-E2E`) and the BE tests pass without pnpm.
