# Device bugs, December 2026: preset area, SD card, talk

Status: Item 1 steps 0-5 implemented (December 2026); steps 6-7 and the live check remain. Code changes use local tests/fakes only; no camera or vendor cloud was contacted, EZVIZ Studio was never run (its DLLs were read statically, nothing copied). Base research: `main` 35c1166 (0.5.9). Date: 2026-12-06.
Tags: **Confirmed** (read in code, log or binary), **Inferred** (follows from evidence), **Guess** (needs a live check).
Paths are relative to the repo root. Logs were read only through the masking grep helper; no serial, address, token or URL appears here.

## Summary

| Item | Root cause | Confidence | Fix size | Live check |
|---|---|---|---|---|
| 1. Preset area ignores moves made in the EZVIZ app | `active_preset` is written only by Peeper's own PTZ commands; nothing reads the real position | Confirmed | Interim step 0 (small), then ONVIF `GetStatus` observer | Read-only LAN, about 15 SOAP calls |
| 2. Playback says SD card, Device info says no card | Playback "SD card" chip and `playback.sd` are constants; Device info reads "no card" from an unverified reply shape | Confirmed (Playback), Inferred (Device info) | Parser honesty + capability tri-state + app chip | One read-only Device sheet open |
| 3. Talk does not work | retina 0.4.22 rejects the camera's empty `RTP-Info:` header in the backchannel PLAY reply | Confirmed (reproduced offline) | 3-line retina patch or loopback shim, plus TEARDOWN and diagnostics | One H8c, local port 554 only, owner present |

Owner decisions needed: vendor a patched retina and send it upstream (outward-facing) or use the loopback shim (item 3); consent for each live check.

---

## Item 1: preset detection area does not follow a move made in the EZVIZ app

### 0. Answer in one paragraph

Peeper's "current preset" is a **dead-reckoned guess**, set only by Peeper's own commands. **Nothing else ever updates it**, so a move made in the EZVIZ app leaves the old preset's area active. I found **no vendor push/event** and **no cloud "current preset" field** that reports a PTZ move. Two **pull** routes can read where the lens is, and neither is proven on the H8c:
1. **ONVIF `GetStatus`** (absolute pan/tilt) matched to the `PTZPosition` that `GetPresets` already returns. This is the best candidate: it uses the existing LAN ONVIF client and needs no vendor secret.
2. **Visual matching** of the live frame to a per-preset reference. This works for any brand and is the fallback when `GetStatus` is empty or absent.

The fix needs a read-only owner live check (section 6) to choose between them. Until then a **safe interim** is cheap: when the whole picture jumps without a Peeper move, forget the preset so detection falls back to full frame (section 4, step 0).

### Implementation status (December 2026)

- Done: step 0 (scene jump without Peeper's own move clears the preset, `Msg::SceneJumped`, only on cameras whose position observer is running and never within 30 s of Peeper's own move); step 1 (`Ptz::position()`, `Preset.position`); step 2 (ONVIF `GetStatus`, `PTZPosition` kept in presets, one-time probe and session cache); step 3 (`ptz_observe.rs`: `resolve_preset`, two-poll `Stabilizer`, `Msg::PtzObserved` reducer rules; a position with only some pan/tilt axes never matches a preset); step 4 (`composition/ptz_observer.rs`: polls only live cameras with a positioned preset and a preset area or schedule; first read at once, then 10 s, 3 s for 30 s after Peeper's own move; `NotSupported` or an auth error stops it for the session; inside the 30 s own-move window only the goto target is reported; errors back off 30 s, 60 s, 5 min); step 5 tolerance rule.
- Not done: `MoveStatus` is not exposed in core, so `moving_status_is_unknown` is not implemented (two stable polls stand in for it); no extra read on editor open or on a `GLOBAL_CHANGE` trip; the visual route (step 6) and the preset-combobox state (step 7). Preset positions are read with the preset list, so a preset re-saved in the vendor app keeps its old stored position (and is matched wrongly) until the tile reconnects and reloads its presets.
- The owner must still run the consented, read-only live check in section 6 before H8c position matching counts as confirmed; the tolerance values stay **Guess** until then.

### 1. Root cause (Confirmed)

| # | Hypothesis | Evidence | Verdict |
|---|---|---|---|
| H1 | The app only learns a preset from its own commands | `src/camdeck-app/src/state.rs:990` `pub active_preset: HashMap<DeviceId, PresetId>`, doc "The preset each camera was last sent to; cleared by a manual move". Writers: `note_move` (`state.rs:1196`), called only at `state.rs:1981` (`PtzCmd::Goto`), `:1982` (`Move`/`Point` clears) and `:3172` (`ScheduledPresetReached`). | **Confirmed** |
| H2 | The area follows `active_preset` blindly | `detect_view` (`state.rs:1179`): `self.active_preset.get(id).and_then(\|p\| self.preset_area(id, p))`. The only other reader is `area_sync_target` (`state.rs:1418`) for the camera push. Nothing re-checks the lens. | **Confirmed** |
| H3 | The research doc knew about it and left it open | `docs/research/per-preset-detection-area.md:85` "External PTZ moves (drift): ... Peeper does not know (consumer ONVIF `GetStatus` is unreliable)". The mitigation (a badge) was never built. The claim "unreliable" is **not backed by a probe**: `rg GetStatus src` finds no code, and `docs/recon/imou-protocols.md:74` cites only a Frigate report on an Imou Ranger 2C. | **Confirmed** (gap). "unreliable on H8c" is **Guess** |
| H4 | The detector hides the problem | `src/camdeck-app/src/detect/motion.rs:158` `if changed > GLOBAL_CHANGE * mask.len() { return Vec::new(); }` (`GLOBAL_CHANGE = 0.6`, `motion.rs:16`). A move seen from outside gives a global change, so it is swallowed silently and never reaches state. Only `ptz_moves` (Peeper's own count) resets the reference (`worker.rs:243`). | **Confirmed** |
| H5 | The cloud twin cannot say which preset | `src/camdeck-bridge-ezviz/src/api/http.rs:552` "Preset support is not read from the cloud in step 1", `:1018` `presets()` returns `NotSupported`, `PtzSink` has only start/stop and `ptz_point`. Presets for the owner's H8c come from **ONVIF** (log below). | **Confirmed** |
| H6 | The owner's preset path is ONVIF | `camdeck.2026-12-05.log`: `scheduled PTZ preset moved preset=5 scheduled=17:30` and `12-06 ... preset=2 scheduled=07:00` (masked grep). `run_scheduled_goto` fetches the camera list first (`composition/mod.rs:228`), so **ONVIF `GetPresets` works on the owner's H8c**. The same log shows the camera rejected an ONVIF **move** once: `A space is referenced in an argument which is not supported by the PTZ Node`, then `PTZ goes through the cloud from now on` (`composition/ptz_fallback.rs:73`). So the H8c ONVIF PTZ node is **partial**: move spaces are off, presets work, `GetStatus` is untested. | **Confirmed** (log). `GetStatus` support **Guess** |

Conclusion: the root cause is the missing feedback path, not a bug in the matcher. The fix is to add a read of the real position.

### 2. What exists to learn the position (evidence per route)

#### 2.1 ONVIF `GetStatus` + `GetPresets.PTZPosition` (LAN, best candidate)

- ONVIF PTZ `GetStatus(ProfileToken)` returns `PTZStatus/Position/PanTilt{x,y}` and `Zoom` in a position space, plus `MoveStatus` (IDLE/MOVING). `GetPresets` returns, per preset, an optional `PTZPosition` in the same space. **Inferred** from the ONVIF spec; our own recorded-shape fixture has exactly that shape: `tests/fixtures/onvif/presets.xml:6` (`<tt:PTZPosition><tt:PanTilt x="0.1" y="-0.2" space=".../PositionGenericSpace"/>`) and token `3` has none.
- **Gap in our code**: `parse_presets` (`src/camdeck-lan/src/onvif/parse.rs:451`) keeps only token and name and **drops `PTZPosition`**. `OnvifClient` has no `GetStatus` (`rg GetStatus src/camdeck-lan` is empty). `Ptz` trait has no `position()` (`camdeck-core/src/traits.rs:257`); `docs/design/scan2d-workplan.md:42,190` already plans `Ptz::position()` + ONVIF `GetStatus` for the scan feature (S6). **Reuse that plan; do not build a second API.**
- H8c firmware: EZVIZ lists ONVIF as supported (`docs/recon/ezviz-protocols.md:76`). Whether the node fills `GetStatus.Position` and `PTZPosition` per preset is **Unknown**. Imou/Dahua cheap nodes often fail it (`docs/recon/imou-protocols.md:27,74`, community reports). Treat as **Guess** until section 6.

#### 2.2 Hikvision-style ISAPI / HCNetSDK (LAN)

- Standard Hikvision ISAPI has `GET /ISAPI/PTZCtrl/channels/1/status` (`PTZStatus/AbsoluteHigh/{elevation,azimuth,absoluteZoom}`; public client code reads exactly those keys). HCNetSDK has `NET_DVR_GetPtzPosition` / `NET_DVR_GetDVRConfig`(PTZPOS).
- Studio's own SDK strings **do contain** `NET_DVR_GetPtzPosition/SetPtzPosition` (`HCNetSDK.dll`, exports checked) and ISAPI `GET/PUT /ISAPI/PTZCtrl/channels/%d/absoluteEx` (`HCNetSDKCom\HCGeneralCfgMgr.dll` @0x116590) and `/trackStatus` (@0x115bd0). It has **no** string `PTZCtrl/channels/%d/status`. These are for Hikvision devices in the generic RemConfig tool (`ShowRemConfig.dll` imports `NET_DVR_Login_V30`, `NET_DVR_GetDVRConfig` and has a `NET_DVR_PTZPOS` slot `OnReceivePtzChange`). **Confirmed** that the SDK can read position; **Unknown** that the H8c answers.
- H8c port 80 is documented as ONVIF only and port 8000 as the HIKSDK service (`docs/recon/ezviz-protocols.md:76-77`); consumer firmware often strips ISAPI. `EzvizStudio.exe` itself never imports `NET_DVR_PTZControl` and drives the H8c PTZ over CAS (`docs/recon/ezviz-studio-inspection.md:17`). **Guess** for H8c. Not worth building before 2.1 is tested. It would also need the verification code as a password on port 8000.

#### 2.3 Vendor cloud / CAS (private protocol) - control only, no state

- `libCASClient.dll` exports (132 names, checked with pefile): `CASClient_PtzCtrl`, `CASClient_PtzPresetCtrl`, `CASClient_Position3D`, `CASClient_SetCruisePosition`, `QueryBasicInfo`, `GetDevStatusInfo`, `GetDevStorageStatus`, `QueryGlintLight`. Strings show only request/response pairs for control: `CreatePtzReq`, `ParsePtzRsp`, `CreatePtzPresetReq`, `ParsePtzPresetRsp`. **No PTZ/position query export and no push callback for PTZ** (the only handlers are `SetMessageHandler`, `SetP2PStatusChangeCallBack`). `libPPVClient2.dll` (the older PPV stack) likewise has `PPVPTZControl` / `PPVPTZPresetControl` and `PPVGetDeviceWorkStatus`, `PPVNotifySubscribe` (online/offline). `docs/recon/ezviz-netstream-re.md:104` lists `0x3331 PtzCtrl, 0x3460 PtzPresetCtrl, 0x4909/0x491d PTZ positioning` as message ids; the positioning ones are `Position3D` (tap-to-point) and `SetCruisePosition`, i.e. **set** operations. **Confirmed** negative for CAS and PPV.
- `NetStream.dll`: `CV17DevConfig::ParseJsonPtzInfo` reads only `Speed` and `Action` (strings @0x139c44). `TaskPresetCtrl` formats `%s-%d-%s-%d` (serial-channel-command-index). Control path only.
- Studio DataCenter (`Client_DataCenter.dll`): `DCBusiness_QueryPresetPoint / SetPresetPoint / UpdatePresetPoint / ClearPresetPoint`, `api/device/preset/{list,set,update,config}` (`LibDataAccess.dll`), form `sessionId=&channelNo=&subSerial=&index=&configPreset=&clientType=&clientVersion=` and a list item `nIndex,nChannelNo,sDevSerial,sPresetName,sPicUrl` (EzvizStudio.exe, `CPresetItem`). So the cloud **does** keep a per-preset list with a **picture URL** (the preset thumbnail), but the strings give **no "current index"** field. Reply shapes were never recovered (`docs/recon/ezviz-live-quality-light-presets.md:3`). **Confirmed** the list+picture exist; "has a current-preset field" is **Guess** (probably no).
- pyEzvizApi (public source, read raw, no account): PTZ is `PUT /v3/devices/{serial}/ptzControl` and `.../PTZManualCtrl/CtrlPTZ3DPosition`; constants have `SupportPreset = 34`, `SupportPresetAlarm = 72`, `SupportPtzManualCtrl = 586`, `SupportPtzcmdViaP2pv3 = 169`; `get_tracking_status` reads the IoT "tracking" action, not position. **No** position, status or current-preset call exists. **Confirmed** by grep of `cloud/operations/{controls,devices,intercom}.py`, `constants.py`, `endpoints.py`.

#### 2.4 Push / event / alarm when the PTZ moves

- Cached H8c ability `Event.xml` in Studio lists only `AlarmIn, AlarmOut, ExceptionAlarm, exceptionType, alarmHandleType` (tag names only read). `HCAlarm.dll` has `SCENECHANGE_DETECTION_RESULT`, a **scene-change detection alarm** (a firmware feature: "Scene Change Detection / Sudden Scene Change" are also in Studio's UI strings), not a "PTZ moved" event. **Confirmed**: no PTZ-moved event in these sources.
- Cloud message feed (`/v3/unifiedmsg/list`, `docs/recon/ezviz-alarms.md:30-50`): alarm types for motion/person/etc. `SupportPresetAlarm = 72` probably means "alarm when the camera leaves its home preset" but no code or sample exists. **Guess**. It would also need a live account read, which is out of bounds without consent.
- ONVIF events: `rg -i pullpoint src/camdeck-lan` is empty. Standard ONVIF has `tns1:PTZController/PTZPresets/Invoked` (preset invoked) and `.../PTZPresets/MoveStatus` topics on cameras that advertise them. **Guess** for the H8c; check `GetEventProperties` in the live check (one read-only call). If present it is the best (no polling).

#### 2.5 Visual (works anywhere)

Peeper already has decoded frames and a 64-cell grey grid (`detect/motion.rs`). Learn one small grey reference per preset and compare the live frame. This needs no camera API. Risk: day/night IR switch, lighting, moving subjects. **Inferred** feasible; thresholds are **Guess**.

### 3. Fix design (smallest complete change, provider-agnostic)

Principle: `active_preset` stays the single state, but gains a second writer, a **position observer**, and a rule "if the observation disagrees, trust the observation".

1. **Core**: add `PtzPosition { pan: f32, tilt: f32, zoom: Option<f32> }` and defaulted `Ptz::position() -> Result<PtzPosition, Error>` (`NotSupported`) in `camdeck-core/src/traits.rs` (same signature the scan2d plan reserves, so it is shared, not duplicated). Add `Preset.position: Option<PtzPosition>` (default `None`). Both default, so Imou/EZVIZ-cloud/fakes keep compiling.
2. **LAN ONVIF** (`camdeck-lan/src/onvif/{soap,parse,ptz}.rs`): `soap::get_status(profile)`, `parse_status` (Position + MoveStatus), keep `PTZPosition` in `parse_presets`. Capability bit `PtzCaps.position` set after a **one-time probe** (`GetStatus` returns a numeric `PanTilt` that is not constant 0,0). Cache "no position" for the session so we never poll a camera that cannot answer.
3. **App observer** (`camdeck-app`, near `preset_schedule.rs`/`composition/detection_area.rs`): a pure function `resolve_preset(pos, presets, tol) -> Observed::{Preset(id), Elsewhere, Unknown}` plus a tokio ticker that sends `Msg::PtzObserved(device, Observed)`. The reducer in `state.rs` handles it:
   - `Preset(p)` and `p != active_preset` -> `note_move(id, Some(p))`-like update (bump `ptz_moves` so the detector restarts its reference, keep the settle logic).
   - `Elsewhere` -> `active_preset.remove(id)` plus bump `ptz_moves` (view unknown -> full-frame detection, the rule already in the research doc).
   - `Unknown` (no answer) -> no change.
   - Never write a camera area from an observation until it is stable for 2 polls (the push path `area_sync_schedule` already waits for settle).
4. **When to poll** (cost control): only for cameras with `ptz.position` and at least one saved `preset_areas` entry or a schedule; only while the tile is live/visible; every **3 s** while `MoveStatus` is MOVING or after Peeper's own move, otherwise every **10 s**; plus one read on connect, on editor open, and on a `GLOBAL_CHANGE` trip. One SOAP call is ~0.6 KB up, ~0.7 KB down per poll (**Guess**, typical). That is under 0.3 KB/s per camera. Stop on error with back-off (30 s, 60 s, 5 min) so a camera that faults never gets hammered.
5. **Matching tolerance** (**Guess**, set from the live check): positions are normalised (-1..1). `tol = min(0.02, 0.35 * nearest-other-preset distance)`; require **2 consecutive** polls within `tol` and `MoveStatus != MOVING`. If two presets are closer than `2*tol` they are treated as ambiguous and the observation yields `Elsewhere`, never a guess. The camera restores a stored preset to its own step counts, so a true preset should match to well under 0.01; gear backlash (1-3 deg, `docs/research/3d-scan.md:24`) is the reason for a margin, not a looser one.
6. **No-position cameras (EZVIZ cloud-only, Imou)**: use the visual route as a second observer behind the same `Msg::PtzObserved`. Reference = 32x18 grey thumbnail saved the first time a preset is reached by Peeper and settled (not saved to config in v1; memory only, relearned each session). `Observed::Preset(p)` needs a normalised mean-absolute-diff below a threshold **and** a clear margin over the next preset; if all references are poor, `Elsewhere` only when the diff is clearly large. Day/night flip: compare only when the IR flag matches the reference's flag (the app knows `NightVision` state), else `Unknown`.
7. **UI**: show the observed state on the preset combobox (`ui/ptz.rs:738`): the active preset is highlighted (`chosen`); when `Elsewhere`, show "Custom position" and a tooltip "area off". Reuses the existing `chosen` argument. EN + VI strings in `i18n`.

Scope guard: step 0 (interim) can ship alone; steps 1-5 are the real fix; 6-7 only if the live check says ONVIF `GetStatus` is not usable.

### 4. Interim, ship-now mitigation (step 0, no new protocol)

In the reducer: when the detector reports a global frame change (`GLOBAL_CHANGE` trip in `motion.rs:158`, exposed as a new `Msg::SceneJumped(device)`) and `ptz_moves` did not change in the last ~3 s, **clear `active_preset`** for that camera. Effect: the wrong mask is dropped within about a second and detection runs full frame (no missed events, maybe extra alerts) until the owner picks a preset in Peeper or step 3 re-detects it. Cost: a day/night IR switch also trips it, so the preset is forgotten once per switch (acceptable; the observer re-learns it). **Inferred** to work; it removes the harm (a wrong mask that hides alerts) but not the cause.

### 5. Tests (names + location)

Unit, no network:
- `camdeck-lan/src/onvif/soap.rs`: `get_status_body_matches_fixture`.
- `camdeck-lan/src/onvif/parse.rs`: `parse_status_reads_position_and_move_status`, `parse_status_empty_or_fault_is_none`, `parse_presets_keeps_ptz_position` (extend `tests/fixtures/onvif/presets.xml`, keep token `3` without a position), `parse_status_constant_zero_is_flagged_unusable`.
- `camdeck-core/src/traits.rs`: `position_defaults_to_not_supported`.
- `camdeck-app/src/ptz_observe.rs` (new pure module): `resolves_exact_and_near_position`, `outside_tolerance_is_elsewhere`, `ambiguous_close_presets_never_guess`, `moving_status_is_unknown`, `needs_two_matching_polls`, `tolerance_shrinks_for_close_presets`, `sparse_tokens_not_aliased` (same rule as ADR-0029: never invent a `PresetId`).
- `camdeck-app/src/state.rs` (reducer, next to `the_active_preset_follows_gotos_and_a_manual_move_forgets_it`): `observed_other_preset_replaces_active_and_changes_the_area`, `observed_elsewhere_clears_preset_and_uses_full_frame`, `observed_unknown_changes_nothing`, `observation_bumps_ptz_moves_so_the_detector_restarts`, `scene_jump_without_own_move_clears_preset`, `scene_jump_right_after_own_move_is_ignored`, `tracking_camera_still_has_no_area`.
- `camdeck-app/src/detect/motion.rs`: `global_change_reports_scene_jump_once`.
- Visual route: `camdeck-app/src/ptz_observe/visual.rs` `matches_reference_within_margin`, `night_mode_mismatch_is_unknown`, `flat_frames_are_unknown`.

Integration with fakes/fixtures (no real camera):
- `camdeck-lan/tests/onvif_ptz_status.rs`: a local fake SOAP server (the pattern used by `ptz_fallback.rs` fixtures: `fixture("presets.xml")`) answering `GetPresets` and a scripted `GetStatus` sequence; assert the client returns the position, that a faulting `GetStatus` is cached as "no position" and not retried, and that polling stops after the back-off.
- `camdeck-app/src/composition/` test with a `FakePtz` whose `position()` is scripted: simulate "owner moves camera in the vendor app" = the fake's position changes while no `Msg::Ptz` was sent; assert `active_preset`, `detect_view().area` and `ptz_moves` follow, and that the ticker sleeps when the camera has no saved area/schedule.
- A `ptz_fallback`-style test: LAN tile whose ONVIF PTZ node rejects the move space (as the owner's H8c does) still observes position over ONVIF and still routes moves through the cloud twin.
- Bridge protocol is unchanged; no schema regen. (If a bridge later gets `ptz.position`, that is a MINOR bump and a separate item.)

### 6. Live check the owner must consent to (read-only, LAN)

Needs the owner's OK because it talks to a real camera. It **sends no move command** and touches **no cloud**.

Pre-req: owner closes nothing; Peeper stays open; the owner stands at the camera's phone app. The check runs from a throwaway helper in `tmp/` (not in the repo) using the same ONVIF client, on E:, with the verification code read from the Windows secret store at runtime (never printed).

Steps:
1. `GetCapabilities`/`GetServices` -> confirm the PTZ service URL (already known to work).
2. `GetPresets` -> log **only**: count, whether each preset has `PTZPosition`, and the position numbers (positions are not secrets; no serial, IP, token is logged).
3. `GetNodes`/`GetConfigurations` -> log the position spaces and ranges the node advertises (to normalise).
4. `GetStatus` while the camera is idle at its current spot -> log `Position`, `MoveStatus`, `UtcTime`.
5. The **owner** moves the camera in the EZVIZ app to preset A, waits 5 s; we call `GetStatus` three times (1 s apart); repeat for preset B and for a free spot between them (3 states x 3 reads = 9 reads).
6. `GetEventProperties` -> log whether any `PTZController/PTZPresets/*` or `MoveStatus` topic is advertised.
7. Optional (still read-only): one frame grab per state from the RTSP stream Peeper already plays, to calibrate the visual fallback (thumbnail diff numbers only, no images kept).

What we learn: does `GetStatus` return real numbers; do they match `PTZPosition` of the preset the app moved to; noise between reads (sets `tol`); whether an event topic exists. Pass = positions for A and B differ by at least 5x the noise and match step 2. Fail = constant/empty/fault, then use the visual route.

Risk: low. About 15 small SOAP requests; no state change on the camera. A malformed request could in theory make a weak ONVIF stack fault (seen once as the move-space fault on 12-05); it does not move or reboot the camera. If the camera replies "not authorised" repeatedly, stop (avoid the lockout counter). Do not run the check while a schedule boundary is due within 2 minutes, so Peeper's scheduler and the owner's moves do not mix (`preset_schedule` fires at fixed times, e.g. 07:00 and 17:30 in the logs).

Out of scope without a separate consent: cloud preset list (`api/device/preset/list`), cloud message feed read, HCNetSDK/ISAPI probing of ports 80/8000 (add only if step 4 fails and the owner wants to try).

### 7. Open points / risks

- ONVIF position spaces differ by firmware (generic vs degrees); read the node's ranges in step 3 and normalise in the parser. **Guess** until step 3.
- A tracking camera (auto-tracking on) leaves its preset; `detect_view` already drops the area then (`state.rs:1180`), keep that.
- Presets deleted/renamed in the vendor app: the observer re-reads `GetPresets` on a poll miss or every 5 min, so positions do not go stale. Preset tokens stay opaque strings.
- The `ptz_moves` counter doubles as "view changed"; observation must increment it only on a real change, not every poll.
- If the owner's H8c answers neither `GetStatus` nor events, the **visual route + step 0** is the ceiling; the research doc's "show the active preset badge" mitigation is then the honest UI.

### 8. Summary of claims by confidence

- Confirmed: H1-H6 above; no PTZ query/push in `libCASClient`/PPV/NetStream; no PTZ-moved event in the cached ability XML; pyEzvizApi has no position/current-preset read; SDK strings for `GetPtzPosition` and ISAPI `absoluteEx` exist in Studio's Hikvision DLLs; ONVIF `GetPresets` works on the owner's H8c.
- Inferred: ONVIF `GetStatus` + `PTZPosition` matching works in principle; visual matching is feasible; step 0 removes the harm.
- Guess: H8c fills `GetStatus`/`PTZPosition`; H8c port 8000/ISAPI answers; `SupportPresetAlarm = 72` is a usable event; tolerance values; poll sizes.

---

## Item 2: Playback says SD card, Device info says no card

### 0. Verdict

**Neither label measures the card in the same way, and the Playback label measures nothing.**
- The Playback "SD card" chip is a constant. It is drawn whether or not a card exists (C).
- Device info "No card" comes from the bridge answer. For EZVIZ it appears when `storageStatus` is missing, not an array, or empty (C).
- So Playback is the side that is *definitely* wrong as UX (it claims a source it never checked).
- Device info may be wrong too. A real EZVIZ answer that does not match the guessed shape is silently read as "no card" (see H1).
- The live check (section 4) decides whether the card is really missing.

### 1. Root-cause hypotheses (ranked)

#### H1 - EZVIZ `storage_impl`: an unexpected `queryStorageStatus` shape becomes "No card" (I, most likely cause of "no card" if a card exists)
- `src/camdeck-bridge-ezviz/src/api/http/maintenance.rs:70-79`: "A missing or empty list means no card." The code is
  `body.get("storageStatus").and_then(Value::as_array) else { return Vec::new() }`.
  Any of these also yields `[]`:
  - `storageStatus` absent;
  - `storageStatus` a JSON object;
  - `storageStatus` a **string-encoded** JSON array.
- The file header says it: "storage entry fields beyond index/name/status/formatRate are unverified"
  (`maintenance.rs:2-3`; `docs/recon/device-maintenance.md:32,41`). pyEzvizApi
  `get_storage_status` just returns `json_output.get("storageStatus")` untyped (its docstring says "Get device storage status").
  No public document gives the entry shape.
- Contrast: elsewhere the bridge is lenient about string-encoded JSON (`wire.rs:409-418 decode_json_object`, `lenient_vec`). `parse_storage` is not.
- The app maps `[]` to `StorageView::Loaded(vec![])`, which shows `StorageNoCard` ("No card"):
  - `src/camdeck-app/src/ui/device_sheet.rs:97`;
  - the `Absent` arm is `device_sheet.rs:85`.
- The bridge has `Absent` in the wire enum (`proto/methods.rs:419`) but EZVIZ never emits it. "No card" is derived from emptiness only (C).
- There is no log of the reply shape. `storage_impl` uses `authorised`, not `read_reply` (`maintenance.rs:57-66`), so a wrong shape leaves no trace
  (bridge log has no storage line today: C, masked grep of `bridge-ezviz.log`).
- **Wrong-mapping candidate:** shape handling plus emptiness meaning "absent".

#### H2 - Playback "SD card" chip and `playback.sd = true` are hard-coded (C: the label is never wrong "by data", it is unconditional)
- `src/camdeck-app/src/ui/playback.rs:655-669` `header_input`: `source: Source::Sd`, `sd: true`, `cloud: !pb.cloud_segments.is_empty()`.
  The doc comment above it (lines 652-654) says "SD is always the selected source".
- The chip is always enabled and selected: `ui/playback_header.rs:271-285 source_chips` (`(Source::Sd, pb_source_sd(), input.sd)`).
- The hover badge "SD card · Cloud" (`i18n/en.rs:252`) only says the card is reached through the cloud twin (`composition/tiles.rs:789-795 playback_via_cloud`).
  That check is a serial match only; it does not look at storage.
- The capability the bridges report is constant as well:
  - EZVIZ: `src/camdeck-bridge-ezviz/src/devices.rs:65-68` `PlaybackCaps { sd: true, cloud: d.cloud_plan }`;
  - Imou: `src/camdeck-bridge-imou/src/devices.rs:164-167` `sd: true, cloud: has_token("cloudstorage")`;
  - EZVIZ also sets `clip_export: true` ("Every camera has SD playback", `devices.rs:118-119`).
- Playback listing never consults storage either: `composition/mod.rs:760-790` calls `pb.list(.., PlaybackSource::Sd)`.
  - A camera with no card gets an empty or failed list, which the UI shows as "No recordings for this day" (`playback.rs:848-853`)
    or "Could not load recordings".
  - That is indistinguishable from "card present, nothing recorded".
- `docs/user-guide.md:329-335,892` promises "SD card" as the playback source for every cloud camera. This is a product claim, not data.

#### H3 - EZVIZ status code table is only partly confirmed (I; low impact for "no card", higher for "unformatted/abnormal" labels)
- Code: `maintenance.rs:84-89`: `0 Normal, 2 Unformatted, 3 Formatting, _ Error`. The comment says "Shapes follow pyezvizapi" but pyEzvizApi does not define the codes (C).
- The codes match the **public EZVIZ Open Platform** field `diskState` of `/api/lapp/device/status/get`:
  - `0` normal, `1` medium error, `2` unformatted, `3` formatting;
  - `-1` not reported or unsupported;
  - a multi-disk string such as `"0---------------"`, one character per disk;
  - `diskNum` `-1` means not reported.
  - Source: public docs (mirror). The private `queryStorageStatus` very likely reuses these values (I).
- Gaps in our mapping:
  - `-1` ("not reported/unsupported") becomes `Error` ("Card error"), not "unknown/none".
  - `1` also becomes `Error`, which is correct.
  - A string `status` is accepted (`value_as_i64`), which is fine.
- Unit of `capacity`/`freeSpace` is still unconfirmed (MiB assumed; `maintenance.rs:15-16`, `device-maintenance.md:41-42`).

#### H4 - Imou mapping (I, not the owner's case; cameras are EZVIZ H8c)
- `src/camdeck-bridge-imou/src/api/client/maintenance.rs:66-77`: `normal -> Normal, empty -> Absent, recovering -> Formatting, else -> Error`.
  It always returns one card entry (index 0, `maintenance.rs:51-58`), so the sheet shows "No card" only on `empty` (C).
- That matches the Imou Open Platform `deviceSdcardStatus` values documented in `device-maintenance.md:45`. It is tested with mocks only (`:50`).
- Nothing here contradicts Playback. Playback still shows SD unconditionally (`devices.rs:164`).

#### H5 - Studio reads storage from a different place than we do (C evidence from DLL strings; semantic mapping I)
Read-only static strings of `E:\Applications\Ezviz Studio` (not run, nothing copied):
- `hplugin\Client_DataCenter\Client_DataCenter.dll` parses the cloud device list (`deviceInfos`) with fields `diskNum`, `diskStatus`, and an array `diskStorages[]` with `index`, `state`, `status`.
  It also has `DCBusiness_GetDeviceStatusBySerial` with `diskStatus`/`onlineStatus`.
  These come from the device-list response, not from `queryStorageStatus`.
- `EzvizStudio.exe`:
  - Qt UI `DeviceDiskItem`, `CInitDevDisks`, `slotInitDisk(int)`, `slotUpdateDiskStatus`;
  - a dictionary entry `CDataDictionary::DataCenter_GetDeviceStorageStatus`;
  - list captions "micro SD Card" and "HDD" (the `TF.png` image is the SD-card icon).
- `hplugin\netstream\libCASClient.dll`:
  - `CASClient_GetDevStorageStatus`, `CCASClientUnitMgr::GetDevStorageStatus`;
  - `QueryStatus[STORAGE]` goes through the CAS server ("not supported by Send to device directly");
  - `ParseQueryStorageStatusRsp` parses an XML answer.
- `hplugin\netstream\NetStream.dll`: `CV17DevConfig::DoGetFormatProgress` reads `disklist/index/disknum` and `FormatRate` per `Disk%d`, and logs `iDiskStatus`.
  So `formatRate` belongs to the format-progress call, not to the status list (I).
- Studio's Italian resource strings include "Nessun supporto di memoria inserito" (no storage medium inserted), "HDD Eccezione" (HDD exception) and "Nessuna memoria locale" (no local storage).
  So Studio distinguishes "no medium" from "exception" (C that the strings exist; they are not mapped to codes).
- Per-model ability XML in `Abilities\<model>\DeviceSoftHardware.xml` for our camera model: `SDNum=1, HardDiskNum=1, SDSupport=1`.
  So the H8c *supports* one SD slot (C); that says nothing about a card being inserted.
- Studio's per-device `diskNum/diskStatus` is a second possible source for "is a card mounted", cheaper than a dedicated call (I). Our pagelist parser ignores these fields: `wire.rs:316-325 PagelistPayload` has no disk fields (C).

#### Not a cause (checked)
- `core::StorageState` and `bridge::StorageState` mapping is lossless (`host/provider.rs:1167-1175`); `Failed` renders "Couldn't read storage", not "No card".
- Maintenance device selection: LAN tile uses the cloud twin by serial (`composition/maintenance.rs:23-45`); flags are constant true for EZVIZ (`devices.rs:111-115`).
- Logs: `E:/Applications/Peeper/data/logs` have no storage/playback lines (masked grep); no runtime evidence either way.

### 2. Fix design (smallest complete change; touches 4 places)

1. **Bridge EZVIZ, make the storage parser honest** (`api/http/maintenance.rs`):
   - Accept the list as array, object, or string-encoded JSON (reuse `wire::decode_json_object`/an array twin).
   - Treat the *absence* of a list as `CloudStorageState`-unknown, not as an empty list; keep `[]` as "no card" only when the reply says so explicitly (`resultCode 0` and the key present as an empty array).
   - Map `-1` to a new `Unsupported`/unknown (or return `Err(ApiError::Protocol)`), `1` to Error.
   - Switch to `read_reply` and log a **shape-only** line (key names and value types, like the motion log; never values).
2. **Bridge EZVIZ, add a second source** (optional, gated on live evidence): parse `diskNum` and `diskStatus`/`diskStorages` from the pagelist `deviceInfos` (or from `STATUS`) into `CloudDevice`. If `queryStorageStatus` is empty or unparsable but `diskNum >= 1`, return a card from that data.
   Do not guess the field types; add the parser only after the shape log (step 1) or the live check (section 4) confirms them.
3. **Capability honesty** (`devices.rs`):
   - Report `playback.sd` and `clip_export` from the same storage data (`diskNum >= 1` or the cached `queryStorageStatus`), not as constants.
   - Add a tri-state: `Some(true)`, `Some(false)`, or unknown. Unknown keeps today's behaviour.
   - Same for Imou from `deviceSdcardStatus` (`normal`/`recovering` means true; `empty` means false).
4. **App Playback** (`ui/playback.rs:655-669`, `ui/playback_header.rs:271-285`):
   - `sd` input becomes "SD may have recordings" (`caps.playback.sd` tri-state).
   - When it is known to be false, disable the SD chip (hover: "No SD card"; there is a "No card" string already, `Key::StorageNoCard`).
   - Pick the empty-state text from card status: "No SD card in this camera" instead of "No recordings for this day".
   - Keep the chip enabled when unknown.
5. Docs: update `docs/recon/device-maintenance.md:32,41` with the confirmed shape and codes (no serials); `docs/user-guide.md:329-335,892` to say Playback needs a card.
   - Record the decision as an ADR only if the capability tri-state touches the bridge protocol (`proto/methods.rs:321-326` is a public wire type; a new optional field is backward compatible).

### 3. Tests (unit and integration with fakes/fixtures; masked sample JSON, fake serial `FAKE0001`)

Bridge EZVIZ (`src/camdeck-bridge-ezviz/`):
- unit, `api/http/maintenance.rs` tests:
  - `storage_array_object_and_string_forms_parse` (all three shapes give the same card);
  - `storage_missing_list_is_unknown_not_empty`;
  - `storage_status_minus_one_is_unsupported`.
- integration, `tests/http_maintenance.rs`:
  - `storage_string_encoded_list_reads_cards`: wiremock `{"resultCode":"0","storageStatus":"[{\"index\":1,\"status\":0,\"capacity\":\"29808\",\"freeSpace\":\"3530\"}]"}`;
  - `storage_unknown_shape_logs_keys_only` (assert log line has key names, no value text).
- fixtures: new `src/camdeck-bridge-ezviz/fixtures/storage-status-masked.json` with the three variants above (no serial, no ids); the existing `fixtures/fake.json` is 105 bytes and has no storage.
- if step 2 is built: unit `wire.rs` test `pagelist_disk_fields_parse` with
  `{"deviceInfos":[{"deviceSerial":"FAKE0001","diskNum":1,"diskStatus":"0---------------"}]}`.
- `devices.rs`: `playback_sd_follows_storage` (card normal -> `Some(true)`; empty list -> `Some(false)`; unknown -> unknown).

Bridge Imou (`src/camdeck-bridge-imou/`):
- `tests/http_maintenance.rs`: `playback_sd_false_when_card_empty`, mocked `deviceSdcardStatus {"status":"empty"}`.
- fixture `fixtures/sdcard-status-masked.json`: `{"data":{"status":"empty"}}`, `normal`, `abnormal`, `recovering`.

App (`src/camdeck-app/`):
- `ui/playback.rs` tests (next to `header_input_shows_sd_and_the_days_cloud_recordings`, line ~2276): `sd_chip_disabled_when_camera_has_no_card`, `sd_chip_enabled_when_unknown`.
- `ui/playback_header.rs` tests (next to `source_chips_switch_only_to_an_available_other_source`): `disabled_sd_chip_shows_no_card_hint`.
- `ui/device_sheet.rs`: update `storage_lines_cover_every_state` if an "unknown" state is added.
- `composition/tiles.rs`: a case for `playback_via_cloud` plus caps with `sd == Some(false)`.

### 4. Live check the owner must consent to (read-only, one call each, no camera movement)

Goal: see the *real* shape of the storage reply for one H8c and whether a card is inserted.
Do it only after the shape logging of step 1 exists (so the answer is recorded as key names and types only).

Preconditions: owner is told the checks below use the real EZVIZ cloud session of the owner's account that Peeper already holds.
No new login, no password typed.

Steps:
1. Owner physically checks the camera: is a micro SD card inserted? (Also visible in the EZVIZ phone app, Storage status.) This is the ground truth.
2. In Peeper (the built branch), open the Device sheet of ONE H8c. This sends exactly one `POST /api/device/queryStorageStatus` for that camera.
3. Read the bridge log with `python -X utf8 E:/lethu/LETU/projects/camdeck/tmp/lanes/mgrep.py E:/Applications/Peeper/data/logs/bridge-ezviz.log "storage"`.
   It shows key names and value types only. Record the shape in `docs/recon/device-maintenance.md` (no serials).
4. Optional: open Playback on the same camera for today. That sends one `playback.list` (the media helper does a read-only SD record search, no live stream).
   Compare "segments found / no recordings" against the card state from step 1.
5. Repeat step 2 on the second H8c, ideally one with and one without a card.

Touched: Peeper only. No Studio run, no DLL loaded, no PTZ/reboot/format call.
Risk: low. Reads only; one extra cloud request per device sheet, one VTM search for step 4. Possible side effects: an `Err` banner if the cloud rate-limits.
Do not: call `formatStorage`, `sysOper` (reboot), or any write. Do not paste the raw reply anywhere.

Decision tree after the check:
- card inserted and list parses empty or has a different shape: H1 confirmed, apply fixes 1 and 2;
- no card inserted: Device info is correct, Playback label is the bug (fixes 3 and 4);
- card inserted, status `normal`, but Playback lists no recordings: separate item (media helper search).

### 5. Open questions
- Exact `queryStorageStatus` entry shape on the H8c (index/name/status/capacity/freeSpace), and the unit. Not in any public doc (G until the live check).
- Whether `diskNum/diskStatus` in the pagelist `deviceInfos` is filled for the H8c (I, from Studio strings only; the Open Platform doc shows `diskNum` and `diskState` on `/api/lapp/device/status/get`).

### 6. 0.5.11 follow-up: the real reply shape (Confirmed from the owner's `bridge-ezviz.log`)

After 0.5.11 the owner still saw "No card" with a card inserted. The log line `storage reply`
(2026-12-06T23:21:10Z) showed the shape of the H8c reply, masked here:

```
resultCode:string, resultDes:string,
storageStatus:{formatingRate:string, result:string,
  storageList:[{capacity:int, firstRecordTime:string, hdStatus:int, healthLevel:int,
                index:int, status:int, type:int}]}
```

Root cause, in two parts (both reproduced by failing tests first):
1. `parse_storage` knew arrays, a single entry object (has `status`) and a map of entries. The
   real reply is an object WITHOUT `status` whose cards sit in `storageList`, so the generic
   map branch took `formatingRate`, `result` and `storageList` as "entries"; none is a card, and
   the parse ended as `ApiError::Protocol`.
2. The bridge turned `Protocol` into `set_sd_card(None)` plus an EMPTY `cards` list with `Ok`,
   and the app shows an empty loaded list as "No card". An unreadable reply was reported as a
   fact ("no card").

Fix: `storage_entries` reads `storageList` (array, object or string-encoded) before the map
form; the bridge now answers an unreadable reply with an RPC error, so the sheet says "Couldn't
read storage" and the SD state stays unknown. The new `storage cards` log line records the
integer `status`, `hdStatus`, `type` and `healthLevel` of each card (numbers only).
`capacity` is still assumed to be MiB; `hdStatus`, `type`, `healthLevel` and `formatingRate`
meanings are UNCONFIRMED (no source gives their values). The app log showed no storage lines,
so nothing app-side was wrong.

---

## Item 3: talk (two-way audio) does not work

### 0. Verdict

Talk on the owner's two LAN cameras is blocked by one bug, not by gating, codec or protocol.

1. **Primary: the H8c's PLAY reply carries an empty `RTP-Info: ` header and retina 0.4.22 rejects it.** The whole talk session fails right after PLAY. 14 of the 20 failed talk attempts logged on 2026-12-06 (3 mic-denied, 14 framing, 3 reset) are this error, 11 in the 07 h hour and 3 in the 08 h hour (log times are UTC). **Confirmed**, and reproduced offline (section 2.1).
2. **Windows microphone privacy.** The first 3 attempts of the day failed with `microphone access denied` at 07:30:06 to 07:30:13. No such error appears afterwards. **Confirmed** from the log; whether the owner fixed it is **Inferred**.
3. **Camera closes the connection (os error 10054).** Seen 3 times, only in rapid bursts of retries, always while reading the reply to the authenticated DESCRIBE. Probably a camera RTSP-session limit that the failed (never torn down) sessions fill up. **Inferred**, cause **Guess**.
4. Gating is correct for LAN tiles (the H8c does offer a PCMU backchannel, so the mic button shows). Cloud-only tiles can never talk (by design; section 4).
5. The Studio protocol (cloud talk, section 5) is recovered far enough to scope a bridge implementation. It is not needed to fix the owner's LAN case.

It is not yet known whether the H8c plays the RTP it receives after PLAY. That has never been reachable because PLAY fails first. Only the live test in section 8 answers it.

### 1. End-to-end trace (what the code does)

| Step | Where | Evidence |
|---|---|---|
| Mic button shown only if `caps.audio.talk` | `src/camdeck-app/src/ui/talk.rs:15-17` (`can_talk`), `ui/grid.rs:724`, `ui/mod.rs:741` | **Confirmed** |
| `talk` is set app-side from a per-device probe map, never by providers | `src/camdeck-app/src/composition/tiles.rs:693-694` | **Confirmed** |
| Probe runs 3 s after a **LAN** tile starts, one extra DESCRIBE with `Require: www.onvif.org/ver20/backchannel` | `composition/mod.rs:117-134`, `composition/talk.rs:27,64-103` (`PROBE_DELAY`, `probe`) | **Confirmed**; bridge tiles never reach this branch |
| Press starts `Effect::StartTalk`, spawns `talk::run`, `WasapiMic` | `composition/mod.rs:523-540`, `src/camdeck-app/src/talk.rs:72-89` | **Confirmed** |
| Talk target = the tile's own RTSP URL/user/secret (main stream) | `composition/talk.rs:30-60,154` | **Confirmed** |
| Mic opens first (`spawn_blocking`), then DESCRIBE, filter sending streams, SETUP over TCP, PLAY, send loop | `src/camdeck-media/src/talk/session.rs:181-238` | **Confirmed** |
| retina options: `backchannel(true)`, lenient flag from quirks | `session.rs:47-55`, `src/camdeck-media/src/demux.rs:222-239` | **Confirmed** |
| WASAPI shared mode on the default *communications* capture device, 8 kHz mono f32, linear resample | `src/camdeck-media/src/talk/capture.rs:71-259` | **Confirmed** |
| G.711 20 ms frames, marker on first packet, PCMU/PCMA only | `talk/packetizer.rs`, `talk/mod.rs:23-37`, `talk/sdp.rs` | **Confirmed** |
| Errors map to banners: framing/reset errors become the generic "Can't talk to the camera" | `composition/talk.rs:105-113`, `i18n/en.rs:135-137` | **Confirmed** |
| Bridge protocol: `audio.talk.open` is reserved, `talk:false` in every bridge | `docs/bridge-protocol.md:179,429,704`; `src/camdeck-bridge-ezviz/src/devices.rs:30,72`; `rpc.rs:345` (answers unsupported); `src/camdeck-bridge/src/proto/methods.rs:76-77` | **Confirmed** |
| LAN device provider reports `talk:false` | `src/camdeck-lan/src/device.rs:537-542` | **Confirmed** |

PTT state machine (`src/camdeck-app/src/talk.rs`) is sound: one talk at a time, sequence numbers drop stale updates, a failed talk does not retry while the button is held (tests at `talk.rs:136-205`). No defect found there.

### 2. Root-cause candidates, ranked

#### 2.1 retina rejects an empty `RTP-Info:` header in the PLAY reply (primary). Confirmed

Log evidence (`camdeck.2026-12-06.log`, masked): 14 lines `talk stopped error=rtsp: RTSP framing error: Invalid RTSP message: byte 1904: response > message-header > field-value`, between 07:30:43 and 08:06:11. The buffered bytes retina prints are the camera's reply, with only a session id and a date in them (the session id is a camera-side number, left out here):

```
RTSP/1.0 200 OK / CSeq: 4 / Session:       <10 digits> / RTP-Info:  / Date:  Sun, Dec 06 2026 14:30:41 GMT
```

- CSeq 4 means DESCRIBE (401), DESCRIBE, SETUP, then **PLAY**. DESCRIBE and SETUP succeeded, and the camera did accept the backchannel PLAY.
- `byte 1904` is the offset of the PLAY reply inside the connection stream. It is the same in every attempt, so the camera's answers are deterministic.
- The empty `RTP-Info: ` is legal: RFC 2326 section 4.2 defines `message-header = field-name ":" [ field-value ] CRLF` (value optional). Fetched from rfc-editor.org during this research.

Why retina fails (retina 0.4.22 in `~/.cargo/registry`, same version as `Cargo.lock`, locked since the scaffold commit `7d04a92`):
- `src/rtsp/parse.rs:760-762`: `if trimmed_len == 0 { return Err(invalid("field-value")); }` rejects any empty value. (0.4.21 `src/rtsp/parse.rs:504-506` has the same check, so downgrading does not help.)
- `src/rtsp/table.rs:74`: `is_valid_header_value` also returns `false` for `[]`.
- Even if both let it through, `src/client/parse.rs:717-724` would fail with "RTP-Info missing stream URL" for the empty string.

Offline reproduction (scratch crate `repro/`, in-process fake RTSP server, retina `=0.4.22`, `SessionOptions::backchannel(true)`):

| PLAY reply `RTP-Info` | Result |
|---|---|
| empty value (as the camera sends) | `PLAY failed: RTSP framing error ... message-header > field-value` (same text as the log) |
| header absent | `PLAY ok` |
| `url=trackID=3;seq=1;rtptime=0` | `PLAY ok` |

With the three-line patch in `retina-patched/` (drop the `trimmed_len == 0` error in `rtsp/parse.rs`, accept `[]` in `rtsp/table.rs`, and `continue` on an empty part in `client/parse.rs`), the empty case gives `PLAY ok`.

Why video is not affected: the tile's viewing session sends no `Require` header, and the camera evidently sends no (or a non-empty) `RTP-Info` there. **Inferred**: the empty header only appears in the backchannel PLAY.

Why the earlier ADR-0017 tests missed it: `session.rs:251-322` fake server answers PLAY with no `RTP-Info` at all.

#### 2.2 Microphone access denied. Confirmed (but transient)

`camdeck.2026-12-06.log` 07:30:06 to 07:30:13: `talk stopped error=microphone access denied`, then `WARN talk failed`. The code maps `E_ACCESSDENIED` from WASAPI to `MicError::Denied` (`capture.rs:93-99`). In Windows this is the "Let desktop apps access your microphone" privacy switch (Settings > Privacy & security > Microphone). The banner text with the pointer to that setting exists (`i18n/en.rs:132-134`). After 07:30:13 the log shows RTSP errors only, so the mic opened. **Inferred**: the owner enabled the setting.

Side effect worth knowing: because the mic opens before the RTSP session (`session.rs:181`), a denied mic fails fast with no camera traffic, which is good.

#### 2.3 Camera resets the connection after the authenticated DESCRIBE. Inferred

3 occurrences (`Error reading from RTSP peer ... os error 10054`, `msg: 226`): 07:31:00.761 (two at once), 08:06:11.06. `msg: 226` is the stream offset retina was parsing, which fits the 226-byte 401 challenge being the first reply, so the camera closed the socket right after receiving the authenticated, `Require`d DESCRIBE (**Inferred** from the offset).
- Both happen after 2 to 7 failed attempts within a few seconds (attempts ~1.3 s apart, e.g. 07:30:43, :44, :47, :56, :58, :59).
- Every failed attempt leaves a PLAYing backchannel session behind for the camera's session timeout (retina sends one best-effort TEARDOWN from `Drop`, `client/mod.rs:3202-3260`, and the default policy is `Auto`), next to the two live-view sessions and the 3-second probe.
- Hypothesis: the H8c has a small concurrent RTSP session limit and resets new connections when it is full. **Guess** (needs a live check, section 8, step 6). It should disappear once 2.1 is fixed because sessions will be torn down normally after a normal release.

#### 2.4 Codec, rate and packetization. No defect found, one unknown

- Probe log (every start-up since 2026-12-04, both LAN cameras): `backchannel offered payload=0 encoding=PCMU rate=8000 supported=true` and `payload=104 encoding=MPEG4-GENERIC rate=16000 supported=false`. **Confirmed**: the H8c offers `a=sendonly` PCMU/8000/1 first, so `Backchannel::codec()` (first format) picks PCMU (`sdp.rs:36-40`). No SDP mismatch.
- Packets: 160-sample PCMU, PT 0, marker on first, +160 timestamp (`packetizer.rs`, test `session.rs:434-461`). Standard.
- Unknown: whether the H8c accepts RTP on the interleaved channel retina picks for the sendonly track and plays it. Never reached because of 2.1. **Guess** that it does (go2rtc reports of EZVIZ siblings; `docs/recon/ezviz-talk.md`).

#### 2.5 Things checked and ruled out

- **Backchannel SDP not offered / 551:** ruled out by the probe log (offered and supported).
- **RTSP auth:** the 401 then authenticated DESCRIBE succeeded in every failing attempt (CSeq 4 at PLAY). Auth works.
- **Capability gating for the LAN tiles:** works (probes `supported=true` mean the button is shown). **Confirmed** by logs; the UI itself was not inspected.
- **PTT state machine / seq handling:** unit tests pass in the design, no race found.
- **Bridge not implementing `audio.talk.open`:** true, but irrelevant for LAN tiles (section 4).

### 3. Are the owner's cameras LAN-reachable with local RTSP? Confirmed (docs and logs only)

- `E:\Applications\Peeper\data\config.toml` (structure only, no values read): 5 cameras = 2 with `provider: lan` (host, `rtsp_port`, `onvif_port` set, no `needs_secret`) and 3 with `provider: bridge:ezviz`.
- `docs/recon/ezviz-studio-inspection.md:18` and `docs/recon/ezviz-studio-baseline.md:18-26`: ability XML says `RtspSupport=1`, `AudioTalkNum=1`, `AudioOutNum=1`. Verified again in the cached ability XML of the H8c (read-only): `AudioInNum=1, AudioOutNum=1, AudioTalkNum=1, RtspSupport=1, RtpoverRtspSupport=1`.
- The app's own RTSP DESCRIBE/SETUP/PLAY to the LAN cameras succeeds in the log, so local RTSP is enabled and reachable. Which of the 5 entries are the two H8c is **Inferred** (the 2 LAN ones).
- The 3 bridge cameras are cloud-only in Peeper. They have no LAN entry, so no mic button can ever show for them (section 4).

### 4. Capability gating: when talk is shown

- LAN provider cameras: shown iff the 3-second probe finds a usable (PCMU/PCMA 8 kHz mono) `sendonly` track. Probe is skipped if the probe fails (auth, offline), then the button stays hidden until the next tile start. There is no re-probe on reconnect or after Settings changes. **Confirmed** (`composition/talk.rs:64-103` records `false` on any error).
- Cloud (`bridge:ezviz`, `bridge:imou`) cameras: never. `talk_probes` is only filled from the LAN branch (`composition/mod.rs:117`), and bridges answer `talk:false`. **Confirmed**.
- A camera that exists in both (LAN entry and cloud entry) shows talk only on the LAN tile. There is no cross-link. **Confirmed**.
- UX gap: when the probe fails for transient reasons the user sees no mic and no message. When talk fails after the button is shown, every error that is not mic, 551 or 401/403 becomes "Can't talk to the camera" with no detail (`composition/talk.rs:105-113`). Not the bug, but it hid it: a framing error and a reset look identical to the user.

### 5. Vendor talk protocol (summary)

Full static-analysis notes (transport selection, `tts://` URL, framing, codec ids, TLS whitelist, unknowns) are in `docs/recon/ezviz-talk-tts.md`. Headline: Studio never uses RTSP for talk. It uses a TLS "TTS" relay (legacy CAS TCP and P2P v3 as alternatives), G.711 mu-law is `encodetype=1`, and the cloud REST call that returns the relay host/port/UUID is not in any native Studio DLL, so cloud talk needs a capture of the owner's own session first (about 7 to 12 engineer-days).

### 6. Fix plan

Order matters: do 6.1 first and test it live before any cloud work.

#### 6.1 Make PLAY tolerate an empty `RTP-Info` (fixes the owner's LAN talk)

Three options. Recommendation: A, with C as the fallback.

- **A. Patch retina via `[patch.crates-io]` to a vendored copy.** Three lines in `retina` 0.4.22:
  - `src/rtsp/parse.rs:760-762` remove `trimmed_len == 0` error;
  - `src/rtsp/table.rs:74` `[] => true`;
  - `src/client/parse.rs:717-719` `if s.is_empty() { continue; }` after `s.trim()`.
  Verified by the scratch repro (section 2.1). Also send the same patch upstream (scottlamb/retina); pushing a PR or fork is outward-facing, so it needs the owner's OK. Cost: a vendored crate (`third_party/retina/`, MIT/Apache notice in `THIRD_PARTY_NOTICES.md`) and `deny.toml` is fine with a path patch. This also fixes the same latent bug for live view on other cameras.
- **B. Own minimal RTSP talk client** in `camdeck-media/src/talk/` (DESCRIBE/SETUP/PLAY + interleaved RTP writes, Digest/Basic auth). About 400 lines and a second RTSP stack. Rejected: too much for a one-header bug.
- **C. Loopback shim:** an in-process 127.0.0.1 TCP forwarder in `talk::session` that deletes a bare `RTP-Info: \r\n` line from the first PLAY reply (server to client only, before any `$` frame). No dependency change, about 80 lines, fully testable. Trade-off: protocol rewriting code we maintain, and retina sees `127.0.0.1` as the base URL (Digest `uri` is derived from our own URL, so auth is unaffected).

#### 6.2 Do not leave sessions behind (addresses 2.3)

- On release and on failure after PLAY, make the TEARDOWN reliable. retina 0.4.22 has no explicit `teardown()` call: it tears down from `Drop` in a background task (`client/mod.rs:3202-3260`) and `SessionGroup::await_teardown` (`client/mod.rs:189-211`) waits for it. Put talk sessions in a `SessionGroup` via `SessionOptions::session_group`, set `TeardownPolicy::Always` in `TalkTarget::options` (`session.rs:47-55`), and `await_teardown` (bounded, ~500 ms) before a new talk starts on the same camera.
- Cooldown: do not start a new talk within ~1.5 s of a failed one for the same tile, so a held key or button cannot hammer the camera (`TalkState` already forbids retry while held; add the cool-down on a fresh press).
- Reuse the probe's DESCRIBE result for the first talk press, or at least never open the probe while a talk session is alive.

#### 6.3 Make failures diagnosable

- Add `TalkFailure::Protocol` (and `Reset`) with a short banner ("The camera answered in an unexpected way" / "The camera closed the connection, try again in a moment"), separate from the generic one (`composition/talk.rs:105-113`, `i18n/*`).
- Log the stage at `debug`: `describe`, `setup`, `play`, `sending` (today `session.rs:163` logs only the error, so the log never shows which RTSP step failed; this research had to infer it from the byte offset).
- Re-probe a LAN tile on reconnect and when the settings change, so a transient probe failure does not hide the button for the whole session (`composition/mod.rs:117`).

#### 6.4 After A works on the H8c (only if the camera still stays silent)

Candidates, each needs the live test: wrong interleaved channel pair for the sendonly track, camera wants RTCP on the backchannel, camera needs the video track also SETUP, or it wants 16 kHz AAC instead of PCMU. Check the capture (section 8, step 7) before changing anything.

#### 6.5 Documentation

- New ADR `docs/adr/0048-retina-empty-header-tolerance.md` (patch choice; supersedes the "Talk works" claim in ADR-0017 until live-verified).
- `docs/recon/ezviz-talk.md`: replace "H8c unverified" with the log-confirmed probe result (PCMU/8000 and MPEG4-GENERIC/16000 both offered) and the PLAY `RTP-Info` quirk; add the section 5 protocol facts.

### 7. Offline test plan (no camera, no cloud)

All fakes are in-process 127.0.0.1 TCP servers. Fake credentials only.

#### 7.1 camdeck-media (unit and integration, `src/camdeck-media/src/talk/session.rs` test module)

Extend `fake_server` (`session.rs:272`) with a `play_headers: &'static str` argument (default empty) and a `challenge: bool` (digest 401 first).

| Test | Asserts |
|---|---|
| `play_with_empty_rtp_info_still_talks` | wire bytes copied from the log: `Session: <fake>`, `RTP-Info: ` empty, `Date:  ...`; status reaches `Talking` and RTP arrives (the regression test for 2.1; fails on current main) |
| `play_with_normal_rtp_info_still_talks` | `RTP-Info: url=trackID=3;seq=1;rtptime=0` still works |
| `talk_authenticates_with_digest_and_keeps_require` | first DESCRIBE gets 401 + `WWW-Authenticate: Digest`, second carries `Authorization` and `Require` |
| `h8c_shaped_sdp_prefers_pcmu` (`sdp.rs` tests) | SDP with `m=audio 0 RTP/AVP 0 104`, `PCMU/8000/1`, `MPEG4-GENERIC/16000/1`, `a=sendonly` yields PCMU, both formats listed |
| `reset_after_authenticated_describe_fails_cleanly` | server closes after the second DESCRIBE; status is `Failed(Rtsp(..))` within 1 s, no hang |
| `failed_play_sends_teardown_before_closing` | server answers PLAY with 454; the server sees TEARDOWN (needs 6.2) |
| `release_sends_teardown_and_waits` | drop the handle during talk; server sees TEARDOWN before EOF (6.2) |
| `talk_after_failure_waits_for_cooldown` | in `src/camdeck-app/src/talk.rs` with a fake clock (6.2) |
| `fifty_ms_mic_chunks_pace_frames_at_20ms` | existing `packetizer` tests extended with an irregular chunk size source |

If option C (shim) is chosen: `talk/shim.rs` tests `shim_removes_bare_rtp_info_line`, `shim_keeps_other_headers`, `shim_passes_interleaved_frames_untouched`, `shim_handles_header_split_across_reads`.

#### 7.2 camdeck-app (`src/camdeck-app/src/composition/talk.rs` tests)

| Test | Asserts |
|---|---|
| `run_reports_talking_then_ended` | `run()` with a fake opener (existing `Fake`), `FakeMic`, fake RTSP server and a recording `Notifier`: `Talking`, then `Ended` after abort |
| `framing_error_maps_to_protocol_failure` | after 6.3 |
| `probe_failure_does_not_stick_after_reconnect` | after 6.3 |
| `bridge_tile_never_gets_talk` (`tiles.rs` tests) | `talk_probes` has no entry for a `bridge:` id, `capabilities()` keeps `talk=false` even if the cloud device says `listen=true` |
| `mic_denied_shows_banner_and_no_rtsp` | existing mapping test plus assert server saw zero requests |

#### 7.3 Cloud talk (only when item 5.6 is closed): `helpers/ezviz-cas`

New `src/tts.rs` plus `tests/tts_fake.rs`, a pure-TCP fake TTS server (TLS and ECDH layers faked or skipped):

- `tts_url_roundtrips_the_grammar`: build and parse `tts://host:port/talk?dev=..&chann=..&encodetype=..&authssn=..&cln=..&biz=NULL`.
- `codec_ids_match_the_vendor_table`: G711_MU=1, G711_A=2, AAC=7, OPUS_16=0x14 (table in 5.4).
- `control_header_layout`: `{1,4,0,len}` big-endian; `{5,4,0,len}` when encrypted.
- `response_header_accepts_types_2_and_4_only` and `rejects_body_over_512`.
- `audio_frame_header_layout`: `{3,0x4100,0,len}`; `{7,...}` encrypted.
- `bridge_audio_talk_open_streams_g711_frames` in `camdeck-bridge-testkit` conformance: `audio.talk.open` then PCM frames reach the fake TTS socket (protocol 1.2, schema, `camdeck-bridge-ezviz` `rpc.rs`).

### 8. The live test the owner must consent to

Purpose: confirm the fix and learn whether the H8c plays the audio. Nothing in the cloud is touched.

Consent items:
- **What is touched:** one of the two LAN-connected H8c cameras, over the owner's LAN, port 554 (local RTSP, already used for live view). It opens one extra RTSP session for a few seconds per press. The camera's speaker will play what the PC microphone hears (a person standing near the camera will hear it). No camera setting, PTZ, firmware or cloud account is changed or contacted. No Studio is run.
- **Risk:** low and reversible. Worst case the camera's speaker plays noise or a loud tone; the RTSP session limit is hit, which clears itself after the camera's session timeout (about 60 s); a short reboot of RTSP is not expected. Warn anyone near the camera first, and use a low PC microphone gain.
- **Pre-conditions:** Windows Settings > Privacy & security > Microphone > "Let desktop apps access your microphone" is on; a default communications microphone exists; the fixed build (6.1) is installed in a scratch folder, not over the owner's running Peeper.

Steps (each short):
1. Close Peeper-side retry loops: use only one tile, do not hold the talk button for more than 3 s at a time.
2. Run `camdeck --probe-talk <camera name>` (read-only DESCRIBE). Expect `payload 0 PCMU/8000/1 supported` and `talk: yes (PCMU)`. It never prints the URL or the credentials.
3. On the same tile press and hold the mic button (or Space) for about 2 s while speaking "one two three", with a second person at the camera listening. Expected: pill "Talking", sound from the camera.
4. Release. Expected: pill disappears, the log shows the talk ending without error; the camera stays visible and listening still works.
5. Repeat step 3 five times, 3 s apart. Expected: no `10054`, no framing error.
6. Hold-press-release rapidly 6 times in 8 s (the old failing pattern). Expected: no connection resets once TEARDOWN is explicit (6.2). If resets reappear, the camera has a session limit (candidate 2.3 confirmed).
7. Optional (owner decides): run a packet capture on the PC (Wireshark, TCP port 554 of that camera) during step 3 so the RTSP exchange and the interleaved RTP can be read afterwards. The capture contains the camera password and must not be committed or pasted.
8. Report: the masked log lines for the session (`python -X utf8 .../mgrep.py <log> "talk|backchannel"`), and whether the person heard the audio (yes, no, distorted, delayed).

Stop immediately and report if: the camera starts a loud tone, live view of that camera drops and does not return within a minute, or any step asks for a password.

### 9. Open points for the coordinator

- Owner decision: option A (vendored patched retina plus an upstream PR, an outward-facing action) versus option C (loopback shim). Recommendation: A.
- The three cloud-only tiles cannot talk until the cloud path (section 5) is built; the missing piece is the cloud REST call (5.6, item 1).
- Not in scope here but noticed: the log shows `vendor error 400` for `ImageFlip` quick control and `alarm preview failed kind="not supported"` (other items).
