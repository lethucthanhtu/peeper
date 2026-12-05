# Research: Per-Preset Detection Area

Status: research (2026-12-05). No code changed.

## 1. Problem

A PTZ camera watches different scenes at different presets: preset A looks at the front door (only the doorway should trigger alerts, ignoring the street), while preset B looks at the family car (only the driveway should trigger alerts, ignoring swaying trees). Today, a camera has at most **one** static detection grid. When the user or a preset schedule moves the camera from A to B, the old grid stays fixed in screen coordinates and covers the wrong part of the scene, causing false alarms or missed events.

## 2. Current State in This Repo

- **Core model (`src/camdeck-core/src/area.rs`):** `DetectionArea` stores a brand-neutral `rows x cols` boolean grid with `DetectionZone::{Motion, Human}` and `AREA_MAX_DIM = 64`. `DetectionAreas` (`src/camdeck-core/src/traits.rs`) exposes whole-area `get()` and `set(area)`.
- **Bridge protocol (`src/camdeck-bridge/src/proto/methods.rs`):** `DetectionAreaValue` (`settings.get`/`settings.set` key `detectionArea`, protocol 1.3) allows `1..=64` in `is_valid()`, but `from_row_masks()` and `to_row_masks()` cap `cols <= 32` because vendor row masks are packed into `u32`.
- **EZVIZ bridge (`src/camdeck-bridge-ezviz/src/controls.rs`, `src/camdeck-bridge-ezviz/src/api/wire.rs`):** `Controls::set_area` enforces `AreaKind::Motion`, `MOTION_AREA_MAX = 32`, and a **3-call fail-safe sequence**: `queryMotionDetectArea` (verify size matches), `configMotionDetectArea` (write decimal row masks), and `queryMotionDetectArea` read-back (restore original on mismatch or error). Note: `docs/adr/0027-detection-area.md` (2026-12-04 update) records that EZVIZ area reads on the owner's hardware still fail value validation and await a `motion area reply` log line.
- **Imou bridge (`src/camdeck-bridge-imou/src/rpc.rs`, `src/camdeck-bridge-imou/src/settings.rs`):** `set_area` enforces `AreaKind::Motion`, `REGION_MAX = 32`, and the same 3-call fail-safe read → `setDeviceAlarmRegion` → read-back/restore sequence via `getDeviceAlarmParam`.
- **LAN / ONVIF (`src/camdeck-lan/src/onvif/analytics.rs`, `src/camdeck-app/src/composition/detection_area.rs`):** ONVIF reads `CellMotionEngine` + `CellMotionDetector` (`ActiveCells`) read-only (`ModifyRules` is omitted because it overwrites unmodeled vendor parameters). A LAN tile prefers its editable cloud twin (matched by serial), falling back to read-only ONVIF.
- **Config & preset storage (`src/camdeck-config/src/model.rs`, `src/camdeck-config/src/migrate.rs`):** `Config` (`version = 1`) stores `preset_names: BTreeMap<String, BTreeMap<String, String>>` (`device_id -> preset_id -> name`) and `preset_schedules: BTreeMap<String, CameraPresetSchedule>` (lenient per-entry deserialization). Actual preset positions live on the device/cloud (`src/camdeck-lan/src/onvif/ptz.rs` via ONVIF `GetPresets`/`SetPreset`, `src/camdeck-bridge-imou/src/rpc.rs` via cloud presets; EZVIZ cloud has no verified preset API per `docs/recon/ezviz-live-quality-light-presets.md`, so H8c presets come from ONVIF). **No detection areas are persisted in `config.toml` today.**
- **Preset moves:** Triggered from three paths: UI (`src/camdeck-app/src/ui/ptz.rs`, `PtzCmd::Goto`), scheduler (`src/camdeck-app/src/preset_schedule.rs`, `Effect::ScheduledGotoPreset`, ADR-0029), and MCP (`src/camdeck-app/src/mcp.rs`, `Call::PtzGoto`). `AppState` remembers the last picked preset for UI display, not as a verified camera position.
- **App-side detection (`src/camdeck-app/src/detect/worker.rs`, `motion.rs`, `mod.rs`):** Local `MotionDetector` (64-cell grey diff grid) and YOLOX object detector (`tract-onnx` / WinML) run on the **entire frame** with no spatial mask support.

## 3. Firmware Reality: One Area or One per Preset?

Consumer PTZ cameras (EZVIZ H8c, Imou Cruiser) hold **one channel-level motion detection bitmap** in firmware, not one per preset:
- EZVIZ legacy endpoints (`queryMotionDetectArea` / `configMotionDetectArea`) take only `(subSerial, channelNo=1)`.
- Imou Open Platform endpoints (`getDeviceAlarmParam` / `setDeviceAlarmRegion`) take only `(deviceId, channelId=0)`.
- ONVIF Analytics (`GetRules` / `ModifyRules`) binds `CellMotionDetector` to the profile's `VideoAnalyticsConfiguration`, not to a `PresetToken`.
- Enterprise Hikvision/Dahua domes sometimes offer "Smart Event per preset", but consumer EZVIZ/Imou lines expose only a single global 2D frame grid ([Home Assistant / ONVIF community reports](https://community.home-assistant.io/), `docs/recon/detection-area.md`).

Therefore, **Peeper must own the preset → area mapping** and switch the active area when a preset is selected.

## 4. Options Compared

| Dimension | A. Push to camera on preset move | B. App-side detection mask only | C. Hybrid: app-side mask + optional camera push |
|---|---|---|---|
| **Cameras supported** | Cloud-editable only (EZVIZ, Imou) | All cameras (LAN/ONVIF, bridges, read-only) | All for local detection; cloud-editable for camera push |
| **Vendor app & SD alerts** | Updated on camera | Unchanged (camera keeps one static grid) | Updated when camera push is enabled |
| **Switch latency** | 1–3 s (3 cloud round-trips per move) | Instant (0 ms, in-memory) | Instant locally; async push after settle |
| **Offline / rate-limit resilience** | Fails when offline; risks cloud throttling | Works 100% offline | Local always works; push retries/notifies on failure |
| **Flash wear on camera** | Writes camera NVRAM on every scheduled switch | None | Bounded by dedup (skip if unchanged) + opt-in |
| **Blocks on EZVIZ read bug (ADR-0027)** | Yes (cannot write without valid read) | No | Phase 1 unblocked; Phase 2 waits for EZVIZ confirm |
| **Works while Peeper is closed** | Yes (last pushed area stays on camera) | No (local detection needs Peeper open) | Camera keeps last pushed area; local needs Peeper |
| **Local `Objects` (YOLOX) support** | No (camera motion only) | Yes (filters boxes by zone overlap) | Yes |

## 5. Recommendation

Adopt **Option C (Hybrid)** in two clear layers:

1. **Always-available local mask (Phase 1–2):** Store per-preset `DetectionArea` grids in `config.toml` and apply the active preset's mask inside `camdeck-app::detect` (both `MotionDetector` cell masking and YOLOX `NormRect` filtering by center/bottom-center or overlap threshold). This delivers immediate value for every camera brand, works offline, has zero hardware risk, and is unblocked by the EZVIZ `queryMotionDetectArea` read issue.
2. **Opt-in camera push (Phase 3):** Add a per-camera toggle `"Sync area to camera on preset move"` (default `false` until EZVIZ/Imou hardware area writes are verified). When enabled and the tile has `AreaOffer::Editable`, moving to a preset with a saved area waits a short settle delay (e.g., 1.5 s) and calls `DetectionAreas::set` **only if** the target area differs from the last confirmed camera area and matches the camera's `(rows, cols)`.

### Data Model & Migration

Follow the existing `preset_names` and `preset_schedules` pattern in `src/camdeck-config/src/model.rs` (stays at `Config.version = 1`, zero breaking migration):

```toml
# Optional per-camera flag; absent defaults to false
[detection.cameras."lan:<uuid>"]
sync_preset_area_to_camera = false

# device_id -> preset_id -> saved area (omitted when empty)
[preset_areas."lan:<uuid>"."1"]
kind = "motion"   # or "human"
rows = 18
cols = 22
cells = "000111..." # rows * cols of '0'/'1'; validated with DetectionArea::from_cells
```

- **Grid size for LAN-only cameras:** If the camera reports a grid (cloud or ONVIF), initialize new preset areas at that `(rows, cols)`; otherwise default to `18 x 22` (matching common vendor aspect). App-side masking maps any `rows x cols` grid (up to `AREA_MAX_DIM = 64`) to normalized `[0, 1]` frame coordinates, while camera push strictly requires `(rows, cols) == camera_grid` (never silently resamples on write).
- **Migration & tolerance:** Use `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]` and a `lenient_preset_areas` deserializer (mirroring `lenient_schedules`) that drops invalid entries with a `tracing::warn!` instead of failing `config.toml` load. Older configs load unchanged with zero warnings; deleting a camera or preset cleans up its `preset_areas` entry.

### Applying on Preset Move & State Tracking

- Track `active_preset: HashMap<DeviceId, PresetId>` in `AppState`.
- **Set** `active_preset` when a preset goto succeeds from **any** source: UI dropdown (`PtzCmd::Goto`), `PresetScheduler` (`Effect::ScheduledGotoPreset`), or MCP (`Call::PtzGoto`).
- **Clear** `active_preset` on any manual pan/tilt/point (`PtzCmd::Move`, `PtzCmd::Point`, MCP `Call::PtzMove`) and reset `MotionDetector::reset()` during/after PTZ motion (~1.5 s settle window) so camera panning does not trigger false motion alerts.
- **No area saved for preset B:** Fall back to full-frame local detection (do not keep preset A's mask!) and do not push an unconfigured area to the camera.

### UI Design

- Reuse `src/camdeck-app/src/ui/detection_area.rs` modal: add a top **Target** selector (`"Camera default (live)"` vs each saved preset by resolved name). Switching target loads that preset's saved grid (or offers `"Copy from current"` / `"Move camera to preset to preview"` so the user paints over the right background frame!).
- In `ui/ptz.rs` preset list, show a subtle zone badge on presets that have a saved area.
- Tile overlay (`AreaMsg::Toggle`) shows the active preset's area with a caption naming the preset (or camera's live area if no preset is active).

## 6. Risks

- **External PTZ moves (drift):** If the user pans the camera from the EZVIZ/Imou phone app or auto-tracking moves the lens, Peeper does not know (consumer ONVIF `GetStatus` is unreliable). The wrong local mask or pushed area stays active until the next preset command. *Mitigation:* show active preset badge on tile; optionally auto-clear when auto-tracking is enabled.
- **Flash wear & cloud rate limits:** Frequent preset patrol schedules pushing `configMotionDetectArea` / `setDeviceAlarmRegion` (3 HTTP calls each) could hit cloud throttling or wear camera flash. *Mitigation:* opt-in toggle, dedup identical areas, minimum cooldown (e.g., 30 s) between camera writes, and clear failure notice in Notification Centre.
- **EZVIZ read parser blocker:** Until the owner captures one `motion area reply` log line (ADR-0027) and bit-order/dimensions are verified on the H8c, camera push cannot be trusted on EZVIZ.
- **`AREA_MAX_DIM` (64) vs bridge mask width (32):** `camdeck-core` allows up to 64x64, but EZVIZ/Imou `u32` row masks cap `cols <= 32`. Validating camera-push dimensions against the camera's live `get()` already protects this.
- **Motion false positives during PTZ transit:** Moving between presets changes 100% of pixels. `GLOBAL_CHANGE = 0.6` (`motion.rs`) catches full-frame shifts, but slow/partial settling needs an explicit 1.5–2 s suppression window after `goto_preset`.

## 7. Open Questions for the Owner

1. Which matters more for your H8c cameras: **Peeper's local detection/notifications** (works offline, supports person/car boxes) or **EZVIZ app push notifications** (requires cloud push on preset move)?
2. Can you capture the `motion area reply` line from `logs/bridge-ezviz.log` (per ADR-0027) so we can unblock real-hardware EZVIZ area writes?
3. When a camera has auto-tracking turned on, should Peeper disable per-preset masking for that camera (since the lens leaves the preset)?
4. Should opening the editor for preset B automatically move the camera to preset B (after a confirmation button) so you can paint over the live view?

## 8. Phased Plan, Test Strategy & Effort Estimate

| Phase | Scope | Test Strategy | Estimate |
|---|---|---|---|
| **P1: Model & App-side Mask** | `Config.preset_areas` + lenient serde; `DetectionArea` overlap helper in `camdeck-core`; pass optional mask + PTZ settle suppression into `detect::worker` / `motion.rs` / YOLOX filter. | Unit tests: TOML round-trip, lenient bad-entry drop, camera/preset delete cleanup; `MotionDetector` & `NormRect` mask hit/miss + edge cells; settle suppression with fake clock. | 2–3 days |
| **P2: Preset Tracking & Editor UI** | `active_preset` state machine across UI, `PresetScheduler`, and MCP; preset target selector & `"Move to preview"` button in `ui/detection_area.rs`; EN/VI i18n keys. | Pure reducer unit tests (`state.rs`: goto sets preset, manual move clears, unconfigured preset resets mask); UI geometry tests (`ui/detection_area.rs`). | 2–3 days |
| **P3: Opt-in Camera Push** | Unblock EZVIZ `queryMotionDetectArea` (after owner log); per-camera sync toggle; settle timer + dedup + cooldown + Notification Centre error reporting on write failure. | Integration tests with EZVIZ/Imou fake bridges & wiremock: verify 3-call write on preset switch, skip on identical grid, fail-safe rollback + notification on offline/mismatch, no write on read-only ONVIF. | 2–3 days |

**Total effort:** ~6–9 engineering days (P1+P2 deliver full local functionality in ~4–6 days).
