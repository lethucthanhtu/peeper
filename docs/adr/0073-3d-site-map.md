# ADR-0073: 3D site map

- Status: Proposed; not continued since 2026-12-24, see the last amendment of [ADR-0078](0078-2d-map-automatic-calibration.md)
- Date: 2026-12-10
- Builds on: ADR-0005 (decode and render), ADR-0046 (panorama helper), ADR-0064 (spatial map), ADR-0068 (owner-set camera headings), ADR-0069 (all cameras on the map), ADR-0070 (one map screen), ADR-0071 (wall and corner placement)
- Research: [3D scan](../research/3d-scan.md), [map depth models](../research/map-depth-model.md)
- Design: [3D site map design](../superpowers/specs/2026-12-10-3d-site-map-design.md)
- Plan: [3D site map plan](../superpowers/plans/2026-12-10-3d-site-map.md)

## Context

The Map screen now has a metric 2D site model in `SiteFile`. Camera poses include height and tilt estimates, and PTZ panoramas widen horizontal coverage. They do not provide translation baseline or reliable PTZ telemetry. A PTZ rotation alone cannot recover depth. Dense reconstruction also has substantial runtime, memory, hardware and licensing costs.

The owner asked for plans for a 3D feature. ADR-0064 makes 3D a research spike, and keeps heavy model work out of the app. ADR-0005 sets the app's private working-set cap at 125 MB with two live streams and rejects `wgpu`. The existing model research found no depth candidate whose code, weights and training-data terms all pass the O1 rule.

## Owner answers (2026-12-10)

- Phase 1 includes camera heights and tilt, plus automatically detected walls and buildings as 2.5D blocks. Owner entry is a fallback and override, never a requirement.
- The isometric 2.5D view belongs inside the existing Map screen.
- Detect mounting height, wall/corner and building height automatically where evidence allows. Ask one question at a time only when confidence is low, following the one-question pattern in ADR-0068.
- Skip P2 depth inference unless a model passes O1. Keep its licence gate in the plan.
- Heavy first-build work is acceptable within the proposed limits below; later updates must be light. All numeric limits below are proposed and must be measured.
- P3 dense reconstruction remains last and optional; the owner will decide whether to run it.

## Decision

1. **Phase 1 automatically drafts an honest 2.5D site view.** Reuse the current 2D ground layout. Show camera lens heights and tilt with vertical markers and view wedges; detect wall/building footprints and height bounds where evidence permits and draw them as simple blocks. Use owner facts from ADR-0071 as evidence and constraints. Owner input remains a fallback and an override, not a prerequisite. Show blind volumes as uncertain regions derived from known occluders and existing blind areas. Do not claim detail or metric accuracy unsupported by evidence.
2. **Find structures without requiring a depth model.** Fuse repeated people-track cut-offs at candidate occlusion edges, ground-mask boundaries, ADR-0071 wall/corner cues, and vertical or structural edges in PTZ panoramas. Use partial body cut-offs against grounded people to bound an occluder's height; a whole track ending at a frame edge is not an occlusion cue. Match cues across distinct cameras or views only when pose evidence supports it. A track ending alone is ambiguous and cannot prove a wall. PTZ panorama rotation widens angular coverage but supplies no translation baseline. Infer building height only as a range supported by calibrated person/ground geometry or multiple-view constraints; otherwise leave it unknown and ask one skippable question at a time. Tag every value with source, confidence and uncertainty.
3. **Dense geometry stays later research.** Textured meshes, point clouds and Gaussian splats are not part of phase 1 or the Map screen contract. A later offline spike is optional and owner-decided.
4. **Keep the always-on app light.** Geometry, projection and the isometric Map view use pure Rust and egui/glow. No model or `wgpu` is added to `camdeck.exe`; the view stays inside the 125 MB measured cap. The optional heavy first build uses a new `peeper-stitch` subcommand via `spawn_helper`, never a new binary. It follows ADR-0046's versioned JSON-lines, cancellation, resource-limit and no-camera/no-network rules. Helper failure leaves the 2D map intact.
5. **Extend `SiteFile` additively.** Keep its current site frame: metres, +x east, +y north, z up; origin camera at (0,0), with +y along its home yaw. Add optional 3D data for ground-height samples and detected or owner-edited extruded structures, with source, confidence and uncertainty. Missing data means a valid legacy 2D file. Preserve unknown fields, tolerate older files, and never silently replace owner facts. Version or read-only behavior changes only if additive fields cannot satisfy these invariants.
6. **Fuse existing local evidence first.** Inputs include masked stills, saved PTZ panoramas, camera pose and height/tilt estimates, RAM-only person detections/tracks, ground-mask edges, and ADR-0071 wall/corner cues. Existing PTZ scans keep their own explicit approval and ADR-0046 budgets. Owner facts override automatic values and remain optional; when confidence is low, ask one question at a time and allow skip.
7. **Skip depth inference unless O1 passes.** O1 requires permissive code, exact weight and training-data terms. DAv2 Metric-Outdoor Small, MoGe-2 ViT-S, VGGT and MASt3R do not currently pass. Keep a licence audit task, but do not download or run any model unless a future candidate passes and the owner approves it. If approved, depth inference is part of the first full 2.5D build only; incremental updates do not run a model.

No model weights are to be downloaded until the complete licence audit passes and the owner approves O1. No inference is to be added to the app process.

| Candidate | Licence status | Size and CPU status | Source |
|---|---|---|---|
| Depth Anything V2 Metric-Outdoor Small | Verified: code and weight labels are Apache-2.0; excluded because fine-tuning uses Virtual KITTI 2, CC BY-NC-SA 3.0 | About 99 MB fp32 ONNX community export; tract compatibility, RAM and latency to verify; estimated CPU cost only | [Model repository](https://github.com/DepthAnything/Depth-Anything-V2), [VKITTI 2 terms](https://europe.naverlabs.com/research/computer-vision/proxy-virtual-worlds-vkitti-2/), [export](https://huggingface.co/77ukhtar/depth-anything-v2-metric-onnx) |
| MoGe-2 ViT-S | Verified: MIT code and model-card label; excluded because its data list includes academic-use-only datasets, including Waymo non-commercial terms | About 141 MB fp32 ONNX; dynamic shapes, post-processing, tract compatibility, RAM and latency to verify | [MoGe](https://github.com/microsoft/MoGe), [ONNX export](https://github.com/microsoft/MoGe/blob/main/docs/onnx.md), [Waymo terms](https://waymo.com/open/terms/) |
| VGGT-1B-Commercial | Verified: the commercial checkpoint has a custom licence, not MIT/Apache; gated checkpoint. The original checkpoint is non-commercial. Not eligible under O1 | Exact artifact size, tract fit, peak RAM and CPU cost to verify; no benchmark run | [VGGT licence and checkpoint notice](https://github.com/facebookresearch/vggt) |
| MASt3R | Verified: code is CC BY-NC-SA 4.0 and the checkpoint notice carries restrictive training-data terms; excluded by O1 and ADR-0064 | Large transformer; exact artifact size and CPU cost not benchmarked for this project | [MASt3R licence](https://github.com/naver/mast3r), [checkpoint notice](https://github.com/naver/mast3r/blob/main/CHECKPOINTS_NOTICE) |
| A future candidate with permissive full data chain | To verify: no candidate approved; verify code, exact weights, every training-data source and redistribution rights before download or use | Size, tract operators, peak RAM and latency all to verify; proposed download ceiling 400 MB, helper peak RAM ceiling 1.5 GB | [O1 model audit](../research/map-depth-model.md) |

## Proposed budgets (to be measured)

These are owner-approved planning targets, not current implementation behavior or measured results.

| Stage | Proposed limit |
|---|---|
| First build | Target completion within 30 minutes; hard stop at 60 minutes, retaining only atomically checkpointed partial results. Use an out-of-process `peeper-stitch` subcommand through `camdeck_bridge::host::job::spawn_helper`, one process, Job Object memory cap 2048 MB, below-normal priority, at most 4 worker threads, CPU only. |
| Low-resource first build | Require at least 4 logical CPUs, 8 GB physical RAM and 3 GB free disk. Below a minimum, explain why and leave the 2D map plus owner facts available. With 4-7 logical CPUs, use at most 2 threads and half working resolution. Defer heavy work on battery until AC power. |
| Incremental update | Trigger on pose invalidation, an owner fact edit, or at least 50 new height samples for a camera and no more than once an hour. Recompute only affected cameras, in-process on one below-normal thread, at most 250 ms per camera and 16 MB temporary memory. A moved PTZ view needs a separately owner-approved resweep under ADR-0046; stitching remains within its existing 60 s limit. |
| Sleep and resume | Kill an active helper on suspend; keep atomic per-stage checkpoints and offer resume on next start/resume. Add a suspend notification: current `single_instance.rs` and `app.rs` handle resume, but not suspend. |
| Progress | Emit stage, fraction and estimated remaining seconds as JSON lines at 1-2 Hz; show progress on the Map screen. |
| Steady-state map | Geometry and projection use at most 4 MB inside the app's 125 MB cap. Cached projection paints 500 shapes / 20,000 vertices in p95 at most 2 ms CPU per frame, with zero idle repaints. The 2.5D view has no hardware minimum. |
| Evaluation | On a synthetic 8-camera yard (4 PTZ), CPU-time/wall-time ratio at most 4.2; scaled-down CI budget run. Performance test with build active: private working set below 125 MB, first frame below 1 s, frame drops no more than baseline +1 percentage point. |

The current `spawn_helper` in `src/camdeck-bridge/src/host/job.rs` already creates a one-process, kill-on-close Job Object with a caller-selected memory cap and below-normal priority. `ChildHandle::peak_memory_bytes` reports the Job's `PeakProcessMemoryUsed` (added with P0.4). The existing panorama wrapper in `src/camdeck-app/src/composition/scan/stitch.rs` uses a 1024 MB cap and 60 s timeout, so the new command needs its own limit and long-job protocol. The live app's GPU decode remains independent; reconstruction itself does not use the GPU.

Implementation notes (P0.4/P0.5, 2026-12-11):

- The subcommand is `peeper-stitch build3d`. It speaks its own versioned protocol (`camdeck_pano::protocol::build3d`, `v` 1), not the stitch protocol: one request line, progress lines with `stage`, `fraction` and `eta_s`, and one result line. A request or result with another `v` is rejected before anything else is read. Progress is throttled to at most 2 Hz; there is no heartbeat line, because the app's 60-minute limit, not an idle timer, bounds the job. The helper's own limit is 55 minutes (`protocol::build3d::JOB_TIMEOUT`, checked at compile time against the app's), so a slow build normally ends with the helper's typed timeout reply rather than a kill. The request's `site` and `work` must be non-empty absolute paths, or the helper answers with a protocol error. A progress line that cannot be written stops the build.
- The helper writes only inside its work folder: one checkpoint file per finished stage (atomic, keyed by a fingerprint of its input plus the working resolution and the stage's version, so a rerun with the same input, resolution and algorithm skips it, and a half-resolution checkpoint is never reused for a full build) and `result.json` once every stage has finished. The app checks the result and installs it over `site.json` with an atomic write, and only if the 2D file has not changed since the build started. Until the estimator (P0.3) exists, the pipeline is a single pass-through stage.
- Atomic writes in the helper use a random `create_new` temporary name beside the target (the pattern of `camdeck_config::atomic::write_atomic`, copied because `camdeck-pano` stays free of the config crate) and remove it on failure, so two writers or a kill never clobber each other's temporary file.
- The hardware gate (`camdeck_app::build3d::gate`) counts gigabytes as 10^9 bytes, because Windows reports a PC sold with 8 GB as a little under 8 GiB. The probe reads installed memory (`GetPhysicallyInstalledSystemMemory`) and falls back to the memory Windows can use, which leaves out firmware and shared-GPU reservations. It defers for battery only when a system battery is present and mains power is off, so desktops and VMs are never held back.
- The runner reports the helper's peak memory with every outcome, failures and timeouts included, since it is the clue after an out-of-memory end.
- Clean-up decision: after a successful install the app deletes the work folder (checkpoints and `result.json`); after a failure, timeout or kill it keeps them so the next run can resume. Implemented with the wiring task, together with the single-flight runner.

8. **Privacy stays local.** No stills, depth maps, point clouds, site geometry or splats are uploaded or synced. Apply ADR-0046 section 6 masking before any image is persisted or sent to a helper. Appearance and track evidence stays in RAM under ADR-0064. Derived geometry is local data. Do not commit real site imagery or identifying camera data.

## Consequences

- Phase 1 attempts automatic camera and structure estimates, with one-question-at-a-time owner fallback and override; unsupported geometry remains unknown rather than fabricated.
- Existing 2D files remain readable and useful. New 3D values are optional and are stored in the same site frame.
- The 2D map remains the fallback and source of truth for existing coverage and blind spots.
- P2 depth inference is skipped unless a future model passes the licence audit and measured helper gates; any approved inference runs only in the first full build, never incrementally.
- The first build may be heavy only within the proposed out-of-process budget; later updates and the view must stay light.
- No real-camera trial, capture, PTZ move or model download is approved by this ADR.

## Alternatives considered

- **Full mesh or Gaussian splats in phase 1.** Rejected: sparse, possibly non-overlapping views and moving outdoor scenes do not support reliable dense geometry; model licensing and hardware costs are unresolved.
- **Run inference inside `camdeck.exe`.** Rejected: conflicts with the 125 MB cap and risks the always-on viewer. `wgpu` remains prohibited by ADR-0005.
- **Use each PTZ position as a stereo baseline.** Rejected: rotation around nearly the same optical centre provides panorama coverage, not triangulated depth.
- **Replace the current 2D site file.** Rejected: it would break old files and conflate measured ground geometry with uncertain height/volume data.
- **Ship DAv2 or MoGe based only on a permissive model-card label.** Rejected: the O1 rule also covers the training-data terms.
