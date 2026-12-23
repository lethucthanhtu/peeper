# ADR-0046: PTZ panorama scan (2D only)

- Status: accepted (amended 2026-12-13 by ADR-0078: a second picture source for the map, see the amendment at the end; amended 2026-12-23: the 2D map may start a scan, requirement 1)
- Date: 2026-12-05
- Supersedes: nothing. Narrows `docs/research/3d-scan.md` to its 2D part; 3D reconstruction stays out of scope.

## Context

`docs/research/3d-scan.md` looked at building a model of a room by moving a PTZ camera around. A PTZ camera rotates about a point that is close to its optical centre, so it has no baseline. The views are related by a homography, and the best you can build is a panorama, not a 3D model. This ADR picks that 2D path: a user-started scan of one PTZ camera that ends in a stitched panorama you can click to turn the camera.

Facts from the code that constrain the design:

- **PTZ API.** `camdeck_core::traits::Ptz` exposes `continuous_move(v, timeout)`, `stop`, `presets`, `goto_preset`, `set_preset`, `remove_preset` and `point(x, y)` (normalised, only when `PtzCaps::tap_to_point`). It has no absolute move and no position read-back. `PtzCaps.absolute` and `PtzCaps.relative` exist but are reserved and unused.
- **Vendors.**
  - EZVIZ cloud PTZ is direction + speed + timer (open loop) and supports tap-to-point.
  - Imou is direction + speed + timer without tap-to-point.
  - ONVIF in `camdeck-lan` implements continuous move, stop and presets, but not `AbsoluteMove` or `GetStatus` yet.
  - Most real cameras in use are relative-only.
- **Manual input path.** Every manual PTZ source becomes `Msg::Ptz(DeviceId, PtzCmd)`. That covers the PTZ panel (`ui/ptz.rs`), preset schedule UI (`ui/preset_schedule.rs`), gamepad (`ui/pad.rs`) and MCP (`mcp.rs` `PtzMove`/`PtzGoto`). The handler in `state.rs` calls `PresetScheduler::note_manual` and emits `Effect::Ptz`. The preset scheduler emits `Effect::ScheduledGotoPreset` on its own path.
- **App shape.** The app is Elm-style: `update(state, Msg) -> Vec<Effect>`, and effects run in `composition/mod.rs`. The process has a 125 MB RAM target, `wgpu` is banned (`deny.toml`), and heavy work goes out of process.
- **Frames.** `TileHandle::frame_jpeg()` returns a locally decoded frame (`Ctrl::Snapshot`). `snapshot::capture` prefers the *device* snapshot, which for cloud bridges can be a cloud capture. That is unsuitable here: it is slower, may not match the live view, and adds a cloud round-trip.
- **Detection.** YOLOX nano runs in process through tract (`detect/yolox.rs`, `detect/worker.rs`) with `Class::{Person, Vehicle, Animal, Motion}`. Hardware: i5-13600K, 32 GB, RTX 5070, no CUDA toolkit (ONNX on DirectML or CPU).
- **Licensing.** `deny.toml` allows MIT, Apache-2.0, BSD-2/3, ISC, Unicode-3.0 and Zlib. Already in the lock file: `image 0.25` (jpeg, png), `zune-jpeg`, `png`, `fastrand`, `serde_json`.

Safety requirements from the owner (not negotiable):

1. A scan starts from two places only: Start in the scan dialog, with the session's approval, or the 2D map while it is built and the Map screen is open (ADR-0078 section 4, no approval). No schedule, timer, agent or MCP tool starts one.
2. Move budgets: at most 15 moves per camera per scan, at most 40 scan moves app-wide (rolling 60 min), and at most 5 minutes per scan.
3. At least 3 s cooldown between moves and at least 2 s settle before a capture.
4. Abort on any manual PTZ, gamepad or MCP input.
5. Park at the home preset after finish or abort.
6. Alerts suppressed for the scanning camera during the scan.
7. Privacy: exclusion sectors; YOLOX masking of people and vehicles before anything is saved; local storage only under `<DataDir>\scans\<id>`.

## Decision

### 1. Components

| Component | Where | Role |
|---|---|---|
| `camdeck-pano` (new lib crate) | `src/camdeck-pano` | `manifest` (scan.json v1 serde types) and `geom` (equirectangular/rectilinear maths) are always built. Feature `stitch` adds the stitcher. Feature `synth` adds the synthetic panorama, view renderer and `FakePtzCamera`. |
| `peeper-stitch.exe` (new bin) | `src/camdeck-pano/src/bin/peeper-stitch.rs` | Out-of-process stitcher and locator. Built with `stitch`. |
| Scan controller | `src/camdeck-app/src/scan/` | Pure state machine with an injected clock, plus the budget ledger and planner. |
| Effects wiring | `composition/scan.rs` | Runs `ScanMove`/`ScanCapture`/`ScanPark`/`ScanStitch` effects. |
| Privacy masker | `src/camdeck-app/src/scan/privacy.rs` | YOLOX one-shot on every frame before the write. Fail-closed. |
| Viewer | `src/camdeck-app/src/ui/scan_viewer.rs` | egui panorama viewer and click-to-point. |
| Trait extension | `camdeck-core` | `Ptz::absolute_move` and `Ptz::position`, defaulting to `NotSupported`. |

`camdeck-app` depends on `camdeck-pano` with `default-features = false` (manifest + geom only). The heavy stitch dependencies never link into `peeper.exe`.

### 2. Capture controller

**State machine.** `ScanController` lives in `AppState`, like `PresetScheduler`. It is pure: `step(now, event) -> Vec<ScanAction>`, and `update` turns those actions into `Effect`s.

```
Idle
 └─ Start(device, plan) ─► Preparing      (pre-flight checks; switch tile to Main stream; note_manual hold)
Preparing ─► Moving(i)                    (emit ScanMove for stop i)
Moving(i) ─ MoveDone ─► Settling(i)       (start 2 s settle timer)
Settling(i) ─ timer + stable ─► Capturing(i)  (emit ScanCapture; request a frame decoded after settle)
Capturing(i) ─ FrameReady ─► Masking(i)   (YOLOX one-shot, fill boxes)
Masking(i) ─ Saved ─► Moving(i+1) after cooldown | Parking when plan exhausted
Parking ─ ParkDone ─► Stitching           (spawn peeper-stitch; camera is idle again)
Stitching ─ Done ─► Checking | Done       (Checking only when the camera answered the park and was not moved since)
Stitching ─ Failed ─► Failed
Checking ─ HomeChecked | time limit | abort ─► Done   (one live picture against the panorama; amendment 2026-12-23)
any state ─ AbortReason ─► Parking(abort) ─► Aborted   (frames already saved are kept, marked partial)
```

**Pre-flight checks** (any failure means the scan is not started and the reason is shown):

- The device has `PtzCaps::presets`. A home preset is chosen (default: preset 1) and exists in the device's preset list.
- The tile is live and has a decoded frame.
- The YOLOX model loads (`Detector` health check).
- The app-wide budget ledger has room for at least 3 moves plus park.
- No other scan is running. Only one scan may run at a time.

**Budgets.** `ScanBudget` is a value type with these constants:

| Limit | Value | Enforced by |
|---|---|---|
| Moves per camera per scan | 15, **including** the park move, so at most 14 positioning moves | planner caps the plan; controller refuses move 15 unless it is the park |
| Scan moves app-wide | 40 in a rolling 60-minute window | in-memory `MoveLedger` (timestamps); not persisted, so a restart resets it. The map's scan record (ADR-0078 section 4) is what stops repeated scans after a restart |
| Scan duration | 5 min hard deadline from Start | the deadline triggers Abort; the park move is always allowed past the deadline |
| Cooldown | the next move is sent ≥ 3 s after the previous `MoveDone` | controller timer |
| Settle | capture uses a frame decoded ≥ 2 s after `MoveDone` | controller timer + frame timestamp |
| Stability | thumbnail difference below threshold, up to +2 s extra wait; if still unstable, capture anyway and flag the frame `unstable` | controller |

One stop takes about 7 s, so a 14-stop scan takes about 100 s, well under the deadline. Each pulse in relative mode counts as one move.

**Abort sources.** Every one of these leads to `Parking(abort)`:

- **Any `Msg::Ptz` for any device**, including `PtzCmd::Stop`. That covers the PTZ panel, gamepad, MCP and the preset schedule UI, because they all go through `Msg::Ptz`. The check sits at the top of the `Msg::Ptz` arm: if a scan is active, abort first, then handle the user's command normally. If the command targets the scanning camera, the user's move wins and the park move is **skipped**, because the user now has control.
- The user presses Stop scan or closes the scan dialog.
- The scanning device is removed or disabled, its stream is lost for more than 10 s, eco mode pauses the tile, or the app shuts down. On shutdown the park is attempted fire-and-forget with a 2 s timeout.
- The 5-minute deadline.
- A move or preset command returns an error twice in a row.
- The privacy model fails (fail-closed, see §6).

**PTZ paths.** Scan moves **never** go through `Msg::Ptz`, otherwise they would trigger their own abort. New effects:

- `Effect::ScanMove { device, step: ScanStep }`, where `ScanStep` is `Preset(PresetId) | Absolute(PtzPosition) | Pulse { velocity, millis }`.
- `Effect::ScanPark { device, home: PresetId }`
- `Effect::ScanCapture { device, not_before: Instant }`
- `Effect::ScanStitch { scan_dir }`

`composition/scan.rs` runs them with the same `rt.tiles.ptz_target(device)` handle that `Effect::Ptz` uses, and reports back through `Msg::Scan(ScanEvent::{MoveDone, MoveFailed, FrameReady, Saved, ParkDone, StitchProgress, StitchDone})`.

While a scan runs:

- `PresetScheduler::note_manual(device)` is called at Start and again at each move. This keeps the scheduler away from the camera (`MANUAL_HOLD_SECS = 300`).
- Any `Effect::ScheduledGotoPreset` for the scanning device is dropped in `update`.
- MCP `PtzMove`/`PtzGoto` still reach `Msg::Ptz` and abort the scan. MCP gets no scan tools in this ADR.

**Frame source.** `ScanCapture` uses `TileHandle::frame_jpeg()` (the local decoded frame), **never** `snapshot::capture`/device snapshot. The tile is switched to the Main stream at Preparing and restored at Done/Aborted. The frame must carry a decode timestamp later than `not_before`. `frame_jpeg` gets a new variant `frame_jpeg_after(Instant)` that waits for a fresh frame, timing out at 3 s.

### 3. Position planning

Three plan modes. The planner is a pure function `plan(caps, cfg) -> ScanPlan` with at most 14 steps.

**(a) Preset mode** (any camera with presets):

- The user ticks which existing presets are stops. The home preset is always the park target and can also be a stop.
- Only ticked presets are visited, which also makes this the strongest privacy exclusion.
- The order is nearest-neighbour by preset number. Order does not matter to the stitcher.

**(b) Absolute grid** (only when `Ptz::absolute_move` is supported; today none, ONVIF after S6):

- Horizontal FOV prior `hfov = 90°` at the widest zoom, configurable from 40° to 120°. The vertical FOV comes from the frame aspect ratio.
- 35% overlap gives a step of `0.65 × hfov` (58.5° by default).
- The pan range is the device range minus exclusion sectors. Tilt has one row at 0°, or two rows at ±0.3 × vfov.
- Serpentine order.
- Zoom is set to 0 (widest) on the first move.
- If the plan has more than 14 steps, the step grows until it fits. If overlap would drop below 20%, the range is cropped instead and the UI says so.

**(c) Relative timed sweep** (EZVIZ, Imou, ONVIF without absolute):

- Start at home. Pulse `continuous_move` pan right at a fixed speed.
- The first pulse is a short 400 ms probe. After each settle, the in-app shift estimator measures the image shift, and the pulse length is adapted so the next shift is about 65% of the frame width (35% overlap).
- **Shift estimator.** Brute-force normalised cross-correlation on 160×90 greyscale thumbnails, searching ±60% horizontal and ±20% vertical. About 1 ms per pair on the target CPU. It lives in `camdeck-pano::geom::thumb_shift`, which has no heavy dependencies.
- **End stop.** If the shift after a full pulse is under 3% of the width twice, the camera is at its mechanical limit, and the sweep reverses to the left side of home or ends.
- **Closure.** If the latest thumbnail matches the home thumbnail at ≥ 0.8 NCC after at least 270° of estimated travel, the sweep has wrapped 360° and stops.
- One row by default. The optional second row tilts down by one 400 ms tilt pulse before sweeping back (serpentine).
- Each pulse's `(velocity, millis, measured_shift)` is saved in the manifest. Click-to-point uses it as the deg/s calibration (§5).

**Zoom.** All modes assume the widest zoom. Absolute mode sets it. Preset and relative modes take whatever zoom the presets or current state have, and the stitcher estimates focal length per scan. Mixed zoom between presets is reported by the stitcher as a focal outlier; that frame is dropped and the scan is not failed.

### 4. Stitching

**Crate choice.** Pure Rust, no OpenCV:

| Need | Choice | Licence |
|---|---|---|
| Decode/encode | `image 0.25` (already a dependency; jpeg/png) | MIT OR Apache-2.0 |
| Corners, descriptors, blur | `imageproc 0.27` with `default-features = false` (FAST9, BRIEF, gaussian blur) | MIT |
| Linear algebra | `nalgebra 0.35` (DLT via SVD, LM normal equations) | Apache-2.0 |
| RANSAC, matching, bundle adjustment, warping, blending | written in-house in `camdeck-pano::stitch` | n/a |
| Randomness | `fastrand` (seeded, deterministic tests) | MIT OR Apache-2.0 |

Rejected:

- `opencv` crate: needs a C++ toolchain and a 100+ MB DLL on Windows. It breaks the pure-Rust MSVC build and the installer size.
- `rustfft` phase correlation: brute-force NCC at thumbnail size is enough.
- `imageproc`'s `rayon` feature: the stitcher uses `std::thread::scope` over frame pairs with a 4-thread cap, which keeps the process at below-normal priority predictable.

S2 must re-check `cargo deny check` when the crates are added, because `imageproc` pulls `rand 0.10`, `rand_distr`, `num` and `itertools`. All are MIT/Apache, but the duplicate-version policy might flag `rand`.

**Pipeline** (inside `peeper-stitch`):

1. Load `frames/NN.jpg`. Downscale to 1024 px wide for registration and keep the full-size image for rendering.
2. **Features.** FAST9 with a threshold adapted so each 8×6 grid cell keeps its strongest corners, about 1000 corners in total. BRIEF-256 on a blurred image. Privacy-masked rectangles (from the manifest) and a 16 px border are excluded.
3. **Matching.** All pairs (N ≤ 14, so 91 pairs at most). Hamming nearest neighbour with ratio test 0.8 and cross-check.
4. **Homography RANSAC.** 4-point DLT with Hartley normalisation, 3 px threshold at 1024 px, adaptive iteration count up to 2000, seeded. A pair is accepted with ≥ 25 inliers and inlier ratio ≥ 0.3.
5. **Focal estimate.** Per-pair focal from the homography (Szeliski/Shum method). Take the median over accepted pairs, falling back to the `hfov` prior from the manifest.
6. **Initial rotations.** Maximum spanning tree weighted by inlier count. Chain `R_j = K⁻¹ H_ij K R_i`.
7. **Bundle adjustment.** Levenberg–Marquardt over 3 rotation parameters per frame (axis-angle) + 1 shared focal length, minimising the ray-angle error of inliers. Huber loss. At most 50 iterations.
8. **Wave correction.** Pick the up vector that minimises the variance of the frames' x-axes (Brown & Lowe), so the horizon comes out level.
9. **Projection.** Spherical/equirectangular. Output width is `min(8192, 360°·f_px/hfov_scale)`, cropped to the covered yaw/pitch box. Output `panorama.jpg` (q 90) and `panorama_preview.jpg` (≤ 4096 px wide, q 85).
10. **Blend.** Per-frame scalar gain compensation (least squares on overlap means), then feather blending with a 32 px band on distance-to-edge weights. No multiband blending in v1.
11. **Islands.** Frames that connect to nothing are reported as `unregistered` in the manifest and the UI ("3 of 12 frames could not be placed"). The largest connected component is rendered. If it has fewer than 2 frames, the stitch fails.
12. Exclusion rects from the manifest are filled mid-grey in the output.

**Process contract.**

- `peeper-stitch stitch --scan <dir>` writes the outputs and updates `scan.json` (`stitch` section) atomically (temp + rename). It prints JSON lines `{"stage":"features","done":3,"total":12}` and ends with `{"result":"ok"|"failed","reason":...}`.
- `peeper-stitch locate --scan <dir> --frame <jpg>` registers one new frame against the panorama's frames and prints `{"yaw":..,"pitch":..,"inliers":..}`.
- It is launched by `composition/scan.rs` with `CREATE_NO_WINDOW`, `BELOW_NORMAL_PRIORITY_CLASS`, and a job object with kill-on-close, so it dies with Peeper.
- It is timed out after 60 s.
- Paths are passed as arguments; it reads nothing else, has no network access and needs no config.

### 5. Panorama ↔ PTZ mapping (click-to-point)

The manifest stores each frame's anchor (`Preset(n)`, `Absolute{pan,tilt,zoom}` or `Pulses{from: anchor, list}`) and its solved pose (yaw, pitch, roll, focal). A click on the panorama gives `(yaw, pitch)` via `geom::equirect_to_angles`.

- **Absolute cameras.** Fit a linear map `pan = a·yaw + b`, `tilt = c·pitch + d` by least squares over frames that have both a commanded absolute position and a solved pose. Issue `absolute_move`. If the residual is above 2°, report "approximate" in the UI.
- **Relative with tap-to-point (EZVIZ).**
  1. Pick the frame whose centre is nearest to the click.
  2. Go to that frame's anchor: its preset, or home + replay of its recorded pulses.
  3. Convert the click into normalised `(x, y)` inside that frame using its solved pose (`geom::angles_to_frame`) and call `point(x, y)`.
  4. Correction loop, at most 2 iterations: take a settled frame, run `peeper-stitch locate`, and if the error is > 3°, `point` again with the residual.
- **Relative without tap-to-point (Imou, ONVIF without absolute).** Same anchor step. Then send pan and tilt pulses using the deg/s fitted from the manifest's `(millis, measured_shift)` records (shift in pixels × degrees per pixel from the solved focal). Then the same locate/correct loop, at most 2 iterations.
- **Presets only (no pulses possible).** Go to the nearest preset frame and say so.

Click-to-point is a **manual user move**, not part of a scan:

- It is sent as `Msg::Ptz(device, PtzCmd::Point{..})` or a new `PtzCmd::GotoAngles` variant handled by the same arm, so it calls `note_manual`, is logged like other manual moves and can be cancelled by other input.
- A newer click or any other `Msg::Ptz` on that device cancels a pending correction loop.
- It is limited to one in flight per device and has a 3 s cooldown between its own moves.
- It does not count toward the scan move budget.

### 6. Privacy

**Exclusion sectors.**

- Preset mode: only ticked presets are visited.
- Absolute mode: pan/tilt exclusion sectors in degrees, stored per device in config (`scan.exclusions`). Planned stops whose frame would overlap a sector are dropped. After stitching, the sector area is also filled grey.
- Relative mode: the user can mark steps to skip ("skip step 4"). After a first scan, they can draw exclusion rectangles on the panorama, stored in panorama angles. Later scans of that device fill these angles grey in every frame before saving, using the previous pose solution plus the thumbnail shift. Where the location is uncertain, the stop is skipped.

**People and vehicle masking.**

- Every captured frame is masked **in memory** before it is written anywhere.
- YOLOX nano via the existing `Detector` gets a new one-shot priority API: `Detector::detect_now(&Bgra, deadline) -> Result<Vec<Detection>>`. It shares the loaded model and does not pass through the overlay gating or `Limits`.
- Classes `Person` and `Vehicle`, score ≥ 0.25 (lower than the alert threshold on purpose: false positives only cost some grey pixels).
- The model runs on the full frame and on 2×2 tiles with 10% overlap, so small distant people are caught at the 416 px input.
- Each box is padded by 15% and filled solid mid-grey (`#808080`) in the full-resolution frame. This cannot be undone.
- Boxes are stored in the manifest (`masks`) so the stitcher skips features there. The original pixels are never kept.

**Fail-closed.** If the model cannot load, inference errors, or the per-frame deadline (3 s) passes, the scan aborts with "privacy masking unavailable". Unmasked frames are never saved.

**Storage.**

- `DataDir::scans()` returns `<DataDir>\scans`, and each scan lives in `<DataDir>\scans\<id>\`.
- `id = YYYYMMDD-HHMMSS-<4 random base32 chars>`. It contains no device serial, IP or name.
- Contents:
  - `scan.json`: manifest v1 (below).
  - `frames/00.jpg … 13.jpg`: masked frames, q 90.
  - `panorama.jpg` and `panorama_preview.jpg`.
  - `live_check.jpg`: a masked live picture, in the scan folder root, only while the return home is being checked (amendment 2026-12-23). It is deleted after every check and is never a scan frame.
- Local only. Nothing is uploaded or synced, and MCP gets no read access to scans.
- No automatic retention. The viewer has a Delete button with confirmation that removes the folder. One exception: when a scan that the 2D map started by itself has completed, the map's own older scan folders of that camera, and only those, are removed (ADR-0078 section 4); older is decided by the `created` times in the manifests; scans from the dialog, and folders whose manifest has no `origin`, are never removed.
- Scans are not added to the snapshot gallery.

**Manifest v1** (`camdeck_pano::manifest::ScanManifest`, `#[serde(deny_unknown_fields)]` off so newer versions add fields):

```json
{
  "version": 1,
  "id": "20261205-101500-K3QZ",
  "device_id": "<config device id>",
  "created": "2026-12-05T10:15:00Z",
  "mode": "preset | absolute | relative",
  "outcome": "done | aborted | failed",
  "abort_reason": null,
  "hfov_prior_deg": 90.0,
  "home_preset": 1,
  "exclusions": { "sectors_deg": [], "pano_rects_deg": [], "skipped_steps": [] },
  "frames": [
    { "index": 0, "file": "frames/00.jpg", "anchor": { "preset": 1 },
      "captured": "...", "settle_ms": 2140, "unstable": false,
      "masks": [ { "x": 0.1, "y": 0.2, "w": 0.05, "h": 0.2, "class": "person" } ],
      "pulse": null, "measured_shift": null }
  ],
  "stitch": { "status": "ok", "focal_px": 812.4, "hfov_deg": 76.5, "width": 6144, "height": 1536,
              "yaw_range_deg": [-150.0, 150.0], "pitch_range_deg": [-30.0, 30.0],
              "poses": [ { "index": 0, "yaw": 0.0, "pitch": 0.0, "roll": 0.0 } ],
              "unregistered": [] },
  "parked": true,
  "origin": "dialog | map"
}
```

`device_id` is the camdeck config id. It is never a vendor serial; if the config id equals a serial for some vendor, a hash is stored instead.

### 7. Alerts during a scan

- `ui/detect_overlay.rs` skips `offer` for the scanning device. After the scan it calls `MotionDetector::reset` for that device and applies a 5 s grace period before alerts resume.
- `Msg::AlarmReceived` for the scanning device during the scan + 30 s still creates the Notification Centre entry, tagged "during scan", but emits no `Effect::ShowToast` and no sound.
- Other cameras are not affected.

### 8. Viewer (egui)

- A new `ui/scan_viewer.rs` window lists scans for the device (newest first, from folder names and manifests) and shows `panorama_preview.jpg` as one texture. Pan is drag, zoom is wheel, from 1× to 4×.
- Overlays, each with a toggle:
  - frame outlines and indices;
  - unregistered frames listed;
  - exclusion rects (editable in relative mode);
  - current camera direction when it can be derived (absolute position, or the last click target).
- Click (or keyboard: arrows move a cursor, Enter points) runs click-to-point (§5). A "Point camera here" confirmation shows on the first click per session.
- Memory: only the preview texture (≤ 4096×1024 RGBA, 16 MB) is resident while the window is open, and it is dropped on close. Full-size `panorama.jpg` is only opened by "Open in folder".
- Entry point: a "Scan panorama…" button in the PTZ panel, shown only for devices that pass the capability check. It opens a dialog with mode, preset ticks or sectors, home preset, row count, and a summary ("12 moves, about 90 s, camera will park at preset 1"). Start is explicit. While scanning, the dialog shows progress, Stop, and a visible "Scanning: manual controls will cancel" banner on the tile.

### 9. Testability without a real camera

`camdeck-pano` with feature `synth` provides:

- `synth::Panorama::generate(seed, width, height)`: a deterministic equirectangular test scene. It has textured noise patches, high-contrast shapes and a horizon gradient, so every region has features, and nothing is periodic, so matching is not ambiguous.
- `synth::render_view(&pano, yaw, pitch, roll, hfov, w, h) -> RgbImage`: a rectilinear crop with bilinear sampling. Optional noise, vignetting, exposure gain and JPEG round-trip.
- `synth::FakePtzCamera`: implements `camdeck_core::traits::Ptz` (and a frame source) over a `Panorama`.
  - Configurable caps: presets / absolute / tap-to-point.
  - Preset table and deg/s per speed, with ± jitter.
  - Settle time and optional end stops.
  - It records every command with a timestamp, so tests can assert budgets, cooldowns and the park move.
  - Its frames can contain synthetic "person" boxes, a known pattern used with a stub detector, to test masking.

The controller tests use `FakePtzCamera` with a fake clock and need neither the network nor the GPU. The stitcher golden tests render views from a synthetic panorama and compare solved poses against ground truth. No real camera images are committed.

## Consequences

- One new crate and one new executable. `scripts/package.ps1`, `scripts/installer.ps1` and `scripts/installer-smoke.ps1` must ship `peeper-stitch.exe` next to `peeper.exe`. The stitcher's dependencies stay out of `peeper.exe`.
- New dependencies `imageproc` (no default features) and `nalgebra`, declared in the workspace `Cargo.toml`. `cargo deny check` must pass. The `rand` duplicate may need a `skip` entry with a reason.
- `camdeck-core` gains two default methods and `PtzPosition`. No vendor bridge changes are required; ONVIF absolute support is an optional later package.
- `state.rs` gains `Msg::Scan`, the four scan effects, the abort check in the `Msg::Ptz` arm and the `ScheduledGotoPreset` filter. These are small, but they touch a hot file, so S1 owns them alone.
- The scan is honest about relative cameras: positions are approximate, and click-to-point uses a locate/correct loop instead of pretending to be precise.
- Privacy masking makes YOLOX a hard dependency for scanning. If the model is missing, scanning is unavailable, while the rest of the app works as before.
- Panoramas of private spaces stay on the machine. Deleting a scan is one click, and nothing else references the files.

## Alternatives considered

- **3D reconstruction (SfM/MVS).** Rejected: a PTZ has no baseline, so depth cannot be recovered. That is the conclusion of `docs/research/3d-scan.md`.
- **OpenCV stitching (`opencv` crate).** Best quality, but it needs native DLLs, a C++ toolchain and LLVM bindings, and it grows the installer by more than 100 MB. Rejected for the Windows build and pure-Rust policy.
- **In-process stitching.** Simpler, but peak memory for 14 full-size frames plus an 8K canvas is about 300–500 MB, against a 125 MB target, and a panic or hang would take the UI down. Rejected.
- **Cloud tap-to-point only.** Only EZVIZ has it, and it cannot plan a sweep. Kept as one click-to-point strategy only.
- **Device or cloud snapshots as capture source.** They can be cloud captures with extra latency and may be throttled. Rejected in favour of local decoded frames.
- **Routing scan moves through `Msg::Ptz`.** That would make abort detection impossible to tell apart from the scan's own moves, and it would wake the scheduler hold logic incorrectly. Rejected in favour of dedicated effects.
- **Blur instead of solid fill for masking.** Blur can sometimes be reversed, and partial blur leaks silhouettes. Rejected; the fill is solid.
- **Persisted move ledger.** Not worth the complexity. A restart already costs more time than the budget protects, and the map keeps its own scan record per camera.

## Implementation notes (2026-12-10)

Built: the pure `camdeck-pano` crate and the `peeper-stitch` helper (sections 1, 4, 5 and 9). Not
built yet: the scan controller, effects, viewer, privacy masking and the Build map hook, which come
in the app lane.

What exists:

- `manifest`: `scan.json` v1 as serde types. The version is read first, so a future shape reports
  `UnsupportedVersion`. Unknown fields are ignored. `FramePose` gained `confidence`.
- `geom`: `Pose`, `FrameGeometry`, `frame_to_angles` / `angles_to_frame` (frame position in
  `Ptz::point` coordinates), `Equirect` with `equirect_to_angles` / `angles_to_equirect` (a yaw
  range such as `-170..190` wraps through 180), and `thumb_shift` (brute-force NCC, section 3c).
- `protocol`: `Request` / `Reply` JSON lines with `"v":1`. Commands `stitch`, `locate`, `quit`;
  replies `progress`, `result`, `located`. Failures carry a stable `FailReason`.
- `stitch` (feature): FAST9 corners and BRIEF-256 on the registration picture, ratio-test and
  cross-checked matching, `camdeck_geo::ransac` with `Homography::from_points`, focal from the
  homography, a maximum spanning tree for initial rotations, Levenberg-Marquardt bundle
  adjustment, wave correction, equirectangular rendering with gain compensation and feathering.
- `peeper-stitch`: reads JSON lines on stdin, job timeout (60 s) and idle exit (30 s), both
  settable for tests. It resolves every path inside the scan folder it is given (no absolute
  paths, `..` or links out) and writes outputs through a temporary file and a rename.
- `synth` (feature): `Panorama`, `render_view` (noise, vignette, gain) and `FakePtzCamera`
  (open loop, speed error, jitter, end stops, presets, optional tap-to-point, command log, simulated
  time).

Deviations from the text above, and why:

1. **No new dependencies.** `imageproc` and `nalgebra` are not used. FAST, BRIEF, blur, the
   cylindrical warp, a 3x3 eigen solver and the small linear solver are written in the crate
   (about 600 lines), and the bundle adjustment uses numerical derivatives and a dense solve over at
   most 14 x 3 + 1 parameters. This keeps `cargo deny` and the build unchanged. `image` (already in
   the lock) is the only picture crate; `camdeck-geo` supplies RANSAC and the homography.
2. **Features are matched on a cylindrical warp** of the registration picture. A pan is then a
   plain shift, so BRIEF descriptors stay similar between neighbours. Positions are mapped back to
   flat coordinates before RANSAC, so the homography and the rest are unchanged.
3. **Blending is feathering by distance to the frame edge**, with gain compensation, as the ADR
   says; the output is a plain `Equirect` over the covered yaw and pitch only.
4. **Focal length is bounded** to 0.75 to 1.33 times its first estimate in the bundle adjustment.
   Residuals scale with focal length, so an unbounded fit can lower the error by shrinking it.
5. **Refusing to guess.** A scan fails with `ChainBroken` when the matched frames fall into two or
   more groups of two or more frames, or when the solved poses leave more than 1.5 times the inlier
   threshold of RMS error or more than 5% of matches off by over twice the threshold. A frame that
   matches nothing is listed as `unregistered` and the rest is stitched, as the ADR says.
6. `locate` places the new picture from its best-supported single pair (the pair with most
   inliers), not from a joint fit.
7. The helper takes JSON lines on stdin instead of the command line sketched in section 4
   (`stitch --scan <dir>`), as the ADR-0064 helper rules ask for a versioned JSON-lines protocol.
8. Frames larger than 1024 px wide are registered at 1024 and rendered at full size, as planned.
   The panorama is limited to 8192 x 4096; the preview to 4096 wide.

Accuracy targets, checked by `tests/stitch_synth.rs` on a 60 degree, 640 x 360 synthetic camera
with noise 2, vignette 0.15 and JPEG q90 frames, six frames at about 30 degrees apart:

| Case | Target (worst frame) | Measured |
|---|---|---|
| Clean sweep, yaw against true step from frame 0 | 0.75 degrees | 0.34 degrees |
| 25% speed error and 10% jitter (open loop) | 1.5 degrees | 1.23 degrees |
| Pitch against the level horizon | 1.0 degrees | below the target |
| `locate` of a new picture | 1.5 degrees | within the target |
| Frames that do not overlap | typed `ChainBroken`, no output | as targeted |

Packaging: `scripts/package.ps1` builds `peeper-stitch` on its own (so its image code never reaches
`peeper.exe`), `scripts/installer.ps1` stages it next to `peeper.exe`, and `installer-smoke.ps1`
checks it. The WiX file takes everything in the stage folder, so it needed no change.

Left for the app lane: `Ptz::absolute_move` and `position`, `PtzPosition` use, the scan controller
and effects, privacy masking, the viewer, the click-to-point correction loop, the process launch
(job object, below-normal priority) and the Build map hook.

### App side (2026-12-10)

Built: the scan controller, effects and runner (section 2), position planning (section 3, modes
3a and 3c), privacy masking (section 6), the stitch launch (section 4), alerts during a scan
(section 7) and the scan dialog, running banner and Stop (the dialog part of section 8). Every
test drives `camdeck_pano::synth::FakePtzCamera` with a fake clock; no real camera was moved.

Where it lives: `state/scan/` (pure reducer: `plan`, `budget`, `controller`, `route`, `sweep`,
`alerts`, `reduce`), `composition/scan/` (moves, frame grab, masking and save, the stitch helper,
the store), `ui/ptz/scan*.rs` (entry, banner, dialog) and the strings in `i18n/scan.rs`.

Deviations from the text above, and why:

1. **No absolute moves yet.** `Ptz::absolute_move` and `position` are not added, so mode 3b (the
   absolute grid) is not offered. A step that needs one is refused without moving. Mode 3c (timed
   relative pulses) covers cameras with fewer than two saved positions, with `skip_steps` and one
   or two rows.
2. **A move is done when the camera acknowledges it**, then the settle time and the stability
   probe run. Moves may go through the cloud twin of a camera when that is how it moves today.
3. **The budget is constants** (`budget.rs`): 15 moves per scan, 40 per camera per hour, 5 minutes
   per scan, 3 s cool-down, 2 s settle. Running out ends the scan with `budget_cut` and parks.
4. **Approval is per session** (dialog starts only since 2026-12-23). `Approve` is only sent by the dialog's button and lasts until the
   app closes; `Start` without it is refused (`NotApproved`). `Start` is also refused while the
   camera records an event, while Eco mode is on, while the tile is not live, and when the camera
   fails `can_scan` (the capabilities the plan was made with, and the presets the app holds for
   it). No MCP tool or agent can approve or start a scan. Gap: ADR-0064 also forbids a start
   while a story involving the camera is active; that check is not built yet.
5. **Stream:** the scan asks for the main stream and gives back the tile's own choice at the
   end (main when the tile had none); a stream change chosen during the scan is held until it
   ends.
6. **Parking:** a removed camera still gets a park attempt; on shutdown the app waits up to 2 s
   for the park. A move or park the camera does not answer within 20 s counts as failed. A stop
   while a frame is written keeps that frame, then parks. A park that returns an error still
   ends the scan, but the dialog warns that the camera may not be back at home and the manifest
   records `"parked": false` (absent when no park answer was waited for; see the amendment of
   2026-12-23 for what `true` now means).
7. **Privacy:** a separate one-shot CPU detector masks people and vehicles before the frame is
   written (the model loads lazily, once per scan). The deadline is checked between frames. Mask
   edges are rounded outward. The manifest holds a hash of the camera id (SHA-256, first 8 bytes,
   hex), never the id. A folder whose scan never finished reads as interrupted.
8. **Stitch launch:** `peeper-stitch` runs through `camdeck_bridge::host::job::spawn_helper` (Job
   Object, 1024 MB cap, one process, below-normal priority) with JSON lines on its pipes, a 60 s
   limit, stderr discarded, and is killed after its result. A reply in another protocol version is
   a failure. The app reads the manifest's `stitch` section back. A missing helper says "the
   stitching tool is not installed".
9. **Alerts:** a scanned camera's alarms are filed tagged "during scan" with no toast or sound,
   for the scan and a short quiet time after. Peeper's own detection skips frames while the camera
   travels and never stops a scan. A camera alarm the sweep cannot cause (person, vehicle, pet,
   face, PIR, baby cry, doorbell, door contact, emergency, smoke, gas, water leak) stops it; the
   abort list in section 2 did not name detector events.
10. **UI:** the entry sits in the Presets popup (dimmed with a hint while another camera scans),
    the dialog closes itself if the camera loses PTZ, steps to skip are typed as a list, and the
    banner sits at the top middle of the tile as a polite live region, shown even with the PTZ
    chrome hidden.
11. **Takeover:** only commands that move the camera abort a scan: moves, stop, point and preset
    goto on any camera, and saving or deleting a preset of the scanned camera. Renaming a preset
    leaves it running. A pulse sends its stop even after the scan was stopped or aborted, and each
    camera call has its own 20 s limit, so a hung move cannot use up the stop's time. Aborting and
    taking the controls are two decisions: a command on the scanned camera skips the park, but only
    one that moves it (a move, point or preset goto, also when retried) takes the controls, and only
    then does the last pulse leave out its stop, so it does not cut into the user's move (the user
    wins). A preset save or delete aborts and skips the park, yet the pulse still sends its stop. On
    shutdown everything must end within 2 s. A pulse still running leaves its stop out, and its
    task is cancelled first, so a move it has not sent yet cannot land after the stop. The stop has
    priority and goes next with its own 1 s limit, then the park is best effort in the time left. A
    move request already on the wire cannot be recalled; the stop after it cuts it short, and the
    move's own device-side timeout (1 s longer than the pulse) ends any move whose stop is left out
    or lost.
12. **Eco mode:** turning Eco on stops a running scan (`EcoPaused`), since Eco stops the stream
    while the window is away. With the start refused while Eco is on, the scanned tile is never
    idled by Eco during a scan.

Left for later work: the panorama viewer (section 8 apart from the dialog), click-to-point
(section 5) with its correction loop, `Ptz::absolute_move` / `position` and mode 3b, and MCP scan
tools (none exist; any must stay read-only).

## Sources

- `docs/research/3d-scan.md`
- M. Brown, D. Lowe, "Automatic Panoramic Image Stitching using Invariant Features", IJCV 2007 (bundle adjustment, wave correction, gain compensation).
- R. Szeliski, H.-Y. Shum, "Creating full view panoramic image mosaics and environment maps", SIGGRAPH 1997 (focal from homography).
- R. Hartley, A. Zisserman, *Multiple View Geometry*, ch. 4 (normalised DLT).
- crates.io: `imageproc` 0.27.0 (MIT), `nalgebra` 0.35 (Apache-2.0), checked 2026-12-05.
- Code: `camdeck-core/src/traits.rs`, `camdeck-core/src/caps.rs`, `camdeck-app/src/state.rs` (`Msg::Ptz`, `Effect::ScheduledGotoPreset`), `camdeck-app/src/composition/mod.rs`, `camdeck-app/src/ui/pad.rs`, `camdeck-app/src/mcp.rs`, `camdeck-media/src/runner.rs`, `camdeck-app/src/detect/`, `camdeck-config/src/paths.rs`.

## Amendment 2026-12-13: picture source for the map (ADR-0078)

[ADR-0078](0078-2d-map-automatic-calibration.md) owner decision 2 adds one picture source for map calibration only. It applies from ADR-0078 slice S5, which ships it.

- Scan capture keeps the local-frame rule above: locally decoded frames only, never a device or cloud snapshot.
- The map may also read a notification picture that the toast path has already saved on this PC, once, when it is saved, with the camera known at alarm time. The map never fetches a picture from a vendor or cloud, never indexes the cache and never deletes a cached file.
- From such a picture the map keeps per-camera numbers only (yaw samples, picture counts, brightness per day-part). It stores no pixels and no thumbnails. People and vehicles are masked before registration.
- The details are in ADR-0078 section 9.

## Amendment 2026-12-23: the 2D map may start a scan (ADR-0078)

The owner decided that PTZ cameras scan by themselves while the map is built. [ADR-0078](0078-2d-map-automatic-calibration.md) section 4 holds the rules: when a camera is due, the scan record, and what happens after a crash.

- Requirement 1 now names two start places. The map's start skips the session approval and nothing else.
- Budgets, cooldown, settle time, aborts, manual takeover, park, alert quieting and masking are unchanged.
- No agent or MCP tool can start a scan.

## Amendment 2026-12-23: a picture confirms the park

A camera's answer to the park command is not proof that it arrived. After a scan is stitched, the app compares one live picture with the panorama (ADR-0078 section 4).

- `parked` in `scan.json` means: `true` = a picture showed the camera at its home position; `false` = the park command failed, or a picture showed the camera elsewhere; absent = not proven. An answer alone no longer writes `true`. The dialog says "may not be back at home" for `false`, and "could not be checked" when the camera answered but nothing proved it. A scan the user stopped, or whose camera was moved during the check, stays as it ended; the check then gives "not proven".
- The picture is masked in memory before it is written, with the masker of section 6. If masking is not available, nothing is written and the check gives "not proven". It is saved as `live_check.jpg` in the scan folder root (the helper only reads files inside it) and deleted after the check, also after a failure, a time limit or a cancel. It is not a frame: it is not in `frames/`, not in the manifest, not counted by retention and not read by the stitcher. A file left by a crash is ignored for the same reasons and replaced by the next check.
- The check takes the picture from the stream the scan already holds, sends no PTZ command and opens no second camera session. It uses a picture only when the stream is seen to move on; a stalled stream gives "not proven".
