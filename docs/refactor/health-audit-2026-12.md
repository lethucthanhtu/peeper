# CamDeck / Peeper code health audit (2026-12)

**Status:** read-only audit. No source code was changed.
**Base commit:** `9a72f21 chore(release): bump version to 0.2.0`, branch `lethucthanhtu/health-audit`.
**Purpose:** input for the "untangle" refactor and the upcoming full UI redesign.
**Method:** Cargo.toml and `use` scans, line and function size scans (production code only, the inline `#[cfg(test)]` block is excluded), pattern greps, and `cargo clippy --workspace --all-targets -- -W clippy::pedantic` (counts only, nothing fixed).
**Caveat:** numbers come from scripts and regexes. Treat counts as +/- a few percent. All `file:line` references are at the base commit.

`docs/refactor/untangle-plan.md` (2026-11-24) is partly stale. It is checked against the code in section 8.

---

## 0. Summary: top findings

1. **`camdeck-app` is 44.7k of the 113.7k lines of Rust (39%) and its layers are tangled.** `state`, `ui` and `composition` import each other (section 2.2). The redesign cannot start cleanly until `ui` is cut off from `composition` and from the `camdeck_bridge`, `camdeck_lan`, `camdeck_media` and `camdeck_config` types.
2. **Two god functions drive the app.** `AppState::update` is 1,061 lines with 105 `Msg` arms (`state.rs:1069`). `composition::apply` is 692 lines (`composition/mod.rs:252`). The 3,814-line `state.rs` holds the Msg enum, the Effect enum, the state and about 1,600 lines of tests.
3. **The ezviz and imou bridges are copy-paste siblings.** `session.rs` is 57% similar (418 matching lines), `rpc.rs` 65% (253 lines) and `main.rs` 83%. This should move into `camdeck-bridge-sdk`, which is only 485 production lines today.
4. **Windows-only code has traits in some places and none in others.** `RunKey`, `Http`, `Spawner`, `DeviceFactory`, `AudioSink`, `Microphone` and `SecretStore` are real seams. `single_instance`, `notify_toast`, named pipes, the job object, the keyring backend and the D3D11 decode path are not behind a trait. `camdeck-config` hard-depends on `windows-native-keyring-store`.
5. **Error handling is mostly good but silent.** There are only 12 non-test `unwrap`/`expect`/`panic` sites, but 144 `let _ =` and 162 `.ok()` in production code. Some swallow real failures (PTZ stop, secret delete, probe, channel sends).
6. **i18n is nearly complete in the app.** The leaks are small: the `lan:` id prefix parsed in the UI, `DirRejected::Display` in English, and about 20 English `tracing` or error strings. The big gap is the **bridges**, which hardcode Vietnamese user-facing text (12 strings in `ezviz/session.rs:46-428`, 4 in `imou/session.rs:38-41`, login field labels). That text bypasses the catalogue and blocks a real second language.
7. **Test coverage is broad but uneven.** `imou` has 715 production lines in `session.rs` and 725 in `api/client.rs` with no inline tests (the crate has integration tests). `ui/icons.rs`, `update/mod.rs`, `main.rs`, `talk/capture.rs`, `audio/sink.rs` and `device_manager.rs` have none inline. UI is partly separated from drawing, but `ui/mod.rs`, `tile.rs` and `modal.rs` mix state transitions with `egui` calls.
8. **Clippy pedantic (about 2,030 unique warnings) is mostly noise** (`must_use_candidate` 673, `missing_errors_doc` 186). The real signals are `too_many_lines` (46), `cast_*` (about 250) and `struct_excessive_bools` (15).

---

## 1. Size hotspots

### 1.1 Totals

Workspace: 11 members plus `helpers/ezviz-cas` (a separate i686 crate), 257 `.rs` files under `src` and `helpers`, about 113.7k lines. The `tests/` package has 16 files.

| Crate | Total lines | Production lines |
|---|---:|---:|
| camdeck-app | 44,749 | 31,148 |
| camdeck-bridge-ezviz | 18,323 | 15,254 |
| camdeck-media | 13,993 | 9,126 |
| camdeck-bridge | 9,020 | 6,216 |
| helpers/ezviz-cas | 7,389 | 5,315 |
| camdeck-bridge-imou | 6,500 | 6,246 |
| camdeck-lan | 3,959 | 3,112 |
| camdeck-bridge-testkit | 3,730 | 2,984 |
| camdeck-config | 2,720 | 1,771 |
| camdeck-core | 2,521 | 1,899 |
| camdeck-bridge-sdk | 758 | 485 |

### 1.2 Largest files

| File | Total | Production | Note |
|---|---:|---:|---|
| `camdeck-app/src/state.rs` | 3,814 | 2,196 | `Msg` (`state.rs:357`), `Effect` (`:550`), `AppState` (`:680`), `update` (`:1069`) |
| `camdeck-bridge/src/host/provider.rs` | 2,120 | 1,750 | host side of the bridge protocol |
| `camdeck-app/src/i18n/mod.rs` | 2,114 | 1,836 | catalogue API plus about 200 `pub fn`, plus `install_fonts` (`:1791`) |
| `camdeck-app/src/ui/mod.rs` | 2,067 | 1,552 | `draw`, `toolbar`, `dialog`, `TileSource` (22 fns, `:190`) |
| `camdeck-media/src/session.rs` | 2,029 | 677 | mostly tests |
| `camdeck-media/src/runner.rs` | 2,025 | 1,288 | `Runner` (`:422`), `impl Runner` from `:515` |
| `camdeck-bridge/src/proto/methods.rs` | 1,771 | 1,403 | |
| `camdeck-bridge-ezviz/src/session.rs` | 1,712 | 1,052 | |
| `camdeck-bridge-ezviz/src/stream.rs` | 1,618 | 1,115 | |
| `camdeck-bridge-ezviz/src/api/fake.rs` | 1,616 | 1,375 | fake in production source |
| `camdeck-media/src/recorder.rs` | 1,564 | 973 | |
| `camdeck-app/src/ui/theme.rs` | 1,548 | - | |
| `camdeck-app/src/composition/mod.rs` | 1,494 | 1,074 | `apply` (`:252`) |
| `camdeck-bridge/src/host/supervisor.rs` | 1,491 | 753 | |
| `ui/add_camera.rs`, `ui/playback.rs`, `ui/modal.rs`, `ui/tile.rs`, `ui/ptz.rs` | 1,339 to 1,431 | - | |

### 1.3 Largest functions (production, lines)

| Function | Lines | Evidence |
|---|---:|---|
| `AppState::update` | 1,061 | `state.rs:1069`, 105 `Msg` arms |
| `composition::apply` | 692 | `composition/mod.rs:252` |
| `i18n::en::lookup` / `vi::lookup` | 591 / 581 | `i18n/en.rs:5`, `i18n/vi.rs:5` (one flat match; acceptable, it is a table) |
| `icons::paint` | 512 | `ui/icons.rs:132` (a table of vector shapes, acceptable) |
| `notifications::show_panel` | 428 | `ui/notifications.rs:228` |
| `grid::show_with` | 277 | `ui/grid.rs:218` |
| `session::next` | 255 | `media/session.rs:273` |
| `ui::toolbar` / `dialog` / `draw` | 239 / 231 / 209 | `ui/mod.rs:568`, `:1321`, `:269` |
| `playback::video_area` | 192 | `ui/playback.rs:585` |
| `ptz::show` | 184 | `ui/ptz.rs:253` |
| `controls::set` | 175 | `bridge-ezviz/src/controls.rs:396` |
| `imou::rpc::call` | 166 | `bridge-imou/src/rpc.rs:205` (ezviz twin is 133 lines, `ezviz/rpc.rs:217`) |
| `owner::steps` | 163 | `helpers/ezviz-cas/src/owner.rs:124` |
| `settings::notifications_section` | 156 | `ui/settings.rs:466` |
| `LanDevice::do_probe` | 134 | `lan/src/device.rs:208` |

Also above 100 lines: `imou/api/client.rs:469 set_setting` (137), `bridge/proto/schema.rs:36 schema_json` (134), `bridge/host/errors.rs:116` (113), `imou/devices.rs:41` (125), `detection_area.rs:147 update`, `media/pipeline/pipe.rs:612 pump`, `app/main.rs:122 run`, `ui/tile.rs:715 show`.

### 1.4 God structs and giant matches

- **`Msg` (105 arms) and `Effect`:** `state.rs:357`, `state.rs:550`. Largest arms in `update`: `AlarmReceived` 70 lines (`:1911`), `RemoveCamera` 42 (`:1108`), `PresetSaved` 40 (`:1482`), `OpenPlayback` 35 (`:1698`), `PlaybackSelectDay` 30 (`:1742`). Business rules sit inline in the match instead of in per-feature reducers. A partial split exists (`QuickMsg`, `CamSettingsMsg`), so the pattern is already accepted.
- **`composition::apply`:** biggest arms are `Effect::Ptz` 73 lines (`composition/mod.rs:303`) and `SetVerification...` 55 lines. It is the only place that turns an `Effect` into IO.
- **`TileSource` trait:** 22 methods (`ui/mod.rs:190-262`). The UI asks the composition root for everything through one wide trait.
- **`UiState`** (`ui/mod.rs:154`) aggregates 12 sub-states. This is reasonable. `DialogContext` (`ui/mod.rs:59`) hands `SecretStore`, `Discovery`, the tokio `Handle`, a bridge root path and a shared `Arc<Mutex<HashMap>>` straight to widgets, so widgets can do IO (`ui/add_camera.rs:424-442` spawns a probe task from inside a UI function).
- **`media::runner::Runner`** (`runner.rs:422`, `impl` 515-1281, about 770 lines) is a god actor. It is tested, but unsplit.
- **Bool-heavy structs** (clippy `struct_excessive_bools`, 15): `core/caps.rs:280,315`, `config/model.rs:118`, `bridge/proto/methods.rs:290,348`, `testkit/fake/faults.rs:24`.
- **Fakes in production source:** `bridge-ezviz/src/api/fake.rs` (1,375 production lines), `bridge-imou/src/api/fake.rs` (521), `app/update/fake.rs`. They are fine for the in-process tests but inflate size and ship Vietnamese sample names (`ezviz/api/fake.rs:274-328`).

---

## 2. Coupling

### 2.1 Crate dependency graph (from the Cargo.toml files)

```
camdeck-core                (no workspace dependency)
  ^-- camdeck-media, camdeck-lan, camdeck-config
camdeck-bridge              (core only under optional feature `host`)
  ^-- camdeck-bridge-sdk    (bridge, default-features = false)
  ^-- camdeck-bridge-ezviz  (bridge no-default, sdk)
  ^-- camdeck-bridge-imou   (bridge no-default, sdk)
  ^-- camdeck-bridge-testkit (bridge)
camdeck-app -> bridge[host], config, core, lan, media, eframe, windows
helpers/ezviz-cas           (separate i686 crate, no workspace dependency)
```

Dev-dependencies: `bridge[host]` and `core[test-support]`. The graph is acyclic and healthy at crate level. Bridges are isolated from `camdeck-app` and from `camdeck-media`.

Doc drift: `docs/architecture.md` lists 9 packages and omits `camdeck-bridge-sdk` and `camdeck-bridge-imou`.

### 2.2 Layering violations and near-cycles (inside `camdeck-app`)

1. **composition imports ui.** `composition/tiles.rs:29-31,616,622,626`; `composition/mod.rs:30,918,934,937`; `composition/runtime.rs:176`. Imported items: `TileSource`, `audio::OfferedSettings`, `bridges::{CloudDeviceView, CloudSnapshot, LanCamera}`, `detection_area::AreaOffer`, `device_sheet::DeviceSheetInfo`, `record`, `playback::day_of_time`, `page_of`, `page_steps`. The view-model types live in `ui`, so the composition root must depend on the UI.
2. **ui imports composition (through the `wiring` alias).** `ui/bridges.rs:29`, `ui/grid.rs:24`, `ui/notifications.rs:43` import `crate::wiring::serials_match`. `names.rs:11` imports `composition::ptz_routing::serials_match`. The `wiring` alias (`lib.rs:29-33`) also keeps `app.rs:24` on the old name.
3. **state imports ui.** `state.rs:1062` imports `crate::ui::playback::target_at_time`.
   Result: `ui <-> composition`, `ui <-> state` and `state <-> composition` form near-cycles. A pure helper (`serials_match`, `day_of_time`, `target_at_time`, `page_of`) belongs in a neutral `domain` module.
4. **ui reaches into bridge internals.** `ui/bridges.rs:18-20` imports `camdeck_bridge::host::{manifest, provider::{FieldKind, LoginImage, LoginStep}, supervisor::BridgeState}`; `ui/mod.rs:41` imports `LoginStep`. `ui/add_camera.rs:22-23` imports `camdeck_lan::device::LanDevice` and `presets`; `ui/import.rs:30,117` imports `camdeck_lan::discovery::match_serials` and `presets`.
5. **ui and state use config and media types directly.** `CameraConfig`, `Layout`, `Grid`, `PopupRect`, `GamepadConfig`, `DataDir` in `ui/*`; `state.rs:11-16` imports `camdeck_config::{ImportDone, model, paths::DataDir}`; `state.rs:24-26` imports `media::{path::TileView, recorder::RecordError, session::StateKind}`; `ui/grid.rs:15-16` imports `media::select`. This ties the UI to the persistence format and to the Windows-oriented media crate.
6. **egui spread.** egui is used in `ui/`, `app.rs`, `main.rs`, `brand.rs`, `gl_upload.rs` and also `i18n/mod.rs:13,1791` (`install_fonts`). `i18n` should not depend on the GUI toolkit (it also imports `camdeck_media::path::TileView`, `session::{Hint, Reason, StateKind}` at `i18n/mod.rs:15-18` and `camdeck_core::error::Error`).
7. **Vendor knowledge in generic code.** The `lan:` id prefix is parsed with `strip_prefix("lan:")` in `ui/add_camera.rs:222,241,410,1087,1100`, plus vendor logic in `composition/ptz_fallback.rs:37,359` and `ptz_routing.rs:200`. `core/ids.rs` has no typed helper for it. `media/talk/session.rs:279` hardcodes the Hikvision-style `rtsp://{}/Streaming/Channels/101`.
8. **Windows leaking into core docs.** `core/secret.rs:7` (Credential Manager size) and `core/source.rs:65` (named pipe) describe Windows in the portable crate. This is documentation only, but it shows the design assumption.
9. **`unsafe` modules in `camdeck-app/lib.rs`:** `gl_upload` and `single_instance` use `#[allow(unsafe_code)]`. `camdeck-media/lib.rs` has 10 such allows.

---

## 3. Duplication to extract

Production-line similarity between the two cloud bridges (ezviz vs imou):

| File | Similarity | Duplicated items (evidence) | Move to |
|---|---:|---|---|
| `session.rs` | 0.57 (418 matching lines) | `wire()` (`ezviz:120`, `imou:73`), `field` (`ezviz:155`, `imou:95`), `send_state` (`ezviz:541`, `imou:287`), `set_state` (`:560`, `:303`), `mark_bad` (`:581`, `:324`), `lock()` (`ezviz:138`, `imou:77`), `rpc_err`, `invalid_params`, `text`, `Notify` trait, `Account(s)`, `MSG_SESSION_EXPIRED`, `MSG_OFFLINE` | `bridge-sdk` (session state machine, login-step builders) |
| `rpc.rs` | 0.65 (253 lines) | `stop` (`ezviz:197`, `imou:185`), `handle` (`:176`, `:164`), `call` (`:217`, `:205`), `PROTOCOL_VERSION`, `LOGIN_FLOW`, `ServeOpts`, `impl Notify for Peer`, `capabilities`, `ptz_device`, `preset_device`, `ptz_move` | `bridge-sdk::server` (it already holds the transport loop) |
| `main.rs` | 0.83 | identical `parse_args` and `build_api` (`ezviz/main.rs:28`, `imou/main.rs:26`) | `bridge-sdk` entry helper |
| `devices.rs` | 0.36 | `FRESH_FOR`, `POLL_EVERY`, `ID_PREFIX`, `device_id`, `serial_of`, `Delta`, `Entry`, `DeviceBook` | `bridge-sdk` generic `DeviceBook<T>` |
| `alarms.rs` | 0.35 | `MAX_PER_DEVICE`, `AlarmBook`, `next_interval`, `classify_kind` | `bridge-sdk` |
| `ptz.rs` | 0.15 | `clamp_timeout`, `PtzSink` trait, `PtzController` | `bridge-sdk` |
| `api/mod.rs` | 0.34 | `CloudApi` trait shape | `bridge-sdk` trait with an associated error type |
| range/segments | - | `parse_range` and `clip_segments`: `ezviz/stream.rs:521,562` vs `imou/playback.rs:62,87` | `bridge-sdk::playback` |
| TLS | - | `install_crypto_provider`: `ezviz/api/http.rs:93`, `imou/api/client.rs:36` | `bridge-sdk` |

Other duplicates:
- `decoder_profile` in `media/d3d.rs:414` and `media/pipeline/decode_hw.rs:63`.
- `lock` helper still copied in `ezviz/session.rs:138`, `ezviz/stream.rs:206`, `imou/session.rs:77`, although `camdeck-core::sync::lock` exists (the `core` sync helper work is partly done).
- `camdeck-lan` shares little with the cloud bridges. The only overlap worth checking is the Digest/ONVIF HTTP client versus the bridge HTTP clients. No extraction is proposed for `lan` now.

Note: the `camdeck-bridge-sdk` crate is 485 production lines and `camdeck-bridge` still holds the shared protocol and host code. If `sdk` grows, decide that `bridge` = protocol + host and `sdk` = bridge-side runtime, then write that down in `docs/architecture.md`.

---

## 4. Error handling

### 4.1 Panics in production code

Only 12 sites. Workspace lint level: `unwrap_used` and `expect_used` are `warn`.
- `app/build.rs:76,79` (`panic!` in a build script, acceptable)
- `app/clip.rs:237` (`unreachable!()`)
- `app/perf.rs:42` (`expect`)
- `bridge/proto/message.rs:142`, `bridge/proto/schema.rs:171`, `ezviz/session.rs:121`, `imou/session.rs:74` (`expect` with `#[allow(clippy::expect_used, reason = ...)]`, justified)
- `imou/api/fake.rs:79` (`unreachable!`)
- `testkit/fake/mod.rs:81`, `testkit/fake/state.rs:58`, `lan/presets.rs:63` (`expect`)

Only `perf.rs:42` and `lan/presets.rs:63` deserve a second look. The rest are fine.

### 4.2 Swallowed errors

- `let _ =`: **144** in production code. Hotspots: `ezviz/api/mod.rs` (18, mostly `let _ = (s, serial)` to silence unused parameters in default trait methods at lines 506-691, which is style noise; use `_s` instead), `app/single_instance.rs` (15, `let _ = unsafe` on Win32 calls), `media/pipeline/mod.rs` (12), `bridge/host/supervisor.rs` (10, channel sends at `:219-259`), `media/runner.rs` (9, `ctrl.send` at `:268-336`), `ezviz/stream.rs` (8), `imou/ptz.rs` (6).
- `.ok()`: **162**. Hotspots: `ezviz/api/wire.rs` (17), `ezviz-cas/cloud.rs` (6), `notify_toast.rs` (6), `ezviz/stream.rs` (6), `imou/settings.rs` (6), `lan/discovery.rs` (6), `config/import/mod.rs` (5), `lan/onvif/parse.rs` (5), `media/d3d.rs` (5), `media/pipeline/pipe.rs` (5). Most are parse fallbacks, which is fine.
- **Real swallowing worth fixing:**
  - `imou/ptz.rs:133,152` `let _ = self.sink.move_ptz(...)`: a failed PTZ stop is dropped silently. The ezviz twin logs it (`ezviz/ptz.rs:167`). A camera that keeps moving is a safety bug; handle both the same way.
  - `ui/add_camera.rs:440` and `:129`: the secret store result is discarded or flattened to a string.
  - `composition/mod.rs:218` `let _ = lan.probe().await`.
  - `update/mod.rs:346,371,432,434`: `remove_file` failures ignored (acceptable, but log once).
  - `composition/quick.rs:129-133,198-205`: `.inspect_err(warn).ok()` turns a failed control into `None`, so the UI gets "no value" and not a distinct failure. That is intentional, but it hides the cause from the user.
  - `lan/device.rs:448`, `bridge/host/provider.rs:493`, `provider.rs:98`.
- About 37 `#[allow(...)]` attributes, 10 of them in `media/lib.rs` (unsafe).
- Errors are shown as strings in the UI in a few places (`ui/add_camera.rs:129,390,435-436` use `e.to_string()` and then `add_cam_test_failed(&e)` at `:1003`). These are not localised, and `Display` text can contain a host or URL.

### 4.3 Logging that could leak secrets

No direct secret logging was found. Credential-adjacent `tracing::` and `log(...)` calls log fixed messages or `%e` (for example `ezviz/session.rs:650`, `imou/session.rs:389` log `json!({})`). Mitigations exist:
- `core/redact.rs:32-33` strips credentials from URLs.
- `bridge/host/stderr.rs` redacts bridge stderr with a daily cap.
- `bridge/host/provider.rs:1318` rejects stream URLs with userinfo.
- `ezviz/tests/redaction.rs` and the `SENTINEL` tests (`media/snapshot.rs:292`, `tests/sentinel.rs`).
- Secret types use `SecretString` and a manual `Debug` for `imou::api::Session` (`imou/api/mod.rs:58`) and `VerifyCodeState` (`ui/mod.rs:85`).

Residual risks:
1. `error = %e` and `json!({"error": e.to_string()})` at `ezviz/main.rs:104,112`, `ezviz/ptz.rs:167`, `ezviz/session.rs:858`, `imou/main.rs:89,98` rely on every `ApiError` variant never embedding a URL, token or query. There is no central rule or test that checks this for all variants. A generic reqwest error `Display` includes the full URL, and some cloud APIs carry tokens in the query string.
2. `#[derive(Debug)]` on token-bearing payloads: `imou/api/models.rs:45` `TokenData` holds `access_token: String` (plain `String`, derived `Debug`). Several protocol structs in `bridge/proto/methods.rs` (`:98,132,477,827,847,874`) derive `Debug` next to fields that look like secrets or tokens. Verify each uses a redacting type.
3. The 32-bit `helpers/ezviz-cas` process logs through its own paths. Audit it with the sandbox follow-up (`bridge-sandbox-follow-up.md`).

Recommendation: add one `redact_error` helper in `camdeck-core` (or `bridge-sdk`) and a table test that formats every error variant with sentinel secrets.

---

## 5. Test gaps

Counts of `#[test]`/`#[tokio::test]`: `camdeck-app` 532 inline, `tests/` package 16 files, per-crate integration tests in `bridge-ezviz/tests` (11 files), `bridge-imou/tests` (8 files), `camdeck-lan/tests/no_proxy.rs`. `core`, `config`, `lan`, `sdk` and `bridge` have inline tests.

### 5.1 Production modules (>= 60 lines) with no inline tests

| Lines | File | Comment |
|---:|---|---|
| 773 | `app/ui/icons.rs` | painting table; a snapshot or "no panic for every icon" test is enough |
| 754 | `bridge/host/supervisor.rs` | covered by `tests/bridge_supervisor.rs` |
| 725 | `bridge-imou/api/client.rs` | covered only through `http_*` tests |
| 715 | `bridge-imou/session.rs` | only `tests/session_logic.rs`; no unit tests for `field`, `send_state`, `mark_bad` |
| 596 / 586 | `i18n/en.rs`, `i18n/vi.rs` | covered by 11 tests in `i18n/mod.rs`; keep an exhaustive key-parity test |
| 521 | `bridge-imou/api/fake.rs` | fake |
| 476 | `bridge-imou/rpc.rs` | `tests/rpc_flow.rs` |
| 464 | `app/update/mod.rs` | 10 pub fns, no inline tests; updater logic (remove, replace, verify) deserves unit tests with the fake `Http` |
| 336 | `bridge-imou/devices.rs` | |
| 260 / 246 / 201 | `media/talk/capture.rs`, `audio/sink.rs`, `device_manager.rs` | behind traits but with no tests of the trait-level behaviour |
| 233 | `app/main.rs` | `run` is 100+ lines |
| 198 | `lan/onvif/ptz.rs` | `tests/onvif_ptz.rs` |
| 159 | `bridge-imou/ptz.rs` | the swallowed PTZ-stop error is untested |
| 147 | `helpers/ezviz-cas/src/https.rs` | |
| 127 | `composition/cloud.rs`, `ezviz/main.rs` | |
| 69 | `bridge/host/spawner.rs` | |

### 5.2 Core crates

`camdeck-core` (1,899 lines) and `camdeck-config` (1,771) are small and tested. The gaps are the public items that only have indirect coverage: `core/redact.rs` (very security-relevant, check that every URL shape has a case), `config` migration and import (`config/import/mod.rs`), and `keyring_store.rs` (`map_err` and `platform_code` can be tested without a real store). `lan/src/device.rs:208 do_probe` (134 lines) and `lan/discovery.rs` are only covered through the `tests/` package.

### 5.3 UI logic vs egui drawing

Good news: many modules are pure view-models with their own tests (`state.rs`, `quick.rs`, `cam_settings.rs`, `ui/theme.rs` 18 tests, `ui/tile.rs` 25 tests, `ui/add_camera.rs` 18). `tests/ui_smoke.rs` exercises drawing.

Mixed logic and drawing (extract before the redesign):
- `ui/mod.rs:269 draw`, `:568 toolbar`, `:1321 dialog` (state decisions inside drawing code).
- `ui/add_camera.rs:424-442` (a probe task spawned inside the form).
- `ui/notifications.rs:228 show_panel` (428 lines), `ui/grid.rs:218 show_with` (277), `ui/tile.rs:715 show`, `ui/playback.rs:585 video_area`, `ui/ptz.rs:253 show`.
- State kept in egui temp memory (`insert_temp`/`get_temp`) is hard to test; see HL-02 of the plan.

Test hygiene: a few UI tests use placeholder labels (`ui/modal.rs:1244-1364`, `ui/menu.rs:221`), fine because they are test-only.

---

## 6. Platform seams (Windows-only code)

The owner wants Android, iOS, macOS and Linux later. Only `camdeck-core`, `camdeck-lan` (network only), `camdeck-bridge-sdk`, the bridge protocol, `camdeck-config` (minus keyring) and the cloud bridges' HTTP logic are portable today. **Everything below must be isolated before a port.**

| Area | Files (Windows API matches) | Behind a trait? | Notes |
|---|---|---|---|
| Hardware decode (D3D11, DXVA) | `media/pipeline/decode_hw.rs` (73), `media/d3d.rs` (41), `media/device_manager.rs:36` | Partly: `DeviceFactory`, `GpuDevice`, `path::GpuProbe` | the `ID3D11Device` type is in the trait signature (`device_manager.rs:36`), so the trait is not portable |
| WinHTTP updater | `app/update/winhttp.rs` (30) | Yes: `update::Http` (`update/mod.rs:116`) | good seam; the installer is `msiexec` (`composition/runtime.rs:119`) |
| Job Objects | `bridge/host/job.rs` (16) | Yes: `host::spawner::{Spawner, ChildControl}` (`spawner.rs:16,29`) | `Cargo.toml:23,52` has `windows` as optional under feature `host` |
| Named pipe sink | `media/pipeline/pipe.rs` (13) | No | `core/source.rs:65` documents named pipes in the portable crate |
| Autostart (registry Run key) | `app/autostart.rs` (11) | Yes: `RunKey` (`autostart.rs:35`) | only the registry implementation exists; the trait is registry-shaped |
| Single instance (mutex, window message) | `app/single_instance.rs` (10, about 17 `let _ = unsafe`) | No | |
| Toast notifications | `app/notify_toast.rs` (7), `cfg(windows)` at `:192,248` | No | WinRT `XmlDocument`; the non-Windows branch is a stub |
| Secrets (Credential Manager) | `config/keyring_store.rs` (3) via `windows-native-keyring-store` | Yes: `core::secret::SecretStore` | **`camdeck-config/Cargo.toml:24` depends on the Windows store unconditionally**, so config does not build off Windows |
| Audio output | `media/audio/sink.rs` (3, WASAPI) | Yes: `AudioSink` | |
| Microphone | `media/talk/capture.rs` (5) | Yes: `Microphone` | |
| Perf counters | `app/perf.rs` (3), `detect/worker.rs:373,666` | No | `GetProcessTimes`, thread priority |
| FFmpeg DLL check | `media/ffmpeg_check.rs:7` (`std::os::windows::ffi`) | No | DLL names are hardcoded |
| Path flags | `media/path.rs` (2), `ui/settings.rs:724-799`, `ui/import.rs:772` (`cfg(windows)`) | No | settings UI knows about drives (`DirRejected::SystemDrive`, `ui/settings.rs:33`) |
| Bridge helper exe | `bridge-ezviz/src/main.rs` hardcodes `ezviz-cas.exe`; `ezviz/stream.rs:94,234,1250,1260,1546,1556` `cfg(windows)` | No | the helper is a 32-bit Windows DLL consumer and cannot be ported; keep it optional |
| ezviz-cas helper | `helpers/ezviz-cas/{https,console,lib,main}.rs` | n/a | Windows-only i686 by design |
| Frontend/window | `app/main.rs`, `app.rs`, `brand.rs`, `gl_upload.rs`, `Cargo.toml:55` `windows` dependency | No | `eframe` is portable on desktop only; Android and iOS need a different shell |

Summary: **7 seams exist as traits, 8 do not.** Not mobile-ready: the UI is `eframe`/`egui` and the video path (`camdeck-media`) is built around D3D11 shared textures. For macOS and Linux the work is the keyring backend, the toast, the single-instance guard, the pipe sink, autostart and the D3D path. Mobile is a separate shell project.

---

## 7. Hardcoded user-facing strings that bypass `i18n`

The app catalogue (`i18n/mod.rs`, `en.rs`, `vi.rs`) is exhaustive and typed. A scan for Vietnamese diacritics and for English text in widget calls found:

**Vietnamese text outside the catalogue (user-facing):**
- `app/src/paths.rs:90` `DATA_DIR_ERROR` (Vietnamese). `paths.rs:93-99` and `i18n::data_dir_error()` (`i18n/mod.rs:1651`) also exist. The constant duplicates the catalogue; check whether it is still used by `main.rs:46`.
- `app/src/ui/tile.rs:21` `PTZ_PROBE_FAILED` (Vietnamese). The tile now uses `i18n::ptz_probe_failed()` (`i18n/mod.rs:982`, `tile.rs:337-338`), so the constant is dead code or a leftover.
- `bridge-ezviz/src/session.rs:46-57` (`MSG_SESSION_EXPIRED`, `MSG_OFFLINE`, `ERR_WRONG_LOGIN`, `ERR_MISSING_LOGIN`, `ERR_WRONG_CODE`, `ERR_WRONG_CAPTCHA`, `ERR_CAPTCHA_UNAVAILABLE`) and the login field labels `ezviz/session.rs:168-170` ("Email hoac so dien thoai", "Mat khau", "Khu vuc ..."). Used at `:223,296,367-385,428,469`.
- `bridge-imou/src/session.rs:38-41` (4 messages) and the field labels `session.rs` (App ID, App Secret).
- `bridge-ezviz/src/api/fake.rs:274-328` (fake device names; test fixtures only).

These bridge strings are sent to the app inside `LoginStep` and rendered as-is. The catalogue cannot translate them, so a user on `en` sees Vietnamese login errors. The two bridges also duplicate the same strings (see section 3). The fix is a message code (enum) in the protocol with a localised table in the app, or a `lang` hint in the handshake.

**English text shown to users or leaking into the UI:**
- `ui/settings.rs:33-34` `DirRejected::Display` ("folder is on the system drive", "folder path is not absolute"). It is English and not translated.
- `ui/add_camera.rs:129,390,435-436,1003`: error text via `e.to_string()` (English `Display` of `LanDevice` and secret store errors) is shown inside a localised frame.
- `composition/runtime.rs:163,368`, `composition/mod.rs:236,327,359,851`, `composition/ptz_fallback.rs:38,62` carry English error strings in `Err(...)` values that can reach a banner; check whether they are localised on the way to the UI.
- `bridge-imou/src/rpc.rs:267,278,297,304` JSON-RPC errors in English (`invalid_params("presetId must be a number")`). These are developer-facing; keep but never display raw.
- `ui/add_camera.rs:223,242` ("not a LAN camera") are internal.

Placeholder strings that are fine: `ui/modal.rs:1244-1364` ("Header", "Alarm {i}"), `ui/menu.rs:221` are in tests.

The `tracing` messages (English) are not user-facing and need no change.

---

## 7b. Clippy pedantic counts (nothing fixed)

Command: `cargo clippy --workspace --all-targets -- -W clippy::pedantic` through `wt-build.ps1`. About **2,030 unique warnings** (de-duplicated by lint + location, includes `tests/`).

By lint (top):

| Count | Lint | Comment |
|---:|---|---|
| 673 | `must_use_candidate` | noise; 472 in `camdeck-app` |
| 186 | `missing_errors_doc` | doc noise |
| 158 | `doc_markdown` | doc noise |
| 134 | `assert_is_empty` | tests only, trivial |
| 107 | `cast_possible_truncation` | **review**: size/pixel math |
| 95 | `borrow_as_ptr` | FFI code (66 in media) |
| 94 | `redundant_closure_for_method_calls` | style |
| 72 | `cast_precision_loss` | UI float math |
| 58 | `match_same_arms` | candidates for merging arms |
| 48 | `map_unwrap_or` | style |
| 46 | `too_many_lines` | **real**: see section 1.3 |
| 35 / 30 | `cast_possible_wrap` / `cast_sign_loss` | **review** |
| 26 | `unreadable_literal` | |
| 19 | `needless_pass_by_value` | |
| 15 | `struct_excessive_bools` | design smell |
| 15 | `single_match_else` | |
| 13 / 13 / 13 | `assigning_clones`, `items_after_statements`, `format_push_string` | |
| 12 / 12 | `similar_names`, `many_single_char_names` | |
| 11 / 11 | `return_self_not_must_use`, `ptr_as_ptr` | |
| 9 / 9 | `unused_async`, `unchecked_time_subtraction` | `Instant - Duration` can panic; **review** |
| 7 / 7 / 7 | `cast_lossless`, `duration_suboptimal_units`, `unused_async_trait_impl` | |
| 6 | `unnecessary_wraps` | |
| 5 | `case_sensitive_file_extension_comparisons` | **review** (updater/import paths) |
| 4 | `missing_panics_doc`, `missing_fields_in_debug`, `zero_sized_map_values`, `cast_ptr_alignment`, `used_underscore_binding`, `uninlined_format_args` | `missing_fields_in_debug` matters for the redacting `Debug` impls |
| <= 3 | the rest (about 25 lints) | |

By crate: `camdeck-app` 969, `camdeck-media` 325, `bridge-ezviz` 183, `bridge-imou` 103, `camdeck-lan` 100, `camdeck-bridge` 85, `tests` 76, `camdeck-config` 64, `camdeck-core` 56, `testkit` and `sdk` the remainder. `camdeck-app` and `camdeck-media` are also the biggest crates, so density is about equal. The default (non-pedantic) clippy level was not part of this run.

Proposal: do not enable pedantic as a whole. Turn on `too_many_lines` (threshold 150), `cast_possible_truncation`, `unchecked_time_subtraction`, `missing_fields_in_debug` and `struct_excessive_bools` as `warn`.

---

## 8. Prioritised refactor backlog (top 15)

Legend. **Size:** S under a day, M 1-3 days, L a week or more. **Redesign:** "Unblocks" = must land before the UI redesign starts. "Waits" = do after the redesign, because the code will change anyway.

Status check of `untangle-plan.md`: **done** is the `composition/` split (`ptz_routing`, `cloud`, `tiles`, `runtime`), `core::sync::lock`, `tests/support_harness.rs` and the `wiring` re-export. **Still open** (verify before starting): `SessionTuning`, the egui temp-memory `DialogContext` injection (HL-02), `CONFIG_WRITE`, and the bridge login protocol facade (NL-02). The plan's file names should be refreshed.

| # | Goal | Files | Risk | Size | Tests that must exist first | Redesign |
|--:|---|---|---|:-:|---|---|
| 1 | Break the `ui <-> composition <-> state` cycle: move pure helpers (`serials_match`, `day_of_time`, `target_at_time`, `page_of`, `page_steps`) and the view-model types (`CloudDeviceView`, `LanCamera`, `AreaOffer`, `DeviceSheetInfo`, `OfferedSettings`) into a neutral `model` / `view` module; delete the `wiring` alias | `ui/bridges.rs:29`, `ui/grid.rs:24`, `ui/notifications.rs:43`, `state.rs:1062`, `names.rs:11`, `composition/tiles.rs:29-31`, `composition/mod.rs:30,918-937`, `lib.rs:29-33` | Low (moves only) | M | existing `ui_smoke`, `state.rs` tests, `tile.rs` tests must stay green | **Unblocks** |
| 2 | Split `AppState::update` (1,061 lines, 105 arms) into per-feature reducers (alarms, playback, presets, cameras, layout), as `QuickMsg` and `CamSettingsMsg` already do | `state.rs:357,550,680,1069`; biggest arms `:1911,:1108,:1482,:1698,:1742` | Medium: behaviour drift | L | a table of `(state, Msg) -> (state, Effect)` characterisation tests per arm group, taken from the current 1,600 test lines | **Unblocks** |
| 3 | Narrow the `TileSource` trait (22 methods) into 3-4 read-only view traits or a single `TileView` snapshot struct built once per frame | `ui/mod.rs:190-262`, `composition/tiles.rs`, `ui/grid.rs:442` | Medium | M | tests with a fake `TileSource` already exist in `ui/grid.rs` (11) and `tile.rs` (25); add one snapshot-equality test | **Unblocks** |
| 4 | Separate IO from widgets: remove spawned tasks and `SecretStore`/`Discovery` use from `ui/*`; route through `Msg` and `Effect` and shrink `DialogContext` (`ui/mod.rs:59`) | `ui/add_camera.rs:424-442`, `ui/import.rs:30,117`, `ui/bridges.rs:18-20`, `ui/mod.rs:41,59` | Medium | M | tests for the new `Msg` flows (probe ok, probe fails, secret delete fails) | **Unblocks** |
| 5 | Stop `ui` and `state` depending on `camdeck_config`/`camdeck_media`/`camdeck_bridge`/`camdeck_lan` types: re-export or wrap behind `app::model` (typed `lan:` id helper in `core/ids.rs` replaces `strip_prefix("lan:")`) | `state.rs:11-26`, `ui/grid.rs:15-16`, `ui/add_camera.rs:222,241,410,1087,1100`, `composition/ptz_fallback.rs:37,359` | Low | M | unit test for the id helper (round trip, bad prefix) | **Unblocks** (partly overlaps 1) |
| 6 | Make `i18n` independent of egui: move `install_fonts` (`i18n/mod.rs:1791`) to `ui/` or `app.rs`; remove `camdeck_media` types from the catalogue API by taking enums from `core` | `i18n/mod.rs:13-18,1791` | Low | S | existing 11 i18n tests plus a key parity test (`en` vs `vi`) | **Unblocks** |
| 7 | Move the shared bridge runtime into `camdeck-bridge-sdk`: session state machine, `rpc` dispatch, `parse_args`/`build_api`, `DeviceBook`, `AlarmBook`, PTZ controller, `install_crypto_provider`, `lock` | `ezviz/{session,rpc,main,devices,alarms,ptz}.rs`, `imou/{same}`, `ezviz/stream.rs:521,562`, `imou/playback.rs:62,87`, `sdk/src` | Medium: two bridges to keep working | L | `conformance.rs` and `rpc_flow.rs` in both bridges already pin behaviour; add an SDK-level fake-API test first | Independent |
| 8 | Localise bridge messages: replace the Vietnamese `MSG_*`/`ERR_*` and field labels with message codes in the protocol, translated by the app catalogue | `ezviz/session.rs:46-57,168-170,223-469`, `imou/session.rs:38-41`, `bridge/host/provider.rs` (`LoginStep`), `i18n/*` | Medium: protocol change (version bump) | M | a protocol round-trip test and a test that every code has `vi` and `en` text | **Waits** for redesign of the login dialog (do the protocol part first, the UI later) |
| 9 | Fix swallowed PTZ-stop errors and the secret-delete result; add the same log line to imou as ezviz; handle `ui/add_camera.rs:440` | `imou/ptz.rs:133,152`, `ezviz/ptz.rs:167`, `ui/add_camera.rs:129,440`, `composition/mod.rs:218` | Low | S | `imou/ptz` unit test with a failing `PtzSink`; `ptz_safety.rs` (ezviz) as the model | Independent |
| 10 | One central error redaction rule: `redact_error` plus a table test over every `ApiError` variant (including reqwest URLs); replace `Debug` derive on `TokenData` and token-bearing protocol structs | `core/redact.rs`, `imou/api/models.rs:45`, `bridge/proto/methods.rs:98,132,477,827,847,874`, `ezviz/main.rs:104,112`, `imou/main.rs:89,98`, `ezviz/session.rs:858` | Low | S | sentinel tests (`tests/sentinel.rs`, `ezviz/tests/redaction.rs`) extended to imou and to the error types | Independent |
| 11 | Platform seams, stage 1: move Windows code behind traits and `cfg` modules (`platform/` module) for `single_instance`, `notify_toast`, pipe sink, perf, `ffmpeg_check`; make `camdeck-config` pick the keyring backend by target; make `RunKey` and the D3D `GpuDevice` signatures platform-neutral | `app/single_instance.rs`, `app/notify_toast.rs:192,248`, `media/pipeline/pipe.rs`, `config/Cargo.toml:24`, `config/keyring_store.rs`, `media/device_manager.rs:36`, `core/source.rs:65` | Medium: unsafe code, hard to test | L | fake-impl tests for each new trait (already done for `RunKey` and `Http`); a `cargo check --target x86_64-unknown-linux-gnu` job for `core`, `config`, `lan`, `bridge`, `sdk` | Independent (but `ui/settings.rs:724-799` `cfg(windows)` parts **wait**) |
| 12 | Split `composition::apply` (692 lines): one handler module per `Effect` family (ptz, presets, playback, update, bridges) | `composition/mod.rs:252` (arms `:303`, `SetVerification...`) | Medium | M | harness in `tests/support_harness.rs` with a fake runtime; one test per `Effect` group before moving | **Unblocks** (after 2) |
| 13 | Break up long UI functions into pure "layout decision" fns plus thin drawing: `show_panel`, `show_with`, `toolbar`, `dialog`, `draw`, `video_area`, `ptz::show` | `ui/notifications.rs:228`, `ui/grid.rs:218`, `ui/mod.rs:269,568,1321`, `ui/playback.rs:585`, `ui/ptz.rs:253`, `ui/tile.rs:715` | Low to medium | L | tests for the extracted pure functions; `ui_smoke` for drawing | **Waits** (the redesign will rewrite these) |
| 14 | Add unit tests for untested logic: `update/mod.rs`, `bridge-imou/{session,api/client,devices,ptz}.rs`, `lan/device.rs do_probe`, `keyring_store::map_err`, `media/talk/capture.rs` and `audio/sink.rs` through their traits | files in section 5.1 | Low | M | n/a | Independent |
| 15 | Hygiene: move fakes behind a feature or into `bridge-testkit`, drop duplicate or dead constants (`ui/tile.rs:21`, `paths.rs:90`), replace `let _ = (s, serial)` with `_s` (`ezviz/api/mod.rs:506-691`), remove the `lock` copies in favour of `core::sync::lock`, update `docs/architecture.md` and `untangle-plan.md`, add the 5 selected clippy lints (section 7b) | `ezviz/api/fake.rs`, `imou/api/fake.rs`, `ezviz/session.rs:138`, `ezviz/stream.rs:206`, `imou/session.rs:77`, `docs/architecture.md` | Low | S | none beyond existing | Independent |

Suggested order: 9, 10, 6 (quick wins) -> 1, 5 -> 2, 3, 4, 12 -> redesign -> 13, 8 (UI part). Items 7, 11 and 14 can run in parallel with the UI work because they do not touch `camdeck-app/src/ui`.

---

## Appendix: caveats and what was not checked

- Dynamic behaviour (runtime performance, memory) was not measured.
- Function sizes come from a brace-matching script and can be off for unusual formatting.
- `camdeck-lan` was not compared line by line against the bridges.
- The secret-logging review is a grep-level review of `tracing` and `log` calls plus `Debug` derives. It is not a proof.
- `helpers/ezviz-cas` was only scanned for size, unwraps and Windows use.
