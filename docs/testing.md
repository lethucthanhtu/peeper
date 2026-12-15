# Testing process

Peeper has automated test layers for both the **backend** (Rust core, media, LAN/ONVIF, bridges,
helpers, mobile engine, MCP server inside Peeper) and the **frontend** (the desktop egui shell in
`src/camdeck-app/src/ui/` and the web SPA in `web/`). Every change adds tests at the lowest layer
that can catch the bug, and no test may touch a real camera, a real vendor cloud, or real
credentials.

See [process.md](process.md) for the branch/review/release workflow and
[adr/0009-test-harness.md](adr/0009-test-harness.md) for the original backend harness decisions.

## Test layers

From fastest and most numerous to slowest and broadest:

| Layer | Scope | Tooling | Where it lives | Runs in `check.ps1` |
|-------|-------|---------|----------------|---------------------|
| **Unit (BE)** | Pure logic, state reducers, parsers, geometry, schedulers, i18n, config validation | `cargo nextest` (`#[cfg(test)]`) | Next to the code in `src/*/` | Yes |
| **Integration (BE)** | I/O boundaries: bridge supervisor, ONVIF SOAP, RTSP/FFmpeg decode & record, WS-Discovery, 32-bit helpers, MCP over local HTTP | `cargo nextest`, `camdeck-bridge-fake`, `wiremock`, MediaMTX + FFmpeg `testsrc` | `tests/` (`camdeck-tests`), crate `tests/` | Yes |
| **Bridge conformance** | Wire contract (`camdeck-bridge/1`, `bridge-protocol.md` §13) against real bridge binaries | `camdeck-bridge-conformance` + `fixtures/fake.json` | `src/camdeck-bridge-testkit`, `src/camdeck-bridge-*/` | Yes |
| **Desktop FE — egui UI** | Real egui screens driven headlessly through AccessKit (roles, names, clicks, focus, keyboard, text input) + layout/overflow checks | `egui_kittest` (`0.37.0`, default features off — no `wgpu`), headless `egui::Context` | `src/camdeck-app/tests/ui_*.rs`, `src/camdeck-app/src/ui/*/layout_tests.rs` | Yes (via `nextest`) |
| **Web FE — unit & component** | Components, hooks, stores, API client mocks, role/label queries | Vitest + Testing Library (`pnpm -C web test`) | `web/src/**/*.test.ts(x)` | Yes (when `web/package.json` and `pnpm` exist) |
| **Web FE — E2E** | Full browser journeys against mocked/local backend | Playwright (`pnpm -C web e2e`) | `web/e2e/**/*.spec.ts` | Opt-in (`-E2E`) |
| **Accessibility (automated)** | Every visible interactive widget has an accessible name and role; colour contrast; keyboard paths; web ARIA/role queries | `egui_kittest::Harness::check_accessibility`, `ui::theme` contrast tests, Testing Library / Playwright | Desktop UI tests & Web tests | Yes |
| **Accessibility (manual)** | Screen-reader announcements, focus order, high-contrast/theme legibility | Windows Narrator (`Win+Ctrl+Enter`) | Checklist below | Before UI/a11y releases |
| **Release & hardware** | MSI install/upgrade/uninstall, GPU D3D11VA device loss, RAM/startup perf gate, real-camera smoke | `scripts\installer-smoke.ps1`, `CAMDECK_FAULT=device_lost_after=N`, perf gate, manual checklist | `scripts/`, `docs/process.md` | Release / manual |

### Desktop FE — egui UI tests (`egui_kittest`)

Desktop UI tests run completely headlessly on Windows with no OS window and no GPU:

- `camdeck-app` depends on `egui_kittest = "0.37.0"` as a dev-dependency with default features
  (`[]` — no `wgpu`, no `egui-wgpu`, no `snapshot`), matching `eframe`/`egui` `0.37.0` in
  `Cargo.lock` and respecting the `wgpu` ban in `deny.toml`.
- Tests live in `src/camdeck-app/tests/ui_*.rs` (starting with
  `src/camdeck-app/tests/ui_accesskit.rs`) so they exercise the public `camdeck_app::ui` surface
  without modifying production modules.
- Each test installs the real theme (`theme::install(ctx)`), renders real UI screens, queries
  controls through the AccessKit tree (`kittest::Queryable`: `get_by_role_and_label`,
  `get_by_role`, `get_all_by_role_and_label`), drives interactions (`.click()`, `.focus()`,
  `.set_text_value_accesskit(...)`, `harness.key_press(...)`), applies emitted `Msg`s through
  `state::update`, and asserts both application state and updated AccessKit state (`label()`,
  `toggled()`).
- `egui_kittest` enables two built-in guards by default on settled frames:
  1. **Accessibility check** (`check_accessibility`): fails if any visible interactive widget has
     no accessible name. Do not disable it unless a test documents a known pre-existing gap to fix.
  2. **Missing-glyph check** (`MissingGlyphPolicy::Panic`): panics when a glyph is absent from the
     loaded font set. Note that headless `egui::Context` loads only egui's bundled `Ubuntu-Light`
     font (without `eframe`'s `system_fonts` provider), which lacks Vietnamese diacritics; tests
     that render Vietnamese copy (such as the `"Tiếng Việt"` button in Settings) opt out with
     `.allow_missing_glyphs()`.
- Screens that call `ctx.request_repaint_after(...)` on every frame (for example
  `preset_schedule::show_body`'s 30 s clock tick) should be driven with `harness.run_steps(n)`
  rather than `harness.run()`.
- Layout-geometry tests that inspect painted `egui::Shape` rectangles (clipping, card overflow,
  control/text overlap across `Lang::Vi`/`Lang::En`, `Dark`/`Light`, narrowest and default dialog
  widths) live alongside the module they inspect, such as
  `src/camdeck-app/src/ui/settings/layout_tests.rs`.

### Web FE — Vitest and Playwright

The web SPA under `web/` uses `pnpm` (no global installs; `web/node_modules` is gitignored):

- **Unit and component tests (`pnpm -C web test`)**: Vitest + Testing Library. Query elements by
  accessible role and label (`getByRole`, `getByLabelText`) rather than CSS selectors or test IDs.
  Mock HTTP/WebSocket calls deterministically (no live backend required).
- **E2E tests (`pnpm -C web e2e`)**: Playwright tests run against a local/mocked backend. Keep
  Playwright browsers on the **E: drive**:
  ```powershell
  $env:PLAYWRIGHT_BROWSERS_PATH = 'E:\Applications\CargoTarget\camdeck\pw-browsers'
  ```
- `scripts\check.ps1` runs `web` automatically when `web/package.json` exists and `pnpm` is on
  `PATH`; otherwise it prints `skip: web (no web/ or no pnpm)`. Playwright E2E is off by default
  and enabled with `scripts\check.ps1 -E2E`.

### Accessibility checks and manual Narrator checklist

Automated checks catch missing names, broken roles, bad contrast, and broken keyboard reducers on
every run, but they do not replace listening to a real screen reader. Run this manual Windows
Narrator checklist before any release that touches desktop UI, dialogs, navigation, or custom
widgets:

1. Build and launch `peeper.exe` from the debug or release package layout (`scripts\package.ps1`).
2. Turn on Windows Narrator (`Win+Ctrl+Enter`) and open Narrator Speech History if helpful.
3. **Keyboard-only navigation (no mouse)**:
   - Press `Tab` / `Shift+Tab` across the title bar, left rail, camera list, and grid header.
   - Confirm every focused control has a visible focus ring in both Dark and Light themes.
   - Confirm Narrator announces a meaningful name, role (button, tab, switch, text field, check box),
     and current state (checked/unchecked, selected, disabled).
4. **Dialogs and focus restoration**:
   - Open Settings, switch sections in the left rail, toggle switches, edit a folder path, and
     press `Escape` to close. Confirm focus returns cleanly and no focus trap remains.
   - Open Preset Schedule, move through the master switch, time field, preset number, weekday chips
     (full weekday name announced, pressed state clear), Run now, and Remove.
   - Open the Detection Area editor, tab to the grid canvas, confirm Narrator reads the grid name,
     marked cell total, and cursor row/column; move with Arrow keys, toggle with `Space`, mark all
     with `A`, and confirm the announcement updates.
5. **Languages**:
   - Switch between Vietnamese (`Tiếng Việt`) and English in Settings -> Appearance and spot-check
     that Narrator labels match the chosen language with no untranslated keys or missing glyphs.
6. Turn off Narrator (`Win+Ctrl+Enter`).

## What each change type must add

| Change type | Required tests |
|-------------|----------------|
| Core domain types, state reducer (`state::update`), config parsing, i18n, pure helpers | Unit tests (`#[cfg(test)]`) covering normal, boundary, and error paths. |
| LAN / ONVIF / RTSP / FFmpeg / bridge host / MCP protocol / filesystem I/O | Unit tests for parsing + integration tests in `tests/` using `wiremock`, `camdeck-bridge-fake`, MediaMTX, or `TempDir`. |
| New bridge or bridge capability change | Unit tests, `fixtures/fake.json` update, `camdeck-bridge-conformance` green, plus helper crate tests if the bridge ships a helper. |
| Desktop egui UI (new control, dialog, keyboard flow, AccessKit name/role) | `egui_kittest` test in `src/camdeck-app/tests/ui_*.rs` driving the widget via AccessKit (role/label query, interaction, state assertion). Add/extend layout tests when changing card/dialog geometry. |
| Desktop UI custom widget or major dialog redesign | Above + manual Windows Narrator spot-check before merge/release. |
| Web SPA (`web/`) component, hook, store, or API client | Vitest test (`web/src/**/*.test.ts(x)`) querying by accessible role/label. |
| Web SPA user journey, routing, or auth flow | Above + Playwright E2E spec (`web/e2e/**/*.spec.ts`). |
| Bug fix (any layer) | A regression test at the lowest layer that fails before the fix and passes after. |
| Docs, comments, or pure formatting | No new test required; `scripts\check.ps1` must still pass (including `typos`). |

## How to run each layer locally

Every PowerShell session that runs Cargo must dot-source `scripts\env.ps1` first so `CARGO_HOME`,
`RUSTUP_HOME`, `CARGO_TARGET_DIR`, `TMP`, and `FFMPEG_DIR` stay on `E:`:

```powershell
. .\scripts\env.ps1
```

| What to run | Command |
|-------------|---------|
| Full local CI gate (default, no Playwright E2E) | `.\scripts\check.ps1` |
| Full local CI gate including Playwright E2E | `.\scripts\check.ps1 -E2E` |
| All workspace unit + integration tests (excl. bridges & mobile) | `cargo nextest run --workspace --all-features --exclude camdeck-mobile --exclude camdeck-bridge-ezviz --exclude camdeck-bridge-imou` |
| Desktop egui AccessKit UI tests only | `cargo nextest run -p camdeck-app --test ui_accesskit` |
| Desktop egui layout tests only | `cargo nextest run -p camdeck-app settings::layout_tests` |
| Single Rust test by filter | `cargo nextest run -p <crate> <filter>` |
| Single bridge crate (with conformance) | `$env:CAMDECK_REQUIRE_CONFORMANCE='1'; cargo nextest run -p camdeck-bridge-ezviz --all-features` |
| Bridge conformance binary directly | `& "$env:CARGO_TARGET_DIR\debug\camdeck-bridge-conformance.exe" --bridge "$env:CARGO_TARGET_DIR\debug\bridges\ezviz\camdeck-bridge-ezviz.exe" --fixture src\camdeck-bridge-ezviz\fixtures\fake.json` |
| Mobile engine crate (isolated TLS provider) | `cargo nextest run -p camdeck-mobile` |
| 32-bit bridge helper tests | `cargo test --manifest-path helpers\ezviz-cas\Cargo.toml --target i686-pc-windows-msvc` |
| Web FE unit/component tests & build | `pnpm -C web install --frozen-lockfile; pnpm -C web test; pnpm -C web build` |
| Web FE Playwright E2E | `$env:PLAYWRIGHT_BROWSERS_PATH='E:\Applications\CargoTarget\camdeck\pw-browsers'; pnpm -C web e2e` |
| 2D map screenshots for the UI output check ([map2d-output-check](design/map2d-output-check.md)) | `$env:MAP_SHOTS_DIR='<folder>'; cargo test -p camdeck-app --features map-shots --lib render_map_shots -- --ignored` |
| Licence, ban, advisory & dependency-shape checks | `.\scripts\deny.ps1; cargo audit; .\scripts\check-deps.ps1` |
| Live sync test against a local Supabase stack | `.\scripts\sync-live-test.ps1` |

### Live sync test

`scripts\sync-live-test.ps1` checks the sync client against a real Supabase stack (GoTrue,
PostgREST and the repo's migrations) that runs on this PC only. It needs Podman with a running
machine (it exits with code 4 and starts nothing if the machine is stopped) and `npx`. It copies
`supabase\` to a scratch folder under `$env:CARGO_TARGET_DIR\sync-live`, starts a reduced local
stack, and runs the ignored tests in `camdeck-app` `cloud::live_tests`. The test signs up fresh
throwaway users on every run: two devices of one account push, pull, edit and delete sealed camera
records, unlock the account key from the Easy escrow, and check that another user reads nothing and
that a signed-out token is refused. The stack URL and key reach only the `cargo test` child
process, as `PEEPER_TEST_SYNC_URL` and `PEEPER_TEST_SYNC_KEY`; the test refuses any host that is
not loopback.
The script always stops the stack and writes a PASS/FAIL table to
`$env:CARGO_TARGET_DIR\sync-live\last-run.md`. It never touches a hosted project.

### Bridge sign-in sync on two devices

A manual check of [ADR-0083](adr/0083-sync-cloud-bridge-sign-ins.md) before a release that
touches it. Use two clean Windows installs (two PCs or two Windows Sandbox runs) signed in to one
throwaway Peeper account. In notes, issues and screenshots use fake values only
(`user@example.com`, `FAKE-PASSWORD`, `fake-app-id`, `fake-app-secret`); type a real test account
only into the app.

1. **New device signs in.** On device A, with **Sync camera passwords** on, sign in to EZVIZ and
   Imou in **Settings > Accounts & bridges**. On device B, sign in to the Peeper account. Within
   one sync round, B lists both cloud accounts and their cameras play, with no password typed on B.
2. **EZVIZ code path.** When EZVIZ asks B for an SMS code or a CAPTCHA, the bridges dialog opens
   with a banner, once. Enter the code; the account signs in. If the automatic sign-in fails, B
   shows **Sign in** with the fields filled in and does not retry by itself.
3. **Imou token collision.** After B signs in to Imou, check that A's Imou cameras still play
   (wait at least one token refresh). Note the result; if A goes Offline, record it in the ADR's
   open risks.
4. **Easy and Strict.** Run steps 1 to 3 on an Easy account and on a Strict account. With **Sync
   camera passwords** off on A, B gets no cloud account and asks for a sign-in.
5. **Delete synced data.** On B, press **Delete synced data**. The synced sign-ins are gone from
   B's credential store, B's vendor sessions that are already signed in keep working, and A is
   unchanged. Signing out of EZVIZ on B does not sign A out.
6. Check that the app log on both devices holds no password, appSecret or code.

## What `scripts/check.ps1` runs

`scripts\check.ps1` is the single local and CI gate (compatible with Windows PowerShell 5.1 and
pwsh 7; stops at the first failure). Its steps run in this exact order:

1. **fmt** — `cargo fmt --all -- --check`
2. **clippy** — `cargo clippy --workspace --all-targets --all-features -- -D warnings`
3. **typos** — spell check using `_typos.toml`
4. **machete** — unused dependency check (`cargo machete src tests helpers`)
5. **check bridge without host** — `cargo check -p camdeck-bridge --no-default-features`
6. **build test binaries** — builds `camdeck-bridge-testkit` + `camdeck-app`,
   then each discovered bridge crate in its own `cargo build` (ADR-0012 keeps `peeper.exe` free of
   TLS; the MCP HTTP server runs inside `peeper.exe`, so there is no separate MCP build)
7. **helper fmt/clippy/test/build** — checks and builds every bridge helper workspace on its target
   triple (e.g. `ezviz-cas.exe` on `i686-pc-windows-msvc`)
8. **package layout (debug)** — `scripts\package.ps1 -Profile debug -NoBuild`
9. **per-bridge conformance** — runs `camdeck-bridge-conformance.exe` against each bridge binary
   using its `fixtures/fake.json`
10. **nextest (workspace)** — `cargo nextest run --workspace --all-features --exclude camdeck-mobile`
    (excluding bridge crates), with `CAMDECK_REQUIRE_HELPER=1` (includes `camdeck-app`'s
    `egui_kittest` UI tests and `tests/` integration tests)
11. **nextest camdeck-mobile** — `cargo nextest run -p camdeck-mobile` (isolated per ADR-0043)
12. **nextest (per bridge)** — `cargo nextest run -p <bridge> --all-features` with
    `CAMDECK_REQUIRE_CONFORMANCE=1`
13. **deny** — `scripts\deny.ps1` (`cargo deny check` with bridges and `camdeck-mobile` injected
    into the `rustls` wrappers list)
14. **audit** — `cargo audit`
15. **check-deps** — `scripts\check-deps.ps1` (dependency-shape invariants and UI colour-token
    rules)
16. **third-party notices** — verifies `THIRD_PARTY_NOTICES.md` and confirms the bundled FFmpeg
    build does not use `--enable-gpl`
17. **web** — if `web/package.json` exists and `pnpm` is on `PATH`, runs
    `pnpm -C web install --frozen-lockfile`, `pnpm -C web test`, and `pnpm -C web build`;
    otherwise prints `skip: web (no web/ or no pnpm)`
18. **web e2e** *(only with `-E2E` and when `web/` + `pnpm` are present)* — runs `pnpm -C web e2e`

A run passes only when it prints `All checks passed.` with exit code 0.

## Fuzzing

Hand-written parsers of untrusted bytes (bridge pipe frames, vendor JSON, the EZVIZ stream, config
and Studio imports, ONVIF and WS-Discovery XML, the MCP pipe, media NAL/ADTS/record readers) have two
checks, both fed by the same entry points:

| Check | Where | When it runs |
|-------|-------|--------------|
| Deterministic corpus test (empty, truncated, huge length fields, deep nesting, invalid UTF-8, giant numbers, plus a seeded xorshift byte loop) | `tests/parser_corpus.rs` of each crate | Every `cargo test` on stable. |
| `cargo-fuzz` target | `fuzz/fuzz_targets/*.rs` (own workspace, not part of the root one) | By hand, on nightly. |

A new parser of untrusted input needs a corpus test and, where it is reachable as a pure function, a
fuzz target. Private parsers get a `#[doc(hidden)] pub` hook (`exercise_*` or a `fuzz_support` module)
that only calls them and drops the result. A crash found by a fuzz run becomes a regression unit test
first, then a `fix(security): ...` commit.

```powershell
. .\scripts\env.ps1
cargo install cargo-fuzz        # once; needs the nightly toolchain
cargo +nightly fuzz list
cargo +nightly fuzz run fuzz_onvif -- -max_total_time=90
```

On Windows MSVC AddressSanitizer is required: with `-s none` the link fails on the missing
`__start___sancov_pcs` symbols. ASan binaries (and the `ffmpeg-sys-next` build script they pull in for
`camdeck-media`) need `clang_rt.asan_dynamic-x86_64.dll` on `PATH`; it sits in
`<VS Build Tools>/VC/Tools/MSVC/<version>/bin/Hostx64/x64`.

Corpus entries and crash artifacts stay local (`.gitignore`); `fuzz/corpus/<target>/seed-*` are tiny
hand-made fake inputs, never real device data. Re-run a crash with
`cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<file>`.

## Naming and fixture rules

### No secrets, no real camera data

- **Never** put real passwords, verification codes, cloud tokens, `appKey`/`appSecret`, real device
  serial numbers, real account emails/phones, real picture URLs, CAPTCHAs, or real LAN IPs in test
  code, snapshots, logs, or fixture files.
- Use `InMemorySecretStore` (from `camdeck-core` with `test-support`) instead of Windows Credential
  Manager in automated tests.
- Use RFC 5737 documentation IP addresses (`192.0.2.x`, `198.51.100.x`, `203.0.113.x`) or loopback
  (`127.0.0.1`) for synthetic cameras and mock servers.
- Strip every credential and identifier from SOAP/HTTP/config fixtures before committing them.
  Committed fixtures live under `tests/fixtures/` (ONVIF XML, synthetic media generated by
  `scripts\gen-media-fixtures.ps1`, `fake-account.json`, sanitized Studio files) and
  `src/camdeck-bridge-*/fixtures/fake.json`.

### File and test names

- **Rust unit tests**: `#[cfg(test)] mod tests` in the module under test. Name functions as
  plain behaviour sentences in `snake_case` (e.g.
  `space_toggles_the_cell_under_the_cursor_and_a_marks_all`).
- **Rust integration tests**: `tests/<subsystem>.rs` (e.g. `tests/bridge_supervisor.rs`,
  `tests/onvif_ptz.rs`, `tests/media_rtsp.rs`).
- **Desktop egui UI tests**: `src/camdeck-app/tests/ui_<area>.rs` for AccessKit interaction tests;
  `<module>/layout_tests.rs` for internal layout geometry tests.
- **Web FE tests**: `web/src/**/*.test.ts` / `*.test.tsx` for Vitest; `web/e2e/**/*.spec.ts` for
  Playwright.
- **Process-global UI state**: `i18n::set_lang` and `theme::set_mode` are process-wide. Nextest
  runs one process per test, but every UI test that changes them must still restore defaults via a
  `Drop` guard so `cargo test` also stays isolated.

## Flake policy

A flaky test is a bug, not background noise.

1. **Design out nondeterminism**:
   - Never synchronize with arbitrary `sleep` calls. Use `FakeClock`, `tokio::time::pause`, bounded
     channels/notifies, `egui_kittest::Harness::run()` / `run_steps()`, and Playwright's
     auto-waiting locators.
   - Bind mock servers to ephemeral loopback ports (`127.0.0.1:0`), write files only inside
     `tempfile::TempDir`, and never depend on external internet access or wall-clock time zones.
   - Keep `check.ps1` free of blanket retry loops that hide intermittent failures.
2. **Reproduce before fixing**:
   - Rust: `cargo nextest run --stress-count 20 -p <crate> <test_name>`
   - Playwright: `pnpm -C web e2e -- --repeat-each=10 <spec>`
3. **Quarantine rule**:
   - Fix the root cause on the spot whenever possible.
   - If a flake genuinely blocks unrelated work, you may temporarily mark it `#[ignore = "flake: <reason>, tracking <issue/date>"]`
     (or `test.fixme(...)` in Playwright) only with a documented root-cause note and an owner.
     Quarantined tests must be fixed or removed before the next release — never silently left
     ignored.
4. **Skip discipline**:
   - Tests that need optional external assets (`ezviz-cas`, MediaMTX, `yolox_nano.onnx`) must print
     a clear skip notice when absent and **fail** when their require flag is set
     (`CAMDECK_REQUIRE_HELPER=1`, `CAMDECK_REQUIRE_CONFORMANCE=1`, `CAMDECK_REQUIRE_MODEL=1`).
     `scripts\check.ps1` enables `CAMDECK_REQUIRE_HELPER=1` and `CAMDECK_REQUIRE_CONFORMANCE=1` so
     those layers cannot silently skip in CI.
