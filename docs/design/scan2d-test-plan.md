# 2D PTZ panorama scan: test plan

Design: [ADR-0046](../adr/0046-ptz-panorama-scan.md). Packages: [scan2d-workplan.md](scan2d-workplan.md).

Principles:

- No real camera is moved and no vendor cloud is called in any test.
- No real camera images are committed. All image fixtures are **generated at test time** from seeded procedural scenes (`camdeck-pano` feature `synth`).
- Every randomised test uses a fixed seed printed on failure.
- Time is injected: the controller and pointing logic take a clock, so tests run in milliseconds and assert exact timings.

## Synthetic fixtures

| Fixture | Generator | Used by |
|---|---|---|
| `Panorama::generate(seed, 8192, 2048)` | Equirectangular scene covering 360° × 90°. It has value-noise texture, about 200 random high-contrast polygons, a horizon gradient, and a sparse "landmarks" layer so low-texture areas still have corners. | S0, S1, S2, S4 |
| `Panorama::low_texture(seed)` | 80% flat colour with few features | S2 failure-path tests |
| `render_view(pano, yaw, pitch, roll, hfov, 1920, 1080)` | Rectilinear crop with bilinear sampling. Options: Gaussian noise σ, vignetting, exposure gain, JPEG q 85 round-trip. | S1, S2, S4 |
| `synthetic_scan_dir(tmp, seed, poses, opts)` | Writes a complete scan folder (`scan.json` + `frames/NN.jpg`) into a `tempfile` directory, with ground-truth poses kept in memory | S2, S4 |
| `FakePtzCamera` | Over a `Panorama`, with configurable caps, presets (pose table), deg/s per speed with ±5% jitter, end stops, settle delay and failure injection (error on move *n*). It records `(t, command)`. | S1, S4 |
| `StubDetector` | Returns scripted `Detection`s per call, or errors, or times out | S1, S3 |
| `person_patch(frame, rect)` | Paints a known RGB pattern so tests can assert it is gone after masking | S3 |

Generated frames live only in temp directories. Gallery snapshots for the viewer smoke test are produced by the same generators.

## S0: Foundation

Unit (`camdeck-pano`):

- `manifest`:
  - round-trip of a full v1 manifest;
  - unknown fields ignored;
  - missing optional sections (`stitch`) load as `None`;
  - atomic save leaves no partial file when the write fails (simulated by a read-only target dir);
  - `id` format validator accepts and rejects the expected cases.
- `geom`:
  - property tests (`proptest` if already in the lock file, else a seeded loop of 10k samples): `angles → equirect → angles` and `angles → frame → angles` within 1e-6 rad;
  - frame centre maps to the pose direction;
  - `hfov_to_focal(90°, 1920) = 960 px`.
- `thumb_shift`:
  - a known integer and sub-pixel shift on a synthetic thumbnail is recovered within 1 px;
  - a flat image returns `None`/low confidence;
  - a shift beyond the search window returns low confidence.
- `synth`:
  - the same seed gives byte-identical output;
  - `render_view` at yaw 0 equals the central crop of the equirect within interpolation tolerance.

Unit (`camdeck-config`): `DataDir::scans()` is `root/scans`.

Unit (`camdeck-core`): default `absolute_move` and `position` return `NotSupported`.

## S1: Capture controller

Unit (`camdeck-app::scan`, fake clock):

- **Budgets:**
  - a plan of 20 presets is capped to 14 stops + park;
  - the ledger refuses a scan start when fewer than 4 moves are left in the 60-minute window;
  - the ledger window slides (at t+60 min old moves expire);
  - the 41st app-wide move is never emitted.
- **Timing:**
  - between every `MoveDone` and the next `ScanMove`, at least 3000 ms pass;
  - between `MoveDone` and the frame used for capture, at least 2000 ms pass;
  - an unstable thumbnail extends the wait by up to 2000 ms, then the frame is flagged `unstable`.
- **Deadline:** the scan aborts at 300 s, and the park is still emitted after the deadline.
- **Abort matrix** (table-driven): each `AbortReason` from a mid-scan state (Moving, Settling, Capturing, Masking) leads to exactly one `ScanPark` and then `Aborted`, with saved frames kept and the manifest `outcome = aborted`. The reasons:
  - `Msg::Ptz` Move, Stop, Goto, Point, SavePreset and DeletePreset, on the same and on another device;
  - user Stop;
  - device removed;
  - stream lost for more than 10 s;
  - eco pause;
  - shutdown;
  - deadline;
  - two move errors;
  - masker error.

  Exception: a `Msg::Ptz` *move* on the scanning device skips the park, and the user's command is still emitted as `Effect::Ptz`.
- **Sources:**
  - `Msg::Ptz` built the way `ui/pad.rs` builds it aborts;
  - `Msg::Ptz` built the way `mcp::plan` builds it for `PtzMove`/`PtzGoto` aborts (calls the real `plan` function);
  - a scheduler `ScheduledGotoPreset` for the scanning device is dropped, while for another device it passes.
- **Scheduler hold:** `note_manual` is called at start; after the scan ends, the scheduler stays held for `MANUAL_HOLD_SECS`.
- **Single scan:** a second Start while one is running is refused.
- **Planner:**
  - preset mode keeps only ticked presets;
  - absolute grid with hfov 90° over 360° gives 7 stops at 35% overlap;
  - with exclusion sector [90°, 180°], no stop's frame overlaps the sector;
  - two rows are serpentine;
  - a too-small overlap crops the range instead.
- **Relative sweep (FakePtzCamera with 30°/s ± 5%):**
  - the adaptive pulse converges to 60–70% shift by the third pulse;
  - an end stop is detected after two near-zero shifts;
  - 360° closure is detected on a wrap-around fake;
  - every pulse is recorded in the manifest.
- **Alerts:** `Msg::AlarmReceived` for the scanning device during the scan + 30 s produces no `ShowToast` but does produce the notification entry; another device still toasts.

Integration (`tests/scan_controller.rs`, `FakePtzCamera` behind the real `composition/scan.rs` executor with a fake tile frame source):

- **Full preset scan:** 6 presets → 6 masked frames on disk + manifest + park. The command log shows the order, cooldowns and a final `goto_preset(home)`.
- **Abort mid-scan via a gamepad-shaped `Msg::Ptz`:** the camera ends at home (or under user control), the manifest says `aborted`, and there are no stray files outside `<tmp>\scans\<id>`.
- **Masker failure:** no frame file exists for the failed frame, and the scan aborts with `privacy masking unavailable`.
- **Stitch spawn:** with a stub `peeper-stitch` (test-built binary that echoes scripted JSON lines), progress messages reach the state, a timeout kills it, and the job object kills it when the parent drops.

## S2: Stitcher

Unit (`camdeck-pano::stitch`):

- **RANSAC/DLT:**
  - a known homography plus 30% outliers is recovered (corner reprojection < 0.5 px);
  - degenerate collinear points are rejected;
  - the same seed gives the same result.
- **Features:**
  - corners are spread across the grid buckets (each non-empty bucket ≤ cap);
  - zero features inside mask rects and the 16 px border.
- **Matching:** the ratio test and cross-check remove all ambiguous matches on a repeated-pattern patch.
- **Focal:** from synthetic rotations with f = 960, the estimate is within 2%; with no valid pairs it falls back to the prior.
- **Bundle adjustment:** from perturbed initial poses (±3°) the error converges below 0.2°, and the Huber loss tolerates 10% bad matches.
- **Wave correction:** a scan rendered with a 5° global roll comes out level within 0.3°.
- **Blend:** gain compensation equalises frames rendered with ±20% exposure (mean difference in overlap < 3%), and feathering leaves no seam step above a threshold.

Golden (`src/camdeck-pano/tests/stitch_golden.rs`, all generated):

| Case | Setup | Pass criteria |
|---|---|---|
| G1 one row | 12 views, hfov 90°, yaw step 30°, noise σ=2, JPEG q85 | yaw/pitch ≤ 0.5°, roll ≤ 0.3°, focal ≤ 2%, reprojection < 1 px, PSNR ≥ 24 dB vs ground truth over the covered area |
| G2 two rows | 14 views, ±15° pitch | same thresholds |
| G3 preset order shuffled | G1 frames in random order | same result as G1 within 0.1° |
| G4 island | G1 + 2 views from an unrelated seed | 2 frames `unregistered`, the rest pass G1 thresholds |
| G5 low texture | `low_texture` scene | fails cleanly with `reason = "too few matches"`, exit code 2, no panic |
| G6 exposure | G1 with ±20% per-frame gain | PSNR ≥ 22 dB |
| G7 masks | G1 with grey boxes over 10% of each frame | still registers; no features in boxes |
| G8 locate | build from G1, locate a held-out view at yaw 47° | within 1° |

"Golden" means compared against the analytic ground truth from the generator, not a stored PNG, so no image files are committed. A debug env var `PANO_DUMP=<dir>` writes the outputs for manual inspection; it is never set in CI.

CLI (`src/camdeck-pano/tests/cli.rs`):

- `stitch` emits valid JSON lines and ends with a `result` line;
- the exit code is 0 on success and 2 on a stitch failure;
- `scan.json` is updated atomically (the old manifest stays intact if killed mid-write, simulated);
- `locate` output parses;
- bad arguments produce a usage message on stderr with exit code 64.

## S3: Privacy masking

Unit (`camdeck-app::scan::privacy`, `StubDetector`):

- The box is padded 15%, clipped to the frame and filled exactly `#808080`. The `person_patch` pattern is fully gone (every pixel equals the fill).
- Class filter: `Animal` and `Motion` are untouched; `Person` and `Vehicle` are filled.
- Threshold: a score of 0.24 is not filled and 0.25 is filled.
- Tiling: a detection reported in tile (1, 1) maps to the right full-frame rectangle. Duplicate detections from overlapping tiles are merged.
- Exclusion rects (angles → frame via pose) are filled.
- Model missing, inference error and deadline exceeded each return `Err`; the input buffer is not written anywhere (checked with a temp dir that must stay empty).
- Masks are recorded in the returned metadata for the manifest.

Ignored-by-default integration (`#[ignore]`, run manually where `models\yolox_nano.onnx` exists): a synthetic frame with a rendered person silhouette is processed end to end, and timing is reported against the 1.5 s budget.

## S4: Viewer + click-to-point

Unit (`camdeck-app::scan::pointing`, `FakePtzCamera` + synthetic scan):

- **Absolute:**
  - the linear fit from 7 frames recovers the commanded mapping;
  - a click lands within 1° in one move;
  - a residual above 2° flags "approximate".
- **Tap-to-point:**
  - anchor selection picks the nearest frame centre;
  - normalised `(x, y)` inside the frame is correct;
  - with a 3° fake bias, the correction loop converges within 3° in at most 2 extra moves.
- **Pulses (no tap):** deg/s fitted from manifest pulses; the target is reached within 3° in at most 3 moves.
- **Preset-only:** goes to the nearest preset, and the UI result says "nearest preset".
- **Cancellation:** a second click cancels the first loop; a `Msg::Ptz` from the pad cancels it; the cooldown of 3 s between pointing moves is respected.
- `note_manual` is called for pointing moves, and pointing moves do not touch the scan move ledger.

UI (egui_kittest, in `tests/ui_smoke.rs` style):

- The viewer renders a synthetic scan folder.
- Scroll zoom is clamped to 1×–4×.
- A click emits the expected `Msg::Ptz(.., GotoAngles{..})` after the first-time confirmation.
- Keyboard cursor + Enter emits the same message.
- Delete shows the confirmation and removes only the scan folder; a folder name failing the id regex is not deleted.

## S5: UI entry, settings, i18n, packaging

- The button is visible only when caps allow it (table test over the cap combinations).
- The dialog summary (moves, time) equals the planner output for the same inputs.
- Start is required: opening and closing the dialog without Start emits no `Effect::Scan*`.
- i18n: every `scan.*` key exists in `en` and `vi` (the existing completeness test covers it).
- Settings round-trip through config save/load; old configs without `scan` load with defaults.
- `scripts/installer-smoke.ps1`: `peeper-stitch.exe` is present and `peeper-stitch --version` exits 0.
- End-to-end UI smoke: dialog → Start on a fake device → progress → stub stitch result → viewer opens.

## S6: ONVIF absolute (optional)

- `AbsoluteMove` and `GetStatus` SOAP bodies match fixtures.
- Two vendor response variants parse.
- Range normalisation uses the configuration space limits.
- Caps are set only when the absolute space is advertised.
- No network in tests (existing mock transport).

## Performance budget

Measured on the reference machine (i5-13600K, 32 GB, no CUDA), release build.

| Item | Budget | How measured | Gate |
|---|---|---|---|
| One scan stop (move + settle + capture + mask + save) | ≤ 7.5 s at 1080p | controller timestamps in the manifest, fake camera with real masker (`#[ignore]`) | reported |
| Total scan of 14 stops | ≤ 120 s; hard limit 300 s | same | deadline is a unit test, typical time reported |
| YOLOX masking per frame (full + 4 tiles) | ≤ 1.5 s CPU; ≤ 0.6 s DirectML | S3 ignored test | reported |
| `thumb_shift` | ≤ 5 ms | unit bench | soft assert ≤ 20 ms in debug |
| Stitch, 14 × 1080p frames | ≤ 15 s wall | `cargo bench -p camdeck-pano` / CLI test with `--release` | perf job |
| `peeper-stitch` peak RSS | ≤ 512 MB | `GetProcessMemoryInfo` from the CLI test | perf job |
| `locate` one frame | ≤ 2 s | CLI test | perf job |
| Peeper in-app extra memory during scan | ≤ 20 MB (one 1080p BGRA frame + JPEG buffer) | existing memory probe, before/after | reported |
| Viewer resident texture | ≤ 16 MB (4096×1024 RGBA), freed on close | unit check + memory probe | unit test for freeing |
| UI frame time while scanning or stitching | no frame > 50 ms caused by scan work (all heavy work off the UI thread or out of process) | existing frame-time probe | reported |

"Perf job" means `cargo test -p camdeck-pano --release -- --ignored perf_`, run before merging S2 and attached to the lane's report. It is not part of the default `cargo test`, so debug-build CI stays fast.

## CI summary

- Default `cargo test --workspace` runs all unit, golden (debug-safe sizes: 960×540 frames, 4096 px panorama), CLI and UI smoke tests. Target time added: < 60 s.
- `--ignored` adds real-model masking and release-size perf tests.
- `cargo deny check` and the `cargo tree` check that `camdeck-app` does not link `imageproc`/`nalgebra` run in every lane hand-off.
