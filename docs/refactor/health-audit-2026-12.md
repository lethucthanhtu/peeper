# Code health audit, 2026-12-04

Read-only audit of the Peeper (CamDeck) workspace at `9a72f21` (v0.2.0), done to prepare
the "untangle" refactor and the upcoming full UI redesign. No source file was changed.
Every finding carries `file:line` evidence. Line numbers are for `9a72f21`.

Method: `Select-String`/Python scans (non-test code = text before the first
`#[cfg(test)]` in a file), `cargo metadata`, and `cargo clippy --workspace --all-targets
-- -W clippy::pedantic` used for counting only (nothing fixed).

Relation to `docs/refactor/untangle-plan.md` (2026-11-24): several of its items are
already done, see [section 9](#9-status-of-the-earlier-untangle-plan).

## Summary: the five things that matter most

1. **`state::update` (1,061 lines) and `composition::apply` (692 lines) are the
   centre of gravity.** One `Msg` enum with 105 variants, one `Effect` enum with 56,
   one `AppState` with ~24 top-level fields. Every feature touches both. They are well
   tested (47 tests in `state.rs`), so they can be split safely, but not before the UI
   redesign settles the message set.
2. **The app crate has layering inversions around `ui`.** `state.rs`, `i18n`, `clip.rs`
   and `names.rs` import from `ui::*`/`composition::*`, and `ui` imports config, lan,
   media and bridge-host types directly. A redesign cannot replace `ui/` cleanly until
   these edges point the other way.
3. **Windows-only code is in four places that are not behind a trait:**
   `single_instance.rs` (also feeds OS language and theme to i18n and theme), the
   `media/pipeline/pipe.rs` named-pipe transport, `perf.rs`/`detect/worker.rs`
   process-time calls, and `notify_toast.rs` (cfg stub with global statics).
   `windows` is an unconditional dependency of app and media. Android/iOS/macOS/Linux
   are blocked mostly by these, not by the traits that already exist.
4. **`camdeck-bridge-ezviz` and `-imou` duplicate the same skeleton** (~12 parallel
   files; `Accounts`, `ApiError`, `PtzController`, `wire`, `lock`, `clamp_timeout`,
   rustls install, `main.rs` arg parsing). `camdeck-bridge-sdk` is only 674 lines and
   covers framing and error helpers, not this layer. The next bridge would copy ~3,000
   lines again.
5. **Error handling is mostly disciplined, but ~144 `let _ =` discard results**, a few
   of them matter: `ui/add_camera.rs:440` (credential delete), `bridge-imou/ptz.rs:100-154`
   (PTZ move result), `media/runner.rs:268-336` (nine `ctrl.send`). No real `unwrap()`
   exists in non-test code; secret handling is good (`SecretString`, redacting `Debug`,
   `transport_error` strips URLs). Risk is silent failure, not leaks.

## 1. Size hotspots

### Crate sizes (all `.rs`, including tests)

| Crate | Files | Lines |
|---|---:|---:|
| camdeck-app | 81 | 41,526 |
| camdeck-bridge-ezviz | 31 | 16,949 |
| camdeck-media | 26 | 12,958 |
| camdeck-bridge | 18 | 8,361 |
| helpers/ezviz-cas (own workspace) | 23 | 6,832 |
| camdeck-bridge-imou | 26 | 5,877 |
| camdeck-lan | 14 | 3,597 |
| camdeck-bridge-testkit | 9 | 3,464 |
| camdeck-config | 13 | 2,455 |
| camdeck-core | 13 | 2,243 |
| camdeck-bridge-sdk | 3 | 674 |

### Largest files

| Lines | File | Note |
|---:|---|---|
| 3,626 | `src/camdeck-app/src/state.rs` | tests start at line 2197 (47 tests) |
| 1,974 | `src/camdeck-app/src/ui/mod.rs` | |
| 1,965 | `src/camdeck-bridge/src/host/provider.rs` | |
| 1,928 | `src/camdeck-media/src/session.rs` | 40 inline tests |
| 1,875 | `src/camdeck-media/src/runner.rs` | |
| 1,861 | `src/camdeck-app/src/i18n/mod.rs` | `Key` enum plus helpers |
| 1,635 | `src/camdeck-bridge/src/proto/methods.rs` | wire types, mostly fine |
| 1,572 | `src/camdeck-bridge-ezviz/src/session.rs` | |
| 1,532 | `src/camdeck-bridge-ezviz/src/api/fake.rs` | |
| 1,516 | `src/camdeck-bridge-ezviz/src/stream.rs` | |
| 1,463 | `src/camdeck-media/src/recorder.rs` | |
| 1,438 | `src/camdeck-app/src/composition/mod.rs` | |
| 1,418 | `src/camdeck-app/src/ui/theme.rs` | |
| 1,380 | `src/camdeck-bridge/src/host/supervisor.rs` | |
| 1,334 / 1,304 / 1,284 / 1,277 / 1,257 | `ui/add_camera.rs`, `ui/playback.rs`, `ui/modal.rs`, `ui/tile.rs`, `ui/ptz.rs` | |

### God structs and enums

- `Msg`: 105 variants, `state.rs:357-550`. `Effect`: 56 variants, `state.rs:550-667`.
- `AppState`: ~24 fields, `state.rs:680-717`; `SettingsView`/dialog structs 18 fields
  around `state.rs:181-212`.
- `Runtime`: ~20 public fields, `composition/runtime.rs` (struct at ~line 100;
  `gpu: Option<Arc<DeviceManager>>` at `:104`).
- `UiState`/`DialogsState` at `ui/mod.rs:113,154`, `CamDeckApp` at `app.rs:42`.
- clippy `struct_excessive_bools`: 15 structs, e.g. `ui/tile.rs:24`, `ui/ptz.rs:41`,
  `ui/audio.rs:81`, `config/src/model.rs:118`, `core/src/caps.rs:280,315`,
  `media/runner.rs:422`. Capability structs are expected; UI structs are state machines
  in disguise.

### Longest non-test functions

| Lines | Function | Location |
|---:|---|---|
| 1,061 | `state::update`, 105 match arms | `state.rs:1069` |
| 692 | `composition::apply`, 56 `Effect::` arms | `composition/mod.rs:252` |
| ~590 | `lookup` (giant match, per locale) | `i18n/en.rs:5`, `i18n/vi.rs:5` |
| 512 | `icons::paint` | `ui/icons.rs:132` |
| 428 | `notifications::show_panel` | `ui/notifications.rs:228` |
| 277 | `grid::show_with` | `ui/grid.rs:218` |
| 255 | `Machine::next` (media session state machine) | `media/session.rs:273` |
| 239 | `toolbar` | `ui/mod.rs:568` |
| 209 | `draw` | `ui/mod.rs:269` |
| 192 | `playback::video_area` | `ui/playback.rs:585` |
| 184 | `ptz::show` | `ui/ptz.rs:253` |
| 175 | `Controls::set` | `bridge-ezviz/src/controls.rs:396` |
| 166 | `rpc::call` | `bridge-imou/src/rpc.rs:205` |
| 156 | `settings::notifications_section` | `ui/settings.rs:466` |
| 148 | `import::draw_body` | `ui/import.rs:457` |
| 145 | `set_setting` | `bridge-imou/src/api/client.rs:469` |
| 139 | `to_wire` | `bridge-imou/src/devices.rs:41` |
| 138 | `quick::show_settings` | `ui/quick.rs:114` |
| 134 | `LanDevice::do_probe` | `lan/src/device.rs:208` |
| 133 | `rpc::call` | `bridge-ezviz/src/rpc.rs:217` |
| 126 | `detection_area::update` | `app/src/detection_area.rs:147` |
| 111 | `run` | `app/src/main.rs:122` |

clippy `too_many_lines` fires 46 times (app 25, media 7, ezviz 5).

Reading: `update` and `apply` are the real giants. `ui/*` are long because egui is
immediate-mode, but `ui/mod.rs:269` `draw`, `toolbar` and `show_panel` mix layout,
state decisions and message creation. `i18n` `lookup` is long by nature (a table).

## 2. Coupling

### Crate graph (non-dev, from `cargo metadata`)

```
core            -> (nothing)
media, lan, config -> core
bridge          -> core            (host feature adds windows, tokio process)
bridge-sdk      -> bridge (no default features)
bridge-ezviz    -> bridge (no host), bridge-sdk
bridge-imou     -> bridge (no host), bridge-sdk
bridge-testkit  -> bridge (no host)
app             -> bridge (host), config, core, lan, media
tests           -> app, bridge, testkit, config, core, lan, media
```

The crate graph is clean: no cycles, no lib-to-lib edge except through `core`, and the
bridges pull in only the protocol part of `camdeck-bridge`. `docs/architecture.md` still
speaks of nine packages; there are now eleven (sdk, imou added). Doc drift only.

### Layering violations inside `camdeck-app`

The app has near-cycles; the module graph is not a DAG.

- `state` -> `ui`: `state.rs:1062` calls `crate::ui::playback::target_at_time`.
- `i18n` -> `ui`: `i18n/mod.rs:1317` uses `crate::ui::settings::DirRejected`.
- `clip` -> `ui`: `clip.rs:14` uses `crate::ui::settings::{DirRejected, accept_dir}`.
- `names` -> `composition`: `names.rs:11` uses `crate::composition::ptz_routing::serials_match`.
- `ui` -> `composition`: `ui/bridges.rs:29`, `ui/grid.rs:24`, `ui/notifications.rs:43`
  use `crate::wiring::serials_match` (a PTZ-routing helper reached through the compat
  shim at `lib.rs:31`).
- `i18n` depends on `single_instance`, `update`, `clip`, `talk` for message text
  (`i18n/mod.rs:70,78`, and its `Key` helpers).
- `ui` and `state` are mutually dependent (`Msg` is defined in `state`, produced by `ui`;
  `state` imports `ui` types above).

### UI reaches past the app model into other crates

- `camdeck_config` types: `ui/add_camera.rs:16`, `ui/bridges.rs:21`, `ui/grid.rs:11`,
  `ui/detect_overlay.rs:17`, `ui/pad.rs:10`, `ui/settings.rs:15,494`, `ui/modal.rs:10`,
  `ui/theme.rs:8`.
- `camdeck_lan`: `ui/add_camera.rs:22-23` (`LanDevice`, presets), `ui/import.rs:30,117`.
- `camdeck_bridge` host internals: `ui/bridges.rs:18-20` (`manifest::discover`,
  `provider::{FieldKind, LoginImage, LoginStep}`, `supervisor::BridgeState`), `ui/mod.rs:41`.
- `camdeck_media`: `ui/grid.rs:15-16`, `ui/tile.rs:12-13`, `ui/snapshot.rs:9-10`,
  `ui/record.rs:84-85`.
- `detect` worker types in UI: `ui/settings.rs:132`, `ui/detect_overlay.rs:25-27`.
- `state.rs:11-26` imports config model, `import_done`, `DataDir`, and media
  `TileView`, `RecordError`, `StateKind`.

Consequence: any change to a config, lan, media or bridge type ripples into dozens of
widget files, and the redesign cannot swap `ui/` without a view-model layer.

### Composition root

- `composition/runtime.rs:10,29-30` names `JobSpawner`, `D3d11Factory`, `DeviceManager`
  (Windows implementations) directly.
- `main.rs:96,145` hardcodes `KeyringSecretStore`; `main.rs:160` hardcodes
  `RegistryRunKey`. Fine for a composition root, but they are not behind a per-platform
  `platform::` module, see section 6.
- `lib.rs:31` keeps `pub mod wiring { ... }` as a compat re-export of `composition`.

## 3. Duplication that belongs in `camdeck-bridge-sdk` or `camdeck-core`

`camdeck-bridge-ezviz` (16,949 lines) and `camdeck-bridge-imou` (5,877 lines) have the
same file set: `main.rs`, `rpc.rs`, `session.rs`, `ptz.rs`, `devices.rs`, `alarms.rs`,
`maintenance.rs`, `stream`/`playback.rs`, `api/{mod,fake}.rs`. Concrete duplicates:

| Duplicate | ezviz | imou | Move to |
|---|---|---|---|
| `fn lock<T>(&Mutex<T>)` (poison recover) | `session.rs:138`, `stream.rs:206` | `session.rs:77` | already in `core/src/sync.rs:8`; delete the three copies (SD-02 left unfinished) |
| `fn wire<T: Serialize>() -> Value` with `expect` | `session.rs:120` | `session.rs:73` | `bridge-sdk::to_json` already exists at `sdk/lib.rs:117`, use it |
| `rustls ring install_default()` | `api/http.rs:93` | `api/client.rs:36` | one `sdk::init_tls()` |
| `main.rs` arg parser, `--stdio/--fake/--fixture/--data-dir` | `main.rs:28-52` | `main.rs` (same shape, line ~56 `build_api`) | `sdk::cli` |
| `ApiError` enum, near-identical variants, plus `ApiError -> RpcError` mapping | `api/mod.rs:408`, `session.rs:143` | `api/mod.rs:196`, `session.rs:81` | `sdk::CloudError` or a trait |
| `Accounts` (session store, `account_for_serial`) | `session.rs:98`, `:957` | `session.rs:61`, `:595` | `sdk::accounts` |
| `PtzController` (queue, stop timer, timeout clamp) | `ptz.rs:177`, `clamp_timeout :90` | `ptz.rs:67`, `clamp_timeout :14` | one controller with a vendor `PtzBackend` trait; the two clamps even disagree on type and range |
| `classify_kind` for alarms | `alarms.rs:86` | `alarms.rs:39` | share the kind enum in `core`, keep the vendor tables |
| `rpc::call` dispatchers (133 and 166 lines) | `rpc.rs:217` | `rpc.rs:205` | a `Dispatch` table in `sdk`; the SDK already owns the request loop |
| `api/fake.rs` fixtures | 1,532 lines | `api/fake.rs` | `bridge-testkit` |
| `account_id_for`, `alarm_picture`, `alarms`, `connect`, `device`, `device_id`, ... same method names | many | many | symptoms of a missing `CloudApi` trait in `sdk` |

Also across LAN and bridges:

- `serials_match` lives in the app (`composition/ptz_routing.rs:36`), but it encodes
  EZVIZ/Hikvision serial tails (untangle SC-02). It belongs next to the device identity in
  `core` (`ids.rs`).
- String-prefix identity checks remain: `names.rs:128,198-200`,
  `composition/detection_area.rs:208` (SD-03 not done; `core::ids` has no typed
  provider-kind).

Estimate: moving `Accounts`, `ApiError`, `PtzController`, the dispatcher and CLI into the
SDK removes roughly 2,500-3,500 lines of duplication and makes the third bridge small.

## 4. Error handling

### Panics in non-test code

- `.unwrap()`: none (the only hits, `autostart.rs:333-354`, are inside a mid-file test
  module).
- `.expect(` in non-test code:
  - allowed with a reason: `bridge/src/proto/message.rs:142`, `proto/schema.rs:171`,
    `bridge-ezviz/session.rs:121`, `bridge-imou/session.rs:74` (the last two are the
    duplicated `wire`).
  - not annotated: `app/perf.rs:42`, `lan/presets.rs:63`, `media/recorder.rs:339`
    (`t.join().expect("writer thread panicked")`, a writer panic takes the caller down),
    `bridge-testkit/fake/mod.rs:81`, `fake/state.rs:58`.
- `panic!`/`unreachable!`: `app/build.rs:76,79`, `app/clip.rs:237`
  (`unwrap_or_else(|| unreachable!())`), `bridge-imou/api/fake.rs:79`.

### Swallowed errors (`let _ =` per crate)

media 39, app 34, ezviz 29, bridge 16, testkit 10, imou 7, lan 6, core 2, config 1.
Ones that matter:

- `app/ui/add_camera.rs:440`: the result of deleting a stored credential is dropped, so a
  failed delete leaves a secret behind silently. (`lan/provider.rs:217-218` does log it.)
- `app/composition/mod.rs:218`: `let _ = lan.probe().await`.
- `bridge-imou/ptz.rs:100-154`: `move_ptz` results ignored; a failed move looks like
  success.
- `bridge-ezviz/stream.rs:247,351,484,613,620,656`.
- `media/runner.rs:268-336`: nine `ctrl.send(...)` results dropped; `media/pipeline/mod.rs`
  many `events.try_send` (acceptable for a lossy event channel, but undocumented).
- `bridge/host/supervisor.rs:219-557`, `bridge/host/rpc.rs:101,446`.
- `app/update/mod.rs:346,371,432,434` (`remove_file`), `notify_toast.rs:114,137,230`.
- `config/atomic.rs:23`, `lan/device.rs:448`, `lan/onvif/mod.rs:216`,
  `lan/onvif/ptz.rs:170-186`.
- Dead placeholders `let _ = (s, serial, ...)` in `bridge-ezviz/api/mod.rs:506-691`
  (~20 default trait methods): they silence unused-argument warnings and hide that
  the trait has too many defaults.
- `.ok()` discards: `app/composition/quick.rs:133,205`, `gamepad/gilrs_source.rs:34`,
  `update/winhttp.rs:109`, `bridge-ezviz/api/wire.rs:424`, `lan/onvif/mod.rs:210`.
- `unwrap_or_default` hides parse failure: app 31, ezviz 17, imou 12, testkit 11,
  lan 7, config 5, media 5, bridge 4.

### Logging and secret leakage

No leak was found. Evidence:

- `SecretValue` (`bridge/proto/methods.rs:103-110`) has a hand-written redacting `Debug`;
  `bridge-sdk::Secret` (`sdk/lib.rs:46-63`) redacts `Debug` and `Display`;
  `core/redact.rs`, the stderr redactor `bridge/host/stderr.rs`, and the
  `KeyringSecretStore` `Debug`.
- `bridge-ezviz/api/http.rs:1017` drops the `reqwest` Display (it embeds the URL).
- Session and token fields are `SecretString`: `ezviz/api/mod.rs:49,111`,
  `imou/api/mod.rs:51`, `imou/api/client.rs:228-294`.
- Bridge `log(...)` calls only log `e.to_string()` of already-sanitised errors
  (`ezviz/ptz.rs:167`, `session.rs:858`, both `main.rs`).

Weak spots (hygiene, not leaks today):

- `bridge-imou/api/models.rs:44-48` `TokenData` derives `Debug` with a plain
  `access_token: String`; `bridge-ezviz/api/wire.rs:175-180` `LoginSession` holds
  `session_id: Option<String>` with no `Debug` today, which is safe only by accident.
  A later `#[derive(Debug)]` would leak. Wrap in `SecretString` at deserialisation.
- `app/ui/add_camera.rs:52` `secret: String` is a plain edit buffer in UI state (comment
  says it goes only to the store; `Zeroize` or `SecretString` would enforce it).
- `bridge-ezviz/api/fake.rs:47` and `bridge-testkit/fake/state.rs:44` hold plain
  passwords/tokens; test-only, fine.
- `bridge/host/provider.rs:173` logs `account = %meta.account_id` (an id, not a secret,
  but the id format is not documented as non-sensitive).
- `bridge/host/provider.rs:1318` warns that a stream URL had userinfo and does not print
  it. Good.
- Console `println!` paths in `main.rs:93,100,109` print only the camera name the user
  typed.

## 5. Test gaps

Test volume is high (the `tests/` crate has 17 files, ~5,900 lines; `ui_smoke.rs`,
`media_session.rs`, `bridge_*`, `onvif_*`, `sentinel`, `device_loss`, `perf`). Gaps:

### Logic without tests

- app: `composition/alarms.rs`, `composition/cloud.rs`, `ui/icons.rs` (772 lines),
  `update/fake.rs`; `i18n/en.rs`/`vi.rs` rely on a completeness test in `i18n/mod.rs`.
- media: `ffmpeg_check.rs`, `secret.rs`, `audio/sink.rs` (only `FakeSink`),
  `talk/capture.rs`, `pipeline/decode_cpu.rs` (2 tests), `decode_hw.rs` (3).
- bridge: `host/spawner.rs`, `proto/codes.rs`, `host/errors.rs` (1 test).
- lan: `onvif/device.rs` and `onvif/ptz.rs` (0 inline tests; covered only through
  `tests/onvif_*.rs`), `device.rs` 747 lines with 3 tests (`do_probe` is 134 lines),
  `provider.rs` 1 test, `onvif/media.rs` 1 test.
- core: `accounts.rs`, `sync.rs`.
- config: `migrate.rs` has 1 test for a migration path that will grow.
- ezviz/imou: no cross-bridge contract test that both satisfy the same SDK behaviour.

### Public functions in core crates

Most are covered; the untested modules above are the exceptions. A coverage run was not
done (read-only audit), so this is by inspection of `#[test]` counts.

### UI logic mixed with egui drawing

Per-file inline test counts (lines): `tile.rs` 25 (1,362), `theme.rs` 18, `add_camera.rs`
18 (1,430), `ptz.rs` 17 (1,338), `import.rs` 16, `bridges.rs` 15, `notifications.rs`
12, `grid.rs` 11, `mod.rs` 11 (2,066), `modal.rs` 10, `playback.rs` 11, `settings.rs` 7
(984), `quick.rs` 4, `detection_area.rs` 4, `record.rs` 1 (129), `snapshot.rs` 2,
`pad_settings.rs` 1, `live_quality.rs` 1, `icons.rs` 0.

Decisions that sit inside drawing functions and so cannot be unit-tested without an egui
context: toolbar enable/disable logic (`ui/mod.rs:568`), notification filtering and
paging (`ui/notifications.rs:228`), settings sections (`ui/settings.rs:466`), grid tile
state and assignment (`ui/grid.rs:218`), playback target-at-time (`ui/playback.rs`,
already extracted as a pure function and called from `state.rs:1062`). `ui_smoke.rs`
renders headless and is the only drawing safety net.

## 6. Platform seams (Windows-only code)

The owner wants Android, iOS, macOS, Linux later.

### Already behind a trait (good)

| Concern | Trait | Windows impl | Other impls |
|---|---|---|---|
| Autostart | `RunKey` `app/autostart.rs:35` | `RegistryRunKey` `:147` (installed at `main.rs:160`) | `MemoryRunKey` `:93` |
| Update HTTP | `Http` `app/update/mod.rs:116` | `WinHttpClient` `update/winhttp.rs` (63 `windows` refs) | `FakeHttp`, `OfflineHttp` |
| Bridge process spawn | `Spawner` `bridge/host/spawner.rs` | `JobSpawner` `host/job.rs` (8 refs, Job Object) | test spawners |
| Secrets | `SecretStore` (core) | `KeyringSecretStore` `config/keyring_store.rs:11` (`windows_native_keyring_store`) | memory store |
| GPU decode | device factory `media/device_manager.rs:24` | `D3d11Factory` `media/d3d.rs` (33 refs) | CPU path |
| Audio out | `AudioSink` `media/audio/sink.rs:8` | `wasapi_factory :22`, WASAPI at `:80+` | `FakeSink` |
| Mic | `Microphone` `media/talk/capture.rs:54` | `WasapiMic :60` | fake |
| Gamepad | `PadSource` | gilrs | fake |

Cracks in the "good" ones:

- `media/device_manager.rs:36` exposes `windows::...::ID3D11Device` in the trait, so the
  trait is not portable. A macOS (VideoToolbox/Metal), Linux (VAAPI) or Android
  (MediaCodec) impl cannot satisfy it.
- `KeyringSecretStore` is linked unconditionally; the Windows native store is chosen
  without `cfg`.

### Not behind a trait, and not `cfg`-gated

| Place | What | Evidence |
|---|---|---|
| `app/single_instance.rs` | mutex, hidden window, `message_box_error :260`, `system_ui_language_is_vietnamese :280`, `system_uses_light_theme :288`, network-change notify `:418`, `WM_POWERBROADCAST`, `GetModuleHandleW :328`, `RegisterClassW :342`, `CreateWindowExW :371` (17 refs) | called from `main.rs:75`, `paths.rs:99`, `i18n/mod.rs:70,78`, `ui/theme.rs:873-875` |
| `app/perf.rs` | `GetProcessTimes`, process memory | `perf.rs:165-169` |
| `app/detect/worker.rs` | `GetProcessTimes` | `:373,666-680` |
| `app/notify_toast.rs` | WinRT toast with `#[cfg(windows)]` at `:192`, stub at `:248`, global statics `set_wake_fn`, `take_pending_activations` | |
| `ui/settings.rs` | `#[cfg(windows)]` blocks inside drawing code | `:724,744,759,770,797` |
| `ui/import.rs` | `#[cfg(windows)]` in UI | `:772` |
| `media/pipeline/pipe.rs` | Windows named-pipe server, `current_user_sid` (18 refs) | `:450,565`; this is the transport for bridge helper video |
| `media/ffmpeg_check.rs` | raw `kernel32` `LoadLibraryExW`/`FreeLibrary` | `:24-27` |
| `media/runner.rs` | `windows` refs | `:172` |
| `bridge-ezviz/stream.rs` | helper process under `#[cfg(windows)]` | `:94,234,1250,1546`; `tests/stream_flow.rs:6` is `#![cfg(windows)]` |
| `camdeck-app/src/main.rs` | `#![windows_subsystem = "windows"]` | top of file |
| `helpers/ezviz-cas` | i686 vendor DLLs, `windows-sys` | whole helper |
| Cargo | `windows` is a normal dependency of app, media and bridge (`host`) | `Cargo.toml` of each |

Important: OS language and theme detection (`single_instance.rs:280,288`) are used by
`i18n` and `theme`, so those platform-neutral modules are Windows-coupled through a
module that is named for something else.

Also not portable: `ui/modal.rs:743,958` native popup viewports; frameless window
border and title bar (`ui/titlebar.rs`) assume desktop Windows chrome; the ffmpeg DLL
name `avcodec-63.dll` in `scripts/env.ps1` and `ffmpeg_check.rs`. Android and iOS also
cannot run bridge sidecar processes at all, so the `Spawner` seam will need an in-process
variant there.

## 7. Hardcoded user-facing strings outside the i18n catalogue

The catalogue is `app/src/i18n/{mod,en,vi}.rs`. A scan for string literals passed to
egui `label`/`button`/`on_hover_text`/`hint_text` found none that carry user text (the only
hits are `"-"`, `":"`, `""`, and test text `"Header"` at `ui/modal.rs:1299,1358`).
Users see translated text almost everywhere. Remaining places where text reaches the
user without `i18n::t(Key::..)`:

| Location | String | Note |
|---|---|---|
| `ui/settings.rs:33-34` | `"folder is on the system drive"`, `"folder path is not absolute"` | `Display` of `DirRejected`; `i18n/mod.rs:1317` maps it to keys for the UI, so this only shows up in logs, but it is the only English UI string in `ui/` |
| `ui/tile.rs:21` | `PTZ_PROBE_FAILED` Vietnamese constant | labelled "Vietnamese default"; bypasses locale |
| `paths.rs:90` | `DATA_DIR_ERROR` Vietnamese constant | used by `i18n::data_dir_error()` as fallback; shown in a Win32 message box (`paths.rs:99`) before i18n is ready |
| `main.rs:75` | message-box text | via `single_instance::message_box_error` |
| `main.rs:93,100,109` | `println!` CLI diagnostics in English | developer CLI, acceptable |
| `ui/about.rs:15-19` | author email, site, GitHub, licence URLs | data, but not in the catalogue; fine |
| `state.rs:97` `Banner { kind, text: String }`, created at `state.rs:1017,1041,1304,1628,2159` | the banner text is already a formatted `String` at reduce time | a language switch does not re-translate banners already queued; this is a design gap, not a missing key |
| `composition/talk.rs:171,174` | `"probe failed: {e}\ntalk: no\n"` | stderr diagnostics |
| `composition/runtime.rs:163,368` | `"no installer launcher configured"`, `"bridge is not running"` | error strings that can flow into banners; check with `i18n` |

Other user-visible risks: `i18n/mod.rs:1792` falls back to `C:\Windows` via `WINDIR`;
`i18n/en.rs` and `vi.rs` each carry a 590-line match with 27 and 23 `match_same_arms`
clippy hits (duplicate strings that could share a key).

Summary: the catalogue is well kept. The redesign should keep the `Key` enum but
replace the two giant `lookup` matches with a table or generated data, because a
redesign adds and removes dozens of keys.

## 8. Clippy pedantic counts (counting only)

2,150 unique pedantic warnings. By crate: app 999, media 341, ezviz 187, tests 137,
imou 104, lan 102, bridge 85, config 69.

| Count | Lint | Top crates |
|---:|---|---|
| 673 | `must_use_candidate` | app 472, media 44, lan 35 |
| 186 | `missing_errors_doc` | lan 27, app 26, imou 24 |
| 175 | `doc_markdown` | media 38, app 35, tests 30 |
| 134 | `assert_is_empty` | app 69, ezviz 33, media 9 |
| 115 | `cast_possible_truncation` | app 60, media 31, ezviz 11 |
| 100 | `borrow_as_ptr` | media 71, app 24 (FFI/Windows) |
| 94 | `cast_precision_loss` | app 83 |
| 94 | `redundant_closure_for_method_calls` | media 31, imou 24, ezviz 15 |
| 86 | `unreadable_literal` | tests 72, imou 13 |
| 58 | `match_same_arms` | app 52 (27 `i18n/en.rs`, 23 `i18n/vi.rs`) |
| 48 | `map_unwrap_or` | app 14, ezviz 10 |
| 46 | `too_many_lines` | app 25, media 7, ezviz 5 |
| 36 / 32 | `cast_possible_wrap` / `cast_sign_loss` | media 20 / app 18 |
| 21 | `needless_pass_by_value` | app 6, media 4 |
| 15 | `struct_excessive_bools` | app 3, ezviz 3, core 2 |
| 13 | `assigning_clones` | app 9 |
| 13 | `format_push_string` | app 11 |
| 9 | `unused_async` | imou 3, ezviz 2, bridge 1 |
| 9 | `unchecked_time_subtraction` | app 6 |
| 4 | `missing_fields_in_debug` | core 2, app 2 (check these do not hide secrets) |
| 4 | `missing_panics_doc` | bridge 2 |

Meaningful ones: `too_many_lines`, `struct_excessive_bools`, `match_same_arms`,
`unchecked_time_subtraction` (possible `Instant` underflow panics), `unused_async`,
`missing_fields_in_debug`. The rest are style noise. Do not turn pedantic on workspace
wide; enable the five meaningful lints only.

## 9. Status of the earlier untangle plan

| Item | State at `9a72f21` |
|---|---|
| ADR-U01 / GM-01 split `wiring.rs` | Done: `composition/{mod,runtime,tiles,ptz_routing,ptz_fallback,cloud,alarms,clip,quick,talk,maintenance,detection_area}.rs`; compat shim `lib.rs:31`. But `mod.rs` still has the 692-line `apply` and `ui` still imports `wiring::serials_match` |
| ADR-U02 / HL-01 `CONFIG_WRITE` | Done: no occurrence of `CONFIG_WRITE` |
| SD-01 `PresetToken` alias | Done: no occurrence in app |
| SD-02 duplicated `lock` | Partly: `core/src/sync.rs:8` exists and the app uses it; three copies remain in the bridges (section 3) |
| SD-03 string prefix `"lan:"` | Not done: `names.rs:128,198-200`, `composition/detection_area.rs:208` |
| HL-02 / ADR-U03 egui temp memory | Mostly done: `DialogContext` exists (`ui/mod.rs:59`); `insert_temp` is left only in `ui/detection_area.rs:231-241` and `ui/modal.rs:466,518` (small local state) |
| GM-02 `supervisor.rs` / GM-03 `session.rs` | Not done: 1,380 and 1,928 lines now; the latter is 40 inline tests plus a 255-line `next` |
| NL-04 `Runtime` holds GPU/ffmpeg state | Not done: `runtime.rs:104` |
| NL-01 `BridgeAccountStore` implemented in the app | Not re-checked |
| `SessionTuning` (ADR-U04 timing knobs) | Present: `media/session.rs:51` |

## 10. Prioritised refactor backlog (top 15)

Size: S = under a day, M = 1-3 days, L = a week or more. "Redesign" column: **unblocks**
= should happen before the UI redesign; **waits** = do after the redesign settles the
view and message set; **independent** = can run in parallel with it.

| # | Goal | Files | Risk | Size | Tests needed first | Redesign |
|---|---|---|---|---|---|---|
| 1 | Introduce a `platform` seam module (`single_instance`, `perf`, `notify_toast`, OS language/theme, message box, named pipe) with `cfg` impls and a `NullPlatform` stub; move OS language/theme out of `single_instance.rs` | `app/src/single_instance.rs:260-418`, `perf.rs:165-169`, `detect/worker.rs:373,666-680`, `notify_toast.rs:192-248`, `i18n/mod.rs:70,78`, `ui/theme.rs:873-875`, `ui/settings.rs:724-799`, `ui/import.rs:772` | M: touches startup | Tests for language/theme detection through a fake `Platform`; keep `ui_smoke.rs`; a `cargo check --target x86_64-unknown-linux-gnu` job as the gate | **unblocks** (theme and settings are redesigned) |
| 2 | Make the GPU and pipe traits portable: no `ID3D11Device` in `DeviceFactory`; abstract the helper-video transport (named pipe -> trait with Windows pipe, Unix socket impls) | `media/device_manager.rs:24,36`, `media/d3d.rs`, `media/pipeline/pipe.rs:450,565`, `composition/runtime.rs:10,29-30,104` | L: decode path | Existing `tests/media_session.rs`, `helper_decode.rs`, `device_loss.rs` must pass; add a trait-level fake-device test | independent |
| 3 | Fix the app layering: move `DirRejected`/`accept_dir` to `config` or a neutral module; `target_at_time` and `serials_match` to `core`; stop `i18n`/`state`/`clip`/`names` importing `ui::*`/`composition::*` | `state.rs:1062`, `i18n/mod.rs:1317`, `clip.rs:14`, `names.rs:11`, `ui/bridges.rs:29`, `ui/grid.rs:24`, `ui/notifications.rs:43` | S | Existing tests; add a `tests/layering.rs` that fails on `crate::ui` imports from `state`/`i18n`/`clip`/`names` | **unblocks** |
| 4 | Add an app-level view-model layer so `ui/` only sees app types (`CameraView`, `ThemeView`, `LoginStepView`), not `camdeck_config`/`lan`/`bridge::host`/`media` | `ui/add_camera.rs:16,22-23`, `ui/bridges.rs:18-21`, `ui/grid.rs:11,15-16`, `ui/tile.rs:12-13`, `ui/settings.rs:15,132,494`, `ui/detect_overlay.rs:17,25-27`, `state.rs:11-26` | M-L | Existing per-widget unit tests; add view-model conversion tests | **unblocks** (the redesign should be built on top of it) |
| 5 | Split pure logic out of the biggest drawing functions into testable `*_model` fns: toolbar, notification filter/paging, settings sections, grid assignment | `ui/mod.rs:568,269`, `ui/notifications.rs:228`, `ui/settings.rs:466`, `ui/grid.rs:218`, `ui/playback.rs:585` | M | Snapshot-style tests of the model before extraction; `ui_smoke.rs` stays | **waits** (the redesign rewrites the drawing) |
| 6 | Split `state::update` (105 arms) into per-area reducers (`tiles`, `dialogs`, `settings`, `alarms`, `playback`, `banners`), keep `Msg` as one enum or nest it by area | `state.rs:357-550,1069` | M: large but well tested | The 47 inline tests in `state.rs` plus `tests/ui_smoke.rs`; add a test that every `Msg` variant is routed | **waits** (the message set changes with the UI) |
| 7 | Split `composition::apply` (56 `Effect` arms, 692 lines) into one handler per area, and give effects a type per area | `composition/mod.rs:252-945` | M | Effect->handler routing test; the existing `composition/` tests | **waits** (mirror #6) |
| 8 | Grow `camdeck-bridge-sdk` into the real bridge framework: move `Accounts`, `CloudError`, `PtzController`+backend trait, dispatcher, arg parsing, TLS init, `wire`/`lock` (delete duplicates); then fold `fake.rs` into `bridge-testkit` | `bridge-ezviz/{rpc,session,ptz,alarms,main,api/mod,api/http:93}.rs`, `bridge-imou/{rpc,session,ptz,alarms,main,api/mod,api/client:36}.rs`, `bridge-sdk/src/` | M-L | A shared contract test run against both bridges' fake mode (`bridge-testkit`), and a PTZ stop-timer test for each | independent |
| 9 | Delete the leftovers of finished untangle items: three local `lock` fns, `"lan:"` prefix checks (add a typed `ProviderKind` in `core::ids`), `wiring` compat shim, `let _ = (s, serial, ..)` placeholders | `bridge-ezviz/session.rs:138`, `stream.rs:206`, `bridge-imou/session.rs:77`, `names.rs:128,198-200`, `composition/detection_area.rs:208`, `lib.rs:31`, `bridge-ezviz/api/mod.rs:506-691` | S | Compile + existing suite | independent |
| 10 | Stop silent failure on important paths: log or surface the result of credential delete, PTZ move, `ctrl.send`; replace `recorder.rs:339` `expect` | `ui/add_camera.rs:440`, `bridge-imou/ptz.rs:100-154`, `media/runner.rs:268-336`, `media/recorder.rs:339`, `composition/mod.rs:218` | S-M | A fake-failing store/backend test for each (delete fails, move fails -> a visible error / log line) | independent |
| 11 | Harden secret types at the wire edge: `SecretString` for `TokenData.access_token` and `LoginSession.session_id`, `SecretString`/zeroize for the add-camera edit buffer; add a `Debug` leak test | `bridge-imou/api/models.rs:44-48`, `bridge-ezviz/api/wire.rs:175-180`, `ui/add_camera.rs:52` | S | A test that formats `{:?}` of each type and asserts the secret is absent | independent |
| 12 | Replace the giant i18n `lookup` matches with a table and add a locale completeness test; make `Banner` carry a `Key` plus args instead of a rendered `String`; move `DirRejected` text and the two Vietnamese constants to the catalogue | `i18n/en.rs:5`, `i18n/vi.rs:5`, `i18n/mod.rs:1317,1792`, `state.rs:97,1017,1041,1304`, `ui/tile.rs:21`, `paths.rs:90`, `ui/settings.rs:33` | M | The existing i18n completeness test; a language-switch test of queued banners | **waits** (the redesign edits most keys) |
| 13 | Split `media/session.rs` (1,928 lines; state machine and 40 tests) into `machine` plus `tests/`, and shrink `Machine::next` (255 lines); likewise split `runner.rs` and `bridge/host/provider.rs` (1,965), `supervisor.rs` (1,380) | `media/session.rs:273`, `media/runner.rs`, `bridge/host/provider.rs`, `bridge/host/supervisor.rs` | M: core of playback | `tests/media_session.rs` (911 lines) and `tests/bridge_supervisor.rs`/`bridge_provider.rs` are the net; add a transition-table test | independent |
| 14 | Close the test gaps in logic crates: `lan/device.rs` (`do_probe`), `lan/onvif/{device,ptz,media}.rs`, `bridge/host/{spawner,errors}.rs`, `config/migrate.rs`, `media/{ffmpeg_check,secret,talk/capture}.rs`, `composition/{alarms,cloud}.rs` | listed in section 5 | S-M | This item is the tests themselves; use the existing onvif/mediamtx fixtures | independent; do before #2 and #13 |
| 15 | Bridge sandbox follow-up and mobile bridge story: in-process `Spawner` variant for iOS/Android, plus the hardening in `docs/refactor/bridge-sandbox-follow-up.md`; update `docs/architecture.md` (nine -> eleven packages) | `bridge/host/spawner.rs`, `host/job.rs`, `docs/architecture.md`, `docs/refactor/bridge-sandbox-follow-up.md` | L | Spawner contract tests that both impls pass | independent (needs #1, #2, #8) |

Suggested order: 14 -> 3 -> 9 -> 10 -> 11 (cheap, safe, no redesign dependency), then
1 -> 4 -> 8 (the real unblockers), then the redesign, then 5/6/7/12, with 2, 13 and 15
as parallel tracks.

## Limits of this audit

- No code was run apart from clippy; no coverage tool was used, so test gaps come from
  inspection of `#[test]` counts and the `tests/` crate.
- "Non-test code" is approximated as text before the first `#[cfg(test)]` per file.
- The i18n scan only looks at string literals next to egui widget calls and at literals
  with prose; strings built in helper functions elsewhere may be missed.
- NL-01 to NL-03 from the old plan were not re-verified.
