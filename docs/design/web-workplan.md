# Web UI work plan

Decided by ADR-0045. API in `docs/design/web-api.md`, tests in
`docs/design/web-test-plan.md`. One package per worker. `WEB-0` lands first; after it, every
other package can run in parallel because each one owns its own files.

## Dependency graph

```
WEB-0 skeleton (proto v2, peeper-web crate, app web_host + web_api dispatcher, web/ scaffold, check.ps1)
  |-- WEB-1 auth & security hardening        (W1)
  |-- WEB-2 live video + PTZ                 (W2)
  |-- WEB-3 settings, cameras admin, accounts, updates (W3)
  |-- WEB-4 presets, schedule, detection, area (W4)
  |-- WEB-5 alarms, notifications, playback  (W5)
  |-- WEB-6 talk (optional)                  (W6, needs WEB-2 for the camera view)
  `-- WEB-7 desktop Settings "Web access" page + packaging (needs WEB-1 for the password API)
```

Soft dependencies (can start in parallel against the fake app; merge after the named
package): WEB-6 after WEB-2, WEB-7 after WEB-1. WEB-5 reuses the WHEP client from WEB-2 for
SD/cloud playback; until WEB-2 merges it uses the HLS fallback component from WEB-0.

## Shared ownership rules

- **Extension points made in WEB-0** so packages never edit the same file:
  - Proto: `src/camdeck-mcp-proto/src/web/` has one file per phase (`core.rs`, `live.rs`,
    `admin.rs`, `presets.rs`, `playback.rs`, `talk.rs`). `WebCall`/`WebReply`/`WebEvent`
    are assembled in `web/mod.rs` from per-phase enums (`WebCall::Live(LiveCall)`, ...),
    with `#[serde(untagged)]` wrappers flattened so the wire format in `web-api.md` is
    unchanged. Each package edits only its phase file. WEB-0 creates all files with the
    calls already listed in `web-api.md` section 10, as stubs returning `Unsupported`.
  - App: `src/camdeck-app/src/web_api/` with `mod.rs` (dispatcher, WEB-0) and one file per
    phase (`live.rs`, `admin.rs`, `presets.rs`, `playback.rs`, `talk.rs`), each a
    `fn plan(app, call) -> Result<Plan, Failure>`.
  - peeper-web: `src/peeper-web/src/routes/` with one module per phase, mounted by
    `routes/mod.rs` (WEB-0) as `Router::merge(live::router())` etc.
  - SPA: `web/src/pages/<page>/` per page; `web/src/routes.ts` (WEB-0) already lists every
    page with a lazy import of a placeholder that each package replaces.
  - Types: `web/src/api/types/<phase>.ts` and fixtures
    `web/tests/fixtures/api/<phase>/`.
  - Locales: `web/src/i18n/<phase>.en.json`, `<phase>.vi.json`.
  - Tests: per-phase files as listed in the test plan.
- Only WEB-0 edits `Cargo.toml` (workspace), `deny.toml`, `scripts/check.ps1`,
  `web/package.json`, `pnpm-lock.yaml`, `src/camdeck-app/src/lib.rs`/`main.rs` wiring and
  `src/camdeck-config/src/model.rs` (`WebConfig`). A later package that needs a new crate or
  npm dependency asks the coordinator; the coordinator adds it in a small follow-up commit
  on WEB-0's branch or merges it in order.
- Every package: conventional commits, the repo's trailer rule, no real accounts, no real
  cameras, no files under `E:\Applications\Peeper`.

## WEB-0: skeleton (blocks all others)

**Owns**

- `src/camdeck-mcp-proto/src/web/**` (all phase files as stubs), `PROTOCOL = 2`, new
  `ErrorCode`s, `SecretString` wire type with redacting `Debug`.
- `src/peeper-web/**` (new crate): `main.rs` (stdin token, config from app), `link.rs`
  (request + event connections, reconnect, owner check), `server.rs` (axum, listeners on
  loopback HTTP only for now), `routes/mod.rs` + empty phase modules, `error.rs` (error
  model), `spa.rs` (rust-embed + stub page), `events.rs` (SSE hub with replay buffer),
  `mock/` (feature `mock`, `FakeApp`, `/__mock/*`), `tests/support/`.
- `src/camdeck-app/src/web_host.rs` (pipe server, client image check, spawn token, Job
  Object, supervisor) and `src/camdeck-app/src/web_api/mod.rs` + phase stubs; wiring in
  `lib.rs`/`main.rs`; `[web]` config in `camdeck-config` (`WebConfig`, default disabled).
- `web/` scaffold: `package.json`, `pnpm-lock.yaml`, `vite.config.ts`, `tsconfig.json`,
  eslint/prettier config, `index.html`, `src/main.tsx`, `src/app.tsx` (shell, router,
  auth guard), `src/api/client.ts` (fetch wrapper, CSRF header, error model, SSE client),
  `src/api/types/core.ts`, `src/routes.ts`, placeholder pages, `src/ui/` base components
  (button, field, dialog, toast, layout) with brand tokens, `src/test/` (MSW, render
  helper, axe helper), `playwright.config.ts`, `e2e/smoke.spec.ts`, `.gitignore` entries.
- `Cargo.toml` (workspace member), `deny.toml` (ADR-0045 section 13), `scripts/check.ps1`
  (steps in the test plan section 4), `scripts/check-deps*` rule, `.gitignore`.

**Acceptance**

- `GET /api/session` through the real pipe returns `authenticated: false`; `/api/system`
  returns data from `FakeApp` after a test login with a fixed hash.
- Proto round-trip tests for every variant; MCP v1 tests still pass.
- `web_host` tests from test plan 2.3 (token, DACL, image check stub, supervisor backoff).
- `tests/web_pipe.rs` passes on Windows.
- `pnpm test`, `pnpm build`, `pnpm size`, and Playwright `smoke.spec.ts` (login page loads,
  axe clean) pass; `check.ps1` prints the SKIPPED line when pnpm is removed from `PATH`.
- `cargo tree -p camdeck-app` contains no `axum`, `hyper`, `rustls`, `rcgen`, `argon2`.

## WEB-1: auth and security hardening (W1)

**Depends on** WEB-0.

**Owns** `src/peeper-web/src/auth/**` (argon2 verify, sessions, rate limit, step-up),
`src/peeper-web/src/net/**` (adapter enumeration, bind policy, peer filter, Host
allow-list, `NotifyIpInterfaceChange`, MagicDNS lookup), `src/peeper-web/src/tls.rs` (rcgen,
rustls config, `StoreTls`), `src/peeper-web/src/headers.rs` (CSRF/Origin/security headers
middleware), `src/peeper-web/tests/w1_auth.rs`; app side
`src/camdeck-app/src/web_api/core.rs` (password set/clear, `AuthChanged`, TLS material in
`SecretStore`); `web/src/pages/login/**`, `web/src/ui/step-up/**`, `web/e2e/auth.spec.ts`.

**Acceptance** All of test plan 2.4 (auth, sessions, rate limit, bind policy, Host, Origin,
CSRF, headers, TLS) and `w1_auth.rs`; `auth.spec.ts` and Login component tests; HTTPS
listener on a LAN address in an integration test with a fake adapter list.

## WEB-2: live video and PTZ (W2)

**Depends on** WEB-0.

**Owns** `src/camdeck-mcp-proto/src/web/live.rs`, `src/camdeck-app/src/web_api/live.rs`
(camera list, snapshot, `StreamSource`, PTZ with generation counter, quick controls,
recording, audio, retry, live quality), `src/peeper-web/src/routes/live.rs`,
`src/peeper-web/src/media/**` (MediaMTX child, config writer, API client, auth callback,
WHEP/HLS proxy, idle stop), `src/peeper-web/tests/w2_live.rs`, `tools/mediamtx/` pin file
update (version + SHA-256) for packaging; `web/src/pages/live/**`, `web/src/media/**`
(WHEP client, HLS fallback via native HLS or `hls.js` light build, snapshot fallback),
`web/src/pages/live/ptz/**`, `web/src/api/types/live.ts`, `web/e2e/live.spec.ts`,
`web/e2e/mobile.spec.ts`.

**Acceptance** `w2_live.rs` (no credentials or RTSP URLs anywhere in responses), app
mapping tests for every live call, Live/PTZ component tests incl. keyboard PTZ,
`live.spec.ts`, `mobile.spec.ts`; MediaMTX config writer tests; manual check of WebRTC over
LAN and Tailscale with a developer-owned test camera.

## WEB-3: settings, cameras admin, accounts, updates (W3)

**Depends on** WEB-0 (step-up UI from WEB-1 is used through the shell's generic
`step_up_required` handler, so no hard dependency).

**Owns** `src/camdeck-mcp-proto/src/web/admin.rs`, `src/camdeck-app/src/web_api/admin.rs`
(settings patch with all-or-nothing validation, camera configs with secrets to
`SecretStore`, layout, bridges and login flow events, updates, maintenance, night vision,
verification code), `src/peeper-web/src/routes/admin.rs`,
`src/peeper-web/tests/w3_admin.rs`; `web/src/pages/settings/**`,
`web/src/pages/cameras/**`, `web/src/pages/accounts/**`, `web/src/pages/about/**`
(updates), `web/src/api/types/admin.ts`, `web/e2e/settings.spec.ts`,
`web/e2e/admin.spec.ts`.

**Acceptance** `w3_admin.rs`; app mapping tests for every admin call incl. `Forbidden` for
`mcp.*`/`web.*`; config written after a camera add contains no password; component tests
for the forms and the login-flow renderer; `settings.spec.ts`, `admin.spec.ts`. Bridge
tests use the existing fake bridge, never a real vendor.

## WEB-4: presets, schedule, detection, area (W4)

**Depends on** WEB-0.

**Owns** `src/camdeck-mcp-proto/src/web/presets.rs`,
`src/camdeck-app/src/web_api/presets.rs` (presets, schedule validation shared with the
desktop editor, detection config, area read/save as one save with conflict detection),
`src/peeper-web/src/routes/presets.rs`, `src/peeper-web/tests/w4_presets.rs`;
`web/src/pages/presets/**` (preset list + schedule editor), `web/src/pages/detection/**`
(settings + area editor canvas over a snapshot), `web/src/api/types/presets.ts`,
`web/e2e/presets.spec.ts`.

**Acceptance** `w4_presets.rs`; app tests for schedule/area validation and the area
`Saved` reply; area editor component tests (pointer, touch, keyboard, fill, bounds);
schedule editor tests (field errors on the right row); `presets.spec.ts`; axe clean on
both pages.

## WEB-5: alarms, notifications, playback (W5)

**Depends on** WEB-0. Uses WEB-2's WHEP client when merged, HLS fallback before.

**Owns** `src/camdeck-mcp-proto/src/web/playback.rs`,
`src/camdeck-app/src/web_api/playback.rs` (alarm list/paging, picture bytes, read state,
notification config, playback days/segments/events, sessions, clip id -> path map,
playback snapshot), `src/peeper-web/src/routes/playback.rs` (incl. Range file serving and
the root check), `src/peeper-web/tests/w5_playback.rs`; `web/src/pages/alarms/**`,
`web/src/pages/notifications/**`, `web/src/pages/playback/**`,
`web/src/api/types/playback.ts`, `web/e2e/alarms.spec.ts`, `web/e2e/playback.spec.ts`,
the test MP4 generator `web/tests/fixtures/media/`.

**Acceptance** `w5_playback.rs` (Range `206`/`416`, path traversal refused), app mapping
tests, component tests for alarms, notifications (incl. DND), calendar and timeline;
`alarms.spec.ts`, `playback.spec.ts`. No vendor picture URL ever appears in a response.

## WEB-6: talk (W6, optional)

**Depends on** WEB-0; merge after WEB-2 (button lives in the camera view).

**Owns** `src/camdeck-mcp-proto/src/web/talk.rs`, `src/camdeck-app/src/web_api/talk.rs`
(talk start/frames/stop into the ADR-0017 pipeline, desktop wins),
`src/peeper-web/src/routes/talk.rs` (WebSocket), `src/peeper-web/tests/w6_talk.rs`;
`web/src/media/talk/**` (AudioWorklet, G.711 encoder), `web/src/pages/live/talk-button.tsx`.

**Acceptance** `w6_talk.rs`; G.711 encoder unit tests against known vectors; talk button
component test; manual test on Android Chrome and iOS Safari with a developer-owned
camera. If the backchannel cannot be fed from the pipe within the frame budget, the
package ends with a written finding and the button stays hidden.

## WEB-7: desktop "Web access" settings and packaging

**Depends on** WEB-0; merge after WEB-1.

**Owns** the desktop Settings section for the Web UI in `camdeck-app` (a new file
`src/camdeck-app/src/ui/settings/web.rs` and its `Msg` variants in a new
`WebSettingsMsg` enum in `src/camdeck-app/src/web_settings.rs`): enable switch (disabled
until a password is set), set/change/clear password, interfaces checkboxes with the
resolved addresses, port, HTTPS mode, certificate fingerprint + QR, regenerate
certificate, `tailscale serve` help text, "Sign out everywhere"; locale strings for it;
`scripts/package.ps1` changes (build SPA, embed, ship `peeper-web.exe` and `mediamtx.exe`,
notices); the release checklist entry.

**Acceptance** egui unit tests for the section (same style as existing settings tests);
password set writes only to `SecretStore`; enable without password is impossible; a
package dry run lists `peeper-web.exe`, `mediamtx.exe` and notices; installed size and idle
RSS recorded in the PR notes.

## Order of merging

1. WEB-0.
2. WEB-1, WEB-2, WEB-3, WEB-4, WEB-5 in any order (no shared files).
3. WEB-7 after WEB-1; WEB-6 after WEB-2.
4. Final: one integration pass runs `scripts/check.ps1 -E2E` on the merged branch and the
   manual checks in test plan 3.5.
