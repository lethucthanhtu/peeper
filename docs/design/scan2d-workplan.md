# 2D PTZ panorama scan: work plan

Design: [ADR-0046](../adr/0046-ptz-panorama-scan.md). Tests: [scan2d-test-plan.md](scan2d-test-plan.md).

The work is split into packages that can run in parallel lanes once S0 has landed. Each package owns its files exclusively. If a package needs a change in a file owned by another package, it asks that package's owner and does not edit the file itself.

## Dependency graph

```
S0 foundation ─┬─► S1 capture controller + fake PTZ ─┬─► S4 viewer + click-to-point ─► S5 UI entry/settings/i18n/packaging
               ├─► S2 stitcher + peeper-stitch ──────┤
               └─► S3 privacy masking ───────────────┘ (S1 calls S3's API; S1 can stub it until S3 lands)
S6 ONVIF absolute (optional) ── needs S0 only
```

| Package | Depends on | Can run in parallel with |
|---|---|---|
| S0 Foundation | nothing | none (lands first, small) |
| S1 Capture controller + FakePtzCamera | S0. S3 is needed only for the final wiring; use a stub masker until then | S2, S3, S6 |
| S2 Stitcher + `peeper-stitch` | S0 | S1, S3, S6 |
| S3 Privacy masking | S0 | S1, S2, S6 |
| S4 Viewer + click-to-point | S0, S1 (effects/messages), S2 (`locate`, manifest `stitch` section) | S6 |
| S5 UI entry, settings, i18n, packaging | S1, S2 (binary name), S4 | none |
| S6 ONVIF AbsoluteMove/GetStatus (optional) | S0 | S1–S5 |

## S0: Foundation

Goal: shared types and maths that every other package builds on, with no behaviour change in the app.

Owned files:

- `src/camdeck-pano/Cargo.toml`, `src/camdeck-pano/src/lib.rs`
- `src/camdeck-pano/src/manifest.rs`: `ScanManifest` v1, `FrameRecord`, `Anchor`, `MaskRect`, `StitchResult`, `Exclusions`. Atomic `save`/`load`.
- `src/camdeck-pano/src/geom.rs`:
  - `equirect_to_angles`, `angles_to_equirect`
  - `angles_to_frame`, `frame_to_angles` (rectilinear, given yaw/pitch/roll/focal)
  - `hfov_to_focal`
  - `thumb_shift` (NCC on 160×90 grey)
- `src/camdeck-pano/src/synth/mod.rs`, `synth/panorama.rs`, `synth/render.rs` (feature `synth`): procedural panorama and rectilinear renderer. `FakePtzCamera` comes in S1.
- Workspace `Cargo.toml`: member `src/camdeck-pano`, and workspace dependency entries for `camdeck-pano`, `imageproc` (no default features) and `nalgebra`. Only S0 edits the workspace manifest. The entries for S2's crates are added here so S2 does not touch it.
- `deny.toml`: only if `cargo deny check` flags the new crates. Each `skip` entry needs a reason comment.
- `src/camdeck-core/src/traits.rs`: `Ptz::absolute_move(PtzPosition)` and `Ptz::position()`, both defaulting to `Err(NotSupported)`.
- `src/camdeck-core/src/ptz.rs` (or wherever `PtzVelocity` lives): `PtzPosition { pan, tilt, zoom }`, normalised to −1..1 / 0..1.
- `src/camdeck-config/src/paths.rs`: `DataDir::scans()`.

Acceptance:

- `cargo build --workspace` and `cargo test -p camdeck-pano --features synth` pass.
- `cargo deny check` passes.
- Manifest round-trip and unknown-field tolerance tests pass.
- `geom` round-trip property tests pass: angles → pixel → angles within 1e-6 rad.
- `thumb_shift` recovers a known synthetic shift within 1 px at thumbnail scale.
- `DataDir::scans()` unit test passes.
- No `camdeck-app` changes.

## S1: Capture controller + FakePtzCamera

Goal: a safe, deterministic scan loop, proven entirely against the fake camera.

Owned files:

- `src/camdeck-app/src/scan/mod.rs`:
  - `ScanController` state machine
  - `ScanEvent`, `ScanAction`, `AbortReason`
- `src/camdeck-app/src/scan/budget.rs`: `ScanBudget` constants and `MoveLedger` (rolling 60 min, 40 moves).
- `src/camdeck-app/src/scan/plan.rs`: preset, absolute-grid and relative-sweep planners, with sweep adaptation driven by `thumb_shift`.
- `src/camdeck-app/src/composition/scan.rs`: runs `ScanMove`, `ScanPark`, `ScanCapture` (`frame_jpeg_after`) and `ScanStitch` (process spawn with job object, `CREATE_NO_WINDOW`, below-normal priority, 60 s timeout, JSON-line progress parsing).
- `src/camdeck-pano/src/synth/fake_ptz.rs`: `FakePtzCamera`, which implements `Ptz` and a frame source and records commands.
- Edits in shared files. S1 is the only package allowed to make these during the project:
  - `src/camdeck-app/src/state.rs`:
    - `Msg::Scan`, the four `Effect::Scan*` variants and a `scan` field on `AppState`;
    - the abort check at the top of the `Msg::Ptz` arm;
    - dropping `ScheduledGotoPreset` for the scanning device;
    - `note_manual` on start and on each move;
    - the alarm toast mute for the scanning device + 30 s (§7 of the ADR).
  - `src/camdeck-app/src/composition/mod.rs`: dispatch to `composition/scan.rs`, plus abort on device removal, stream loss, eco pause and shutdown.
  - `src/camdeck-media/src/runner.rs`: `TileHandle::frame_jpeg_after(Instant)` and the main-stream switch helper, if no existing API covers it.
  - `src/camdeck-app/src/ui/detect_overlay.rs`: skip the scanning device, then `MotionDetector::reset` and a 5 s grace.
  - `src/camdeck-app/src/lib.rs` or `main.rs`: `mod scan;`.
- Uses S3's `privacy::mask_frame` through a trait `FrameMasker`. Until S3 lands, the test stub is a masker that returns no boxes and the production stub fails closed.

Acceptance:

- All S1 tests in the test plan pass (`cargo test -p camdeck-app scan::` and `tests/scan_controller.rs`).
- A scripted fake scan never exceeds 15 moves including park, never exceeds 40 app-wide in 60 min, and never breaks the 3 s cooldown or 2 s settle.
- It ends with exactly one park to home on Done, on Aborted, and on each abort source (except a user move on the same camera, where the park is skipped).
- Injecting `Msg::Ptz` from simulated UI, gamepad and MCP paths each aborts within one `update` call.
- `ScheduledGotoPreset` is dropped for the scanning device.
- No real device code path changes behaviour when no scan is active (existing `state.rs` tests unchanged and passing).
- `cargo clippy -D warnings` is clean.

## S2: Stitcher + `peeper-stitch`

Goal: turn a scan folder into a panorama and solved poses, out of process, with golden tests on synthetic data.

Owned files:

- `src/camdeck-pano/src/stitch/mod.rs`, `features.rs` (FAST + BRIEF + grid bucketing + mask exclusion), `matching.rs`, `ransac.rs` (normalised DLT), `focal.rs`, `bundle.rs` (LM rotation BA, Huber), `wave.rs`, `warp.rs` (equirect), `blend.rs` (gain + feather), `locate.rs`.
- `src/camdeck-pano/src/bin/peeper-stitch.rs`: `stitch` and `locate` subcommands, JSON-line output, exit codes.
- `src/camdeck-pano/tests/stitch_golden.rs`, `src/camdeck-pano/tests/cli.rs`.
- `src/camdeck-pano/benches/stitch.rs` (optional, `cargo bench` only).
- `[features]` and `[[bin]]` sections of `src/camdeck-pano/Cargo.toml`. S0 creates the file; S2 owns these sections afterwards.

Acceptance:

- Golden tests pass:
  - a 12-view synthetic 1-row scan recovers yaw within 0.5°, pitch within 0.5°, roll within 0.3° and focal within 2%;
  - mean reprojection error is below 1.0 px at 1024 px;
  - the output panorama matches the ground-truth panorama with PSNR ≥ 24 dB over the covered region.
- Disconnected frames are reported as `unregistered` and do not crash.
- Mask rectangles produce no features inside them.
- `locate` finds a held-out synthetic view within 1°.
- Performance (release, i5-13600K): 14 frames at 1920×1080 stitch in ≤ 15 s wall time, and peak RSS is ≤ 512 MB (measured by the CLI test via `GetProcessMemoryInfo`, reported, and gated only in the perf job).
- `cargo deny check` is clean, and `peeper.exe` does not link `imageproc` or `nalgebra` (`cargo tree -p camdeck-app -e normal` check).

## S3: Privacy masking

Goal: a fail-closed masker that blanks people and vehicles before any frame reaches disk.

Owned files:

- `src/camdeck-app/src/scan/privacy.rs`:
  - `FrameMasker` trait and `YoloxMasker`;
  - full frame + 2×2 tiles with 10% overlap, class filter `Person | Vehicle`, score ≥ 0.25, 15% padding, merge, solid `#808080` fill in place;
  - exclusion-rect fill from manifest angles;
  - a 3 s deadline.
- `src/camdeck-app/src/detect/worker.rs`: add `Detector::detect_now(&Bgra, deadline)`, a one-shot priority job that shares the loaded session and bypasses `Limits` and the overlay gate. Only this addition; the existing behaviour is unchanged.
- `src/camdeck-app/src/detect/mod.rs`: re-export only.
- Test fixtures generator in `src/camdeck-app/src/scan/privacy.rs` (`#[cfg(test)]`). These are synthetic frames with stub detections; no images are committed.

Acceptance:

- With a stub detector, boxes are padded, clipped and filled, and the pixels inside are exactly `#808080` afterwards.
- Tiling maps detections back to full-frame coordinates correctly, including in overlap zones (merged without double padding).
- Model missing, inference error or deadline exceeded each return `Err` and never return the unmasked image.
- Existing `detect::` tests remain green.
- With the real `yolox_nano.onnx` (if present on the machine; the test is `#[ignore]` otherwise), one 1920×1080 frame with five tiles is masked in ≤ 1.5 s on CPU.

## S4: Viewer + click-to-point

Goal: browse scans, view the panorama, and point the camera by clicking.

Owned files:

- `src/camdeck-app/src/ui/scan_viewer.rs`: the scan list, texture load (preview only), pan/zoom, overlays, keyboard cursor, delete with confirmation, and exclusion-rect editing for relative mode.
- `src/camdeck-app/src/scan/pointing.rs`:
  - strategy selection (absolute fit, tap-to-point + anchor, pulses + anchor, preset-only);
  - the correction loop with `locate`, at most 2 iterations;
  - cancellation on any `Msg::Ptz`;
  - one in flight per device and a 3 s cooldown.
- A new `PtzCmd::GotoAngles { scan_id, yaw, pitch }` variant. S4 sends the patch to S1's owner, or adds it after S1 has merged; it must not edit `state.rs` while S1 is open. It goes through the existing `Msg::Ptz` arm so `note_manual` and the abort logic apply.

Acceptance:

- A unit test of each pointing strategy against `FakePtzCamera` (via S1's fake) reaches within 3° of the clicked target on the synthetic panorama (absolute: 1°) in at most 3 moves.
- Another `Msg::Ptz` during a correction loop cancels it.
- The viewer loads only the preview, and the texture is freed on close (unit check on the texture handle).
- Delete removes only `<DataDir>\scans\<id>` (path traversal guard: the id must match `^\d{8}-\d{6}-[A-Z2-7]{4}$`).
- A UI smoke test with egui_kittest (as in `tests/ui_smoke.rs`) renders the viewer with a synthetic scan folder.

## S5: UI entry, settings, i18n, packaging

Goal: make the feature reachable, explained, translated and shipped.

Owned files:

- `src/camdeck-app/src/ui/scan_dialog.rs`: the start dialog (mode, preset ticks, sectors, home preset, rows, move/time summary, explicit Start), the progress view, Stop, and the tile banner text.
- `src/camdeck-app/src/ui/ptz.rs`: only the "Scan panorama…" button, shown when the capability check passes.
- `src/camdeck-config/src/…`: per-device `scan` settings (home preset, hfov prior, exclusion sectors, pano rects, rows). This includes a config schema version bump if the project uses one.
- `src/camdeck-app/src/i18n/en.rs`, `vi.rs`, `mod.rs`: all scan strings in English and Vietnamese.
- `scripts/package.ps1`, `scripts/installer.ps1`, `scripts/installer-smoke.ps1`: ship `peeper-stitch.exe` and check that it is present and runs with `--version`.
- `docs/` user help page for scanning, plus a `CHANGELOG` entry.

Acceptance:

- The button is hidden for devices without presets, and shown with mode options matching the caps.
- The dialog summary matches the planner's output.
- Start is the only trigger, with no keyboard shortcut that starts a scan without the dialog.
- Every new i18n key exists in `en` and `vi` (existing i18n completeness test).
- The UI smoke test drives the dialog → fake scan → viewer.
- `scripts/installer-smoke.ps1` passes with the new exe.
- Settings round-trip through config load/save.

## S6 (optional): ONVIF absolute positioning

Goal: enable plan mode (b) and precise click-to-point for ONVIF cameras that support it.

Owned files:

- `src/camdeck-lan/src/onvif/ptz.rs`: `AbsoluteMove` and `GetStatus` (position read-back), and the PTZ configuration space lookup for range normalisation.
- The `Ptz` impl for the ONVIF device: override `absolute_move` and `position`, and set `PtzCaps::absolute` when the profile advertises absolute spaces.
- `tests/onvif_ptz.rs`: extend with SOAP fixtures for the new calls.

Acceptance:

- SOAP request bodies match fixtures.
- Responses parse for at least two vendor fixture variants.
- Caps are only set when the profile has an absolute pan/tilt space.
- No real camera is contacted in tests.

## Merge order and lane rules

1. S0 merges first.
2. S1, S2, S3 and S6 run in parallel lanes.
3. S1 merges before S4.
4. S4 merges before S5.

Each lane commits with `feat(scan): …` / `test(scan): …`, rebases only via the coordinator, and runs `cargo fmt`, `cargo clippy --workspace -D warnings`, `cargo test --workspace` and `cargo deny check` before handing back.
