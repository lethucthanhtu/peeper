# Camera Flip / Mirror / Rotate Research & Fix Plan

Date: 2026-12-06  
Base commit: `35c1166` (0.5.9)  
Companion static RE notes: [docs/recon/ezviz-flip-mirror.md](../recon/ezviz-flip-mirror.md), [docs/recon/ezviz-quick-controls.md](../recon/ezviz-quick-controls.md), [docs/recon/imou-api.md](../recon/imou-api.md).

Evidence tags used throughout:
- **Verified code** — read directly in this worktree.
- **Verified binary RE** — read-only disassembly/string audit of `E:\Applications\Ezviz Studio` (never executed).
- **Verified H8c XML** — read-only cached ability XML in `E:\Applications\Ezviz Studio\Abilities`.
- **Vendor docs** — official vendor or ONVIF specification.
- **Hypothesis** — requires the post-implementation live check on real hardware (§6).

---

## 1. Current CamDeck State & Why Flip Fails or Does Nothing Today

### 1.1 Existing wiring across layers (**Verified code**)

| Layer | Location | Current behaviour |
|---|---|---|
| Core caps & trait | `src/camdeck-core/src/caps.rs:315-319, 464-496`; `src/camdeck-core/src/traits.rs:318-325` | `ControlCaps.image_flip: bool` and `QuickControl::ImageFlip` exist; `QuickControls::{get, set}` returns a plain `bool` (no distinction between stateful read-back and stateless toggle). |
| Bridge protocol & schema | `docs/bridge-protocol.md:264, 468, 479`; `src/camdeck-bridge/src/proto/methods.rs:358-360, 1198-1200, 1414`; `src/camdeck-bridge/schema/camdeck-bridge-1.schema.json` | `ControlCaps.imageFlip: bool`, `SettingKey::ImageFlip` (`"imageFlip"`, `ValueType::Switch`), and additive `SettingResult.unverified: bool` (currently always `false`). |
| Bridge host | `src/camdeck-bridge/src/host/provider.rs:907, 936, 1016-1022, 1047-1056` | Maps `QuickControl::ImageFlip` <-> `SettingKey::ImageFlip` and enforces `caps.image_flip` (`Error::NotSupported` before RPC). |
| EZVIZ bridge | `src/camdeck-bridge-ezviz/src/api/wire.rs:446-461`; `src/camdeck-bridge-ezviz/src/api/http/controls.rs:25-26, 250-264, 485-506`; `src/camdeck-bridge-ezviz/src/controls.rs:280-288, 381-401`; `src/camdeck-bridge-ezviz/src/devices.rs:105` | Sets `image_flip = true` if `supportExt["37"] > 0` (`SupportMirrorCenter`) or `FEATURE_INFO.*.Video.VideoAdjustment.ImageFlip.enabled` exists. Writes via IoT `PUT /v3/iot-feature/feature/{SERIAL}/Video/1/VideoAdjustment/ImageFlip` when `image_flip_iot` is present, else falls back to legacy `PUT /v3/basics/v1/devices/{serial}/1/CENTER/mirror` guarded by an in-memory `Latched.flipped` boolean. |
| Imou bridge | `src/camdeck-bridge-imou/src/devices.rs:111`; `src/camdeck-bridge-imou/src/rpc.rs:111-136`; `src/camdeck-bridge-imou/src/api/client.rs:544-588, 600-735` | Historical (pre-Phase 2): hardcoded `image_flip: false`, omitted `"imageFlip"` from `initialize` capabilities and returned `Err(ApiError::NotSupported)` for `SettingKey::ImageFlip`. Phase 2 (2026-12-06) implemented `FrameReverse` support. |
| LAN / ONVIF provider | `src/camdeck-lan/src/device.rs`; `src/camdeck-lan/src/onvif/` | No `QuickControls` implementation (`image_flip: false`); no ONVIF `Rotate` SOAP calls. LAN tiles borrow `quick_controls` from a serial-matched cloud twin (`src/camdeck-app/src/composition/quick.rs:57-85`). |
| Desktop UI & state | `src/camdeck-app/src/ui/audio.rs:240-245`; `src/camdeck-app/src/ui/quick.rs:73-91`; `src/camdeck-app/src/quick.rs:18-196`; `src/camdeck-app/src/ui/tile.rs:1287` | Flip appears in the tile's **More** menu (`ui/quick.rs:80`). Purely camera-side RPC; no local UV/software flip exists. |

### 1.2 Root causes behind "Flip does nothing"

1. **`feature_video_section` misses `"Video_1"` and IoT write hardcodes `/Video/1/` (`wire.rs:446-461`, `http/controls.rs:495`) — Verified code.**  
   `feature_video_section` checks only `entry.get("Video")`. Newer EZVIZ IoT `FEATURE_INFO` payloads frequently key the video resource as `"Video_1"` — the bridge's own tap-to-point call right below (`http/controls.rs:508, 530`) uses `/v3/iot-feature/action/{SERIAL}/Video_1/1/...`. If H8c reports `"Video_1"` (or a non-`"1"` `localIndex`), `opt.image_flip_iot` stays `None` and the IoT path is never used.
2. **Silent fallback and in-memory latch no-op (`controls.rs:381-401`) — Verified code.**  
   Every `settings.set(ImageFlip, on)` re-fetches full pagelist `optionals(accounts, serial).await.ok()`. Any transient pagelist failure is swallowed by `.ok()`, silently dropping an IoT-capable camera onto the legacy path:
   ```rust
   } else if self.latched(serial).flipped != on {
       self.call(..., |api, s, serial| api.flip(&s, &serial)).await?;
       self.lock().entry(...).or_default().flipped = on;
   }
   ```
   When `latched.flipped == on` (for instance, after an app restart when the camera is already flipped, or after the user flipped it in the EZVIZ mobile app), the bridge sends **zero HTTP requests** and returns `Ok(SettingResult { value: on, unverified: false })`. Meanwhile `settings.get(ImageFlip)` returns the uninitialized `false` latch with `unverified: false`, misrepresenting an unknown state as "upright".
3. **No refusal diagnostics on either EZVIZ flip call (`http/controls.rs:263, 505`) — Verified code.**  
   Both `flip_impl` and `set_image_flip_iot_impl` use `self.authorised(rb)` instead of `self.read_reply(rb, ...)` (which `sensitivity_impl` and `motion_area_impl` already use to log HTTP status, vendor error code, sanitized message, and JSON shape via `log_refusal`). When the cloud rejects the call, the bridge logs nothing about the refusal and the UI simply snaps back with a generic banner.
4. **EZVIZ Studio uses CAS `DisplayCtrl`, not HTTP `/mirror` (`ezviz-flip-mirror.md`) — Verified binary RE + Hypothesis.**  
   `PUT /v3/basics/v1/devices/{serial}/1/CENTER/mirror` came from `pyEzvizApi` and has never been sent to the owner's H8c (`docs/recon/ezviz-quick-controls.md:3`). EZVIZ Studio itself has zero HTTP flip endpoints in `LibDataAccess.dll` and instead sends CAS `DisplayCtrl` XML (`0x3466`/`0x2036`). Whether H8c firmware accepts `/v3/basics/v1/devices/{serial}/1/CENTER/mirror` or requires IoT `Video_1` / CAS `DisplayCtrl` is unproven until the live check runs.
5. **UI click race (`src/camdeck-app/src/ui/quick.rs:80`) — Verified code.**  
   Quick-control buttons pass `enabled = true` even while `state.quick.busy(id, c)` is `true`. On a stateless toggle endpoint, a double-click while the first request is in flight fires two toggles that cancel each other out.
6. **Pure-LAN cameras are unimplemented — Verified code.**  
   Pure-LAN/ONVIF devices have no `QuickControls` implementation. (Imou was unimplemented when this was written; Phase 2 added `FrameReverse` support.)

---

## 2. Protocol Findings by Vendor & Transport

### 2.1 EZVIZ (H8c)

Cached H8c ability XML (`IPCFrontParameter.xml`, **Verified H8c XML**) proves the H8c hardware supports all four mirror modes (`<Mirror><Range>0,1,2,3</Range><Default>0</Default></Mirror>`: `0` normal, `1` horizontal, `2` vertical, `3` centre/180°).

| Channel | Endpoint / Command | Parameters / Values | Read state? | Capability flag to read first | Status & evidence |
|---|---|---|---|---|---|
| **Consumer Cloud v3 IoT** (`api*.ezvizlife.com`) | `PUT /v3/iot-feature/feature/{SERIAL}/{resource}/{localIndex}/VideoAdjustment/ImageFlip` | JSON `{"value":{"enabled":true\|false}}` | **Yes** (`FEATURE_INFO` `VideoAdjustment.ImageFlip.enabled`) | Presence of `VideoAdjustment.ImageFlip` under `Video` or `Video_1` in `FEATURE_INFO` | **Verified code** (hardcoded `Video/1` bug); H8c presence **Hypothesis**. |
| **Consumer Cloud v3 Legacy** (`api*.ezvizlife.com`) | `PUT /v3/basics/v1/devices/{serial}/{ch}/CENTER/mirror` | Empty body; stateless 180° toggle | **No** | `supportExt["37"] == "1"` (`SupportMirrorCenter`) | **Verified code** (from `pyEzvizApi`); H8c live acceptance **Hypothesis**. |
| **Official Open Platform** (`*open.ezvizlife.com` / `open.ys7.com`) | `POST /api/lapp/device/ptz/mirror` | Form `accessToken`, `deviceSerial`, `channelNo=1`, `command`: `0` up-down, `1` left-right, `2` centre (180°) | **No** | Device capability `support_mirror_center` (or error `60020` unsupported) | **Vendor docs**; not used (paid developer keys; ADR-0042 keeps consumer cloud). |
| **EZVIZ CAS** (used by EZVIZ Studio) | `CASClient_DisplayCtrl` (`0x3466` CAS relay / `0x2036` direct to device) | XML `<Request><OperationCode>...</OperationCode><Mirror Command="CENTER" Channel="1"/></Request>` -> `<Response><Result>0</Result><Detail Channel="1" Command="CENTER"/></Response>` | **No** (stateless 180° toggle) | `ptz_center_mirror` / `supportExt["37"]` | **Verified binary RE** (`docs/recon/ezviz-flip-mirror.md`). Only needed as fallback if live check proves both HTTP v3 endpoints fail on H8c; prefer pure-Rust CAS protocol over loading `libCASClient.dll` in production (since `ezviz-cas` streams in pure Rust with zero vendor DLLs). |
| **LAN ISAPI** (`http://<ip>:80/ISAPI/...`) | `PUT /ISAPI/Image/channels/1/imageFlip` (`<ImageFlip><enabled>true</enabled><ImageFlipStyle>CENTER</ImageFlipStyle></ImageFlip>`) | `ImageFlipStyle`: `LEFTRIGHT`, `UPDOWN`, `CENTER` | Yes (`GET .../imageFlip`) | `GET /ISAPI/Image/channels/1/capabilities` | Unlikely on H8c (`docs/recon/ezviz-protocols.md:77`: consumer EZVIZ strips port-80 ISAPI; `HCGeneralCfgMgr.dll` lacked this path). |

### 2.2 Imou (`camdeck-bridge-imou`)

Imou Open Platform (`openapi.easy4ip.com`, **Vendor docs** — Device Video Screen Configuration) provides a clean, stateful 180° reverse API that matches the signed envelope already used by `src/camdeck-bridge-imou/src/api/client.rs`:

- **Capability flag to read first:** Ability token **`FrameReverse`** (case-insensitive `has_token("framereverse")`) in `deviceAbility` or `channelAbility` returned by `POST /openapi/listDeviceDetailsByPage`.
- **Read state:** `POST /openapi/frameReverseStatus`
  - Request `params`: `{ "token": "<accessToken>", "deviceId": "<serial>", "channelId": "0" }`
  - Response `result.data`: `{ "direction": "normal" | "reverse" }` (`"reverse"` -> `true`, `"normal"` -> `false`).
- **Write state:** `POST /openapi/modifyFrameReverseStatus`
  - Request `params`: `{ "token": "<accessToken>", "deviceId": "<serial>", "channelId": "0", "direction": "normal" | "reverse" }`
  - Response: standard `{ "result": { "code": "0", "msg": "..." } }` envelope.
- **Newer IoT property note (**Vendor docs**):** Newer Imou IoT models also expose property `image.orient.enabled` (`0` normal, `1` reversed); `frameReverseStatus` / `modifyFrameReverseStatus` remains the standard Open Platform endpoint alongside `getDeviceCameraStatus` and `getNightVisionMode`.
- **Local Dahua CGI:** `configManager.cgi?action=getConfig&name=VideoInOptions` exists on full Dahua firmwares, but most Imou firmwares omit `/cgi-bin/` (`docs/recon/imou-protocols.md:24, 79`).

### 2.3 ONVIF & Generic RTSP (`camdeck-lan`) — Hardware Flip vs Local Display Flip

- **ONVIF hardware flip (**Vendor docs**):** Lives in ONVIF Media Service (`ver10/media/wsdl` / Media2), **not** Imaging Service:
  1. Probe `GetVideoSourceConfigurations` and `GetVideoSourceConfigurationOptions` for `Extension.Rotate` advertising `Mode` (`ON`/`OFF`) and `DegreeList` containing `180`.
  2. Apply via `SetVideoSourceConfiguration` with `ForcePersistence=true` and `Rotate.Mode="ON", Degree=180` (or `Mode="OFF"`).
  3. **Caveat (**Hypothesis**):** Consumer ONVIF Profile S firmwares (including H8c and many Imou models) frequently omit `Extension.Rotate` or return `ActionNotSupported`; always gate strictly on `GetVideoSourceConfigurationOptions`.
- **Keep hardware flip and local software display flip strictly separate:**
  - **Hardware camera flip (`QuickControl::ImageFlip`):** Changes the sensor/encoder orientation inside the camera, so live view, SD/cloud recordings, OSD timestamp, detection grid, and vendor apps all match. Show only when the camera/bridge confirms hardware capability.
  - **Local display flip (optional future feature, separate UX):** Purely client-side UV rotation in `ui/zoom.rs` / `ui/tile.rs` (plus coordinate inversion for tap-to-point and detection overlays), persisted in `camdeck-config`. Never alias it to hardware `ImageFlip`, because it does not change recordings or other viewers.

---

## 3. Capability Check Design (So the UI Hides Flip When Unsupported)

`ControlCaps.image_flip` (`imageFlip` in `camdeck-bridge/1.2+`) and `SettingKey::ImageFlip` already exist end-to-end, so **no breaking protocol version bump is required**.

1. **Per-provider gating rules:**
   - **EZVIZ:** Set `controls.image_flip = true` when `FEATURE_INFO` contains `VideoAdjustment.ImageFlip` (under `"Video"`, `"Video_1"`, or any `"Video*"` resource) **or** `supportExt["37"] > 0` — tightened after the H8c live check if either endpoint turns out unsupported on H8c.
   - **Imou:** Advertise `"imageFlip": true` in bridge `initialize` capabilities (`rpc.rs:124`) and set per-device `controls.image_flip = has_token("framereverse")` (`devices.rs:111`).
   - **LAN / ONVIF:** Keep `controls.image_flip = false` unless ONVIF `GetVideoSourceConfigurationOptions` explicitly advertises `Rotate` with `180°`.
2. **Honest unknown-state / toggle-only handling (reuses existing `SettingResult.unverified`):**
   - `SettingResult.unverified: bool` (`src/camdeck-bridge/src/proto/methods.rs:1414`, `docs/bridge-protocol.md:479`) already exists on the wire.
   - On EZVIZ legacy `CENTER/mirror` (when `image_flip_iot` is `None`), return `unverified: true` from `settings.get("imageFlip")` so callers know the real sensor orientation cannot be read back, and never drop a user-initiated `settings.set("imageFlip", ...)` behind an unverified initial `flipped = false` latch.
   - Optional additive follow-up (if the UI wants a one-shot "Flip 180°" button vs a stateful toggle): add `image_flip_toggle_only: bool` (wire `imageFlipToggleOnly`, omitted when `false`) or let the UI treat `unverified: true` as a stateless action.
3. **UI hiding and busy-gating:**
   - `composition::quick::offered` already omits `QuickControl::ImageFlip` whenever `caps.controls.image_flip == false`, so unsupported cameras never render the Flip button.
   - In `src/camdeck-app/src/ui/quick.rs:80`, pass `!state.quick.busy(id, c)` for `enabled` so rapid clicks cannot queue colliding flips while an RPC is in flight.

---

## 4. Phased Fix Plan

### Phase 1 — EZVIZ diagnostics, dynamic IoT resource path, and latch fix (`camdeck-bridge-ezviz`) — **Implemented (steps 1–3, 2026-12-06)**
1. **`src/camdeck-bridge-ezviz/src/api/wire.rs`:** *(Done — proved by `feature_video_entry_handles_video_variants_and_local_index_deterministically`, `feature_video_entries_requires_numeric_local_index`, `feature_info_shape_keeps_resource_keys_and_hides_values_and_serials`, `optionals_parses_video_1_and_custom_local_index_image_flip`, `feature_info_log_level_is_info_on_change_and_debug_when_unchanged`)*
   - Generalize `feature_video_section()` (lines 446-461) into `feature_video_entry()` returning `(resource_id: String, local_index: String, Map<String, Value>)` matching `"Video"`, `"Video_1"`, or any key prefixed `"Video"` under both `FEATURE_INFO[serial][localIndex][resource]` (numeric `localIndex`) and `FEATURE_INFO[serial][resource]`.
   - Log sanitized key/type shape (using `describe_shape`, zero values/serials) when `FEATURE_INFO` is parsed so live H8c structure is observable in logs (`info` on change, `debug` when unchanged).
2. **`src/camdeck-bridge-ezviz/src/api/mod.rs` & `src/camdeck-bridge-ezviz/src/api/http/controls.rs`:** *(Done — proved by `iot_image_flip_uses_discovered_resource_identifier`, `flip_and_iot_flip_error_mapping_and_redaction`)*
   - Carry the discovered `(resource_id, local_index)` (default `("Video", "1")`) into `set_image_flip_iot_impl` instead of hardcoding `/Video/1/`.
   - Change `flip_impl` (line 263) and `set_image_flip_iot_impl` (line 505) from `self.authorised(rb)` to `self.read_reply(rb, "image flip")` / `self.read_reply(rb, "image flip iot")` so every cloud refusal logs HTTP status, vendor code, sanitized message, and response shape.
3. **`src/camdeck-bridge-ezviz/src/controls.rs`:** *(Done — proved by `iot_image_flip_does_not_fall_back_on_pagelist_error`, `iot_image_flip_reverts_when_fresh_feature_info_drops_it`, `unsupported_device_hides_and_refuses_image_flip`, `siren_and_flip_report_what_was_sent`, `legacy_flip_reports_unverified_and_sends_request`, `legacy_get_image_flip_returns_latch_on_pagelist_error`)*
   - Cache whether a device has IoT `ImageFlip` (plus its `(resource_id, local_index)`) from device sync/read instead of silently swallowing `optionals()` errors via `.ok()` on write and misrouting an IoT camera to legacy `CENTER/mirror`; revert cached IoT state when fresh feature info drops `ImageFlip`.
   - On legacy `CENTER/mirror`, mark `settings.get` and `settings.set` with `unverified: true`, return the latch on `settings.get` when pagelist fails on legacy-only devices, and use an `Option<bool>` best-effort latch so a fresh bridge sends the first flip while repeated identical `set(on)` writes skip re-toggling the camera.
4. *(Conditional Phase 1b — deferred; only if §6 live check proves both HTTP v3 endpoints fail on H8c)*:
   - Implement pure-Rust CAS `DisplayCtrl` (`0x3466` relay / `0x2036` direct with `<Mirror Command="CENTER" Channel="1"/>`) as the fallback transport, keeping `ezviz-cas` free of vendor DLLs in production.

### Phase 2 — Imou `FrameReverse` support (`camdeck-bridge-imou`) — **Implemented (2026-12-06)**
1. **`src/camdeck-bridge-imou/src/devices.rs:111`:** *(Done — proved by `device_abilities_gate_image_flip_on_frame_reverse`, `image_flip_round_trip_and_unsupported_refusal_through_host`)* Change `image_flip: false` to `image_flip: has_token("framereverse")`.
2. **`src/camdeck-bridge-imou/src/rpc.rs:124`:** *(Done — proved by `image_flip_round_trip_and_unsupported_refusal`, `passes_conformance`)* Add `"imageFlip": true` to bridge `capabilities()`.
3. **`src/camdeck-bridge-imou/src/api/client.rs`:** *(Done — proved by `frame_reverse_status_reads_normal_and_reverse`, `modify_frame_reverse_status_writes_and_maps_errors`)*
   - `get_setting(SettingKey::ImageFlip)` -> `POST /openapi/frameReverseStatus`, map `"reverse"` -> `Switch(true)`, `"normal"` -> `Switch(false)`, unknown -> `ApiError::Protocol`.
   - `set_setting(SettingKey::ImageFlip, Switch(on))` -> `POST /openapi/modifyFrameReverseStatus` with `direction = "reverse" | "normal"`.
4. **`src/camdeck-bridge-imou/src/api/fake.rs`:** *(Done — proved by `image_flip_round_trip_and_unsupported_refusal`, `image_flip_round_trip_and_unsupported_refusal_through_host`, `passes_conformance`)* Add `image_flip: bool` to `CameraSettingsState`, add `"FrameReverse"` to one fake device (and leave it off another to test hiding), and implement `SettingKey::ImageFlip`.
5. **`docs/recon/imou-api.md`:** *(Done — verified in `docs/recon/imou-api.md`)* Document `FrameReverse`, `/openapi/frameReverseStatus`, and `/openapi/modifyFrameReverseStatus`.

### Phase 3 — Desktop UI polish (`camdeck-app`) — **Pending (separate UI lane)**
1. **`src/camdeck-app/src/ui/quick.rs:80`:** Pass `!state.quick.busy(id, c)` to `icons::button(...)` so in-flight toggles cannot be double-clicked.
2. *(Optional)* Handle `unverified: true` on `ImageFlip` read-back by rendering a neutral one-shot button rather than a latched "Off" state.

### Phase 4 — Optional future track (ONVIF / generic RTSP)
- Probe ONVIF `GetVideoSourceConfigurationOptions` for `Rotate` (`180°`) in `src/camdeck-lan/src/onvif/` and expose `QuickControl::ImageFlip` when advertised.
- Separately, if wanted for generic RTSP cameras without hardware flip, add a clearly labelled local-only "Flip view locally" setting in `camdeck-config` + `ui/zoom.rs` / `ui/tile.rs`.

---

## 5. Test Plan (Unit & Integration with Fake Server Fixtures)

1. **EZVIZ HTTP wiremock (`src/camdeck-bridge-ezviz/tests/http_controls.rs`):**
   - `optionals_parses_video_1_and_custom_local_index_image_flip`: pagelist fixture with `FEATURE_INFO["FAKE0001"]["1"]["Video_1"]["VideoAdjustment"]["ImageFlip"] = {"enabled": true}` (and top-level `"Video_1"`), asserting `image_flip_iot == Some(true)` and resource `"Video_1"`.
   - `iot_image_flip_uses_discovered_resource_identifier`: asserts `PUT /v3/iot-feature/feature/FAKE0001/Video_1/1/VideoAdjustment/ImageFlip` with `{"value":{"enabled":false}}`.
   - `flip_and_iot_flip_error_mapping_and_redaction`: asserts `2009` -> `DeviceOffline`, `401` -> `SessionExpired`, `60020`/`2003` -> `Vendor { code }`, and verifies refusal logs never leak fake serials or session IDs.
2. **EZVIZ RPC & host (`src/camdeck-bridge-ezviz/tests/rpc_flow.rs`, `tests/host_controls.rs`):**
   - `iot_image_flip_does_not_fall_back_on_pagelist_error`: transient `optionals()` failure on an IoT camera must return an error and must **not** invoke legacy `Flip`.
   - `unsupported_device_hides_and_refuses_image_flip`: device with neither `supportExt["37"]` nor IoT `ImageFlip` advertises `imageFlip: false`, host rejects with `Error::NotSupported`, and direct RPC returns `-32010` with zero HTTP calls.
   - `legacy_flip_reports_unverified_and_sends_request`: verifies `settings.get` returns `unverified: true` on legacy-only devices and `settings.set` invokes `CENTER/mirror` without a silent latch drop.
3. **Imou HTTP wiremock (`src/camdeck-bridge-imou/tests/http_api.rs`):**
   - `frame_reverse_status_reads_normal_and_reverse`: signed `POST /openapi/frameReverseStatus` parses `"reverse"` -> `true`, `"normal"` -> `false`, invalid -> `ApiError::Protocol`.
   - `modify_frame_reverse_status_writes_and_maps_errors`: signed `POST /openapi/modifyFrameReverseStatus` sends `"direction": "reverse"|"normal"`, maps `DV1007` -> `DeviceOffline`, `TK1002` -> `TokenExpired`.
   - `device_abilities_gate_image_flip_on_frame_reverse`: `listDeviceDetailsByPage` with/without `"FrameReverse"` toggles `controls.image_flip`.
4. **Imou RPC, host & conformance (`src/camdeck-bridge-imou/tests/rpc_flow.rs`, `tests/host_controls.rs`, `tests/conformance.rs`):**
   - Round-trip `settings.get`/`set("imageFlip")` on the `FrameReverse`-capable fake camera; verify `-32010` (`NOT_SUPPORTED`) on the incapable fake camera; confirm conformance suite stays green.
5. **App UI & state (`src/camdeck-app/src/ui/quick.rs`, `src/camdeck-app/src/quick.rs`):**
   - `flip_button_disabled_while_busy`: headless render with `QuickState` pending on `ImageFlip` emits no duplicate `QuickMsg::Set` on click.
   - `flip_button_hidden_when_unsupported`: `composition::quick::offered` omits `ImageFlip` when `caps.controls.image_flip == false`.

---

## 6. Live Checks Needed From the Owner (Post-Implementation)

Phase 1 (steps 1–3) and Phase 2 (plus §5 items 1–4) are implemented; Phase 3 UI polish waits on a separate app lane. None of the live calls below have been run yet. Once built and installed:

1. **EZVIZ H8c read-only capability check (no flip):**
   - Open the H8c tile's **More** menu (runs `settings.get("imageFlip")` only).
   - Check the sanitized EZVIZ bridge log (via `mgrep.py`) for:
     - Whether H8c reports `supportExt["37"] == "1"`.
     - Whether `FEATURE_INFO` includes `VideoAdjustment.ImageFlip`, and under which resource key (`"Video"` vs `"Video_1"`).
   - Confirm **Flip** is visible on H8c and hidden on any camera without flip capability.
2. **EZVIZ H8c controlled flip round-trip (owner watching live feed):**
   - Click **Flip** once: confirm the button disables while in flight, returns without rollback, rotates the live video 180° within ~1–3 s, and matches the EZVIZ mobile app.
   - Click **Flip** again: confirm the picture returns upright.
   - If the first click fails, capture the new `read_reply` refusal log (HTTP status + vendor code + sanitized message) — that tells us immediately whether H8c rejects HTTP v3 and requires Phase 1b (pure-Rust CAS `DisplayCtrl`).
3. **Imou live check (when an Imou camera + Open Platform credentials are available):**
   - Confirm `listDeviceDetailsByPage` returns `FrameReverse` in `deviceAbility`/`channelAbility`.
   - Open **More** menu and confirm `frameReverseStatus` matches the camera's real orientation, then toggle Flip on and back off via `modifyFrameReverseStatus`.
4. **ONVIF capability probe (optional, read-only, if Phase 4 is pursued):**
   - Send ONVIF `GetVideoSourceConfigurations` + `GetVideoSourceConfigurationOptions` to H8c port 80 and check whether `Extension.Rotate` lists `180`.

---

## 7. 0.5.11 live failure on the H8c (2026-12-07)

The owner clicked Flip on the real H8c in 0.5.11. The IoT write returned HTTP 200 with `meta.code 400 "Incorrect request parameter."`, and the `msgDetail` was not logged.

- **Likely cause (hypothesis, unverified live):** the IoT `VideoAdjustment.ImageFlip` feature takes `enabled` (bool) and `imageFlipStyle` (`LEFTRIGHT`, `UPDOWN`, `CENTER`, `AUTO`). We sent only `enabled`.
- **Fix:** send `imageFlipStyle` (the device's own read-back style, else `CENTER`); on a vendor `400` from the IoT write, try the legacy `/CENTER/mirror` once (latched, unverified, no loop); log a masked `msgDetail` on every refusal. Details: [ezviz-flip-mirror.md](../recon/ezviz-flip-mirror.md) section 6.
- **Imou:** `DV1019` and `DV1026` now map to `NotSupported`.
- **Live check (owner):** click Flip once on the H8c tile with the feed visible, then read the bridge log for `cloud call refused`, `image flip written` and `image flip iot refused, trying legacy`. Click again to confirm the picture returns upright.
