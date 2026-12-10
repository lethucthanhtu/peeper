# 3D site map (design)

- Date: 2026-12-10
- Status: Draft; ADR-0073 is Proposed
- ADR: [ADR-0073](../../adr/0073-3d-site-map.md)
- Builds on: [ADR-0005](../../adr/0005-decode-render-path.md), [ADR-0046](../../adr/0046-ptz-panorama-scan.md), [ADR-0064](../../adr/0064-spatial-map-and-blind-spot-tracking.md), [ADR-0070](../../adr/0070-one-map-screen.md)
- Research: [3D scan](../../research/3d-scan.md), [depth model audit](../../research/map-depth-model.md)
- Owner answers: 2026-12-10 (ADR-0073)

## 1. Intent

Prepare an incremental path from the existing metric 2D site map to a useful, honest 2.5D view. Phase 1 auto-detects camera height and tilt, plus walls and building blocks where evidence supports them. Owner input is only a one-tap fallback or override. Dense photorealistic reconstruction is not promised.

## 2. Goals and non-goals

### Goals

- Preserve the existing site coordinate frame and legacy `SiteFile` behavior.
- Show camera height, tilt, walls and building blocks in an isometric view inside the existing Map screen.
- Auto-detect owner facts where possible; ask one question at a time only when confidence is low.
- Add owner overrides and their uncertainty without overwriting stronger evidence silently.
- Require evidence and measurable synthetic targets before advancing to any inference helper.
- Keep all images and derived geometry local and masked under ADR-0046.

### Non-goals

- No dense mesh, Gaussian splat, photo-textured reconstruction, automatic PTZ exploration, or active next-best-view logic.
- No claim that a rotating PTZ camera provides stereo depth.
- No model download or real-camera capture as part of this design/documentation task.
- No map or image upload, cloud processing, or `wgpu` renderer.

## 3. Terms

- **2.5D:** a ground-plane map with sparse heights, camera frustums, and simple extruded solids. It is not a watertight surface.
- **Blind volume:** an uncertain 3D region inferred from known occluders and existing 2D blind areas; it is not proof of empty or occupied space.
- **Owner fact:** an explicit local edit such as mounting height or a wall corner, tagged with owner source and uncertainty.
- **Dense reconstruction:** a point cloud, surface mesh, or Gaussian splat produced from image sets.

## 4. Phases

| Phase | Deliverable | Inference | View |
|---|---|---|---|
| **P0** | Initial automatic 2.5D build: camera height/tilt, wall and building footprint/height bounds, sparse terrain and uncertain blind volumes; isometric Map view | No depth model; helper uses CPU | Existing Map screen, egui/glow |
| **P1** | Light incremental updates from new height evidence, pose changes and owner edits; one question at a time for uncertain facts | Existing detector, geometry and cues only | Existing Map screen |
| **P2** | Skipped unless a future model passes O1 and the owner approves its bounded helper spike | Candidate model in child process | 2.5D data only; 2D remains available |
| **P3** | Optional offline dense-reconstruction research report and go/no-go evidence; owner decides whether it runs | Spike tools selected by a separate approved plan | No shipped viewer commitment |

## 5. Phase 1 view and data

The view shares the site frame: metres, x east, y north, z up; origin camera at (0,0), +y along its home yaw. The ground grid remains the existing 2D geometry. The isometric projection is a view transform only; it must not change stored coordinates.

Camera markers rise to their estimated lens height and show downward tilt and horizontal coverage. Confidence and source remain visible in accessible labels. Auto-detection seeks structure evidence without a depth model: repeated people tracks cut off at a consistent occlusion edge, ground-mask boundaries, ADR-0071 wall/corner cues, and structural edges across PTZ panoramas. Track endings alone may be missed detections or people leaving the view; require repeated support or corroborating geometry and keep weak cues rough. Panorama rotation supplies edge coverage but no stereo baseline. Estimate wall/building height only as a range supported by calibrated people/ground geometry or multiple-view constraints; otherwise ask one skippable question at a time and permit an owner override. A blind volume is visibly uncertain and derived from current blind spots plus known occluders; it must not imply occupancy.

Add an optional `site.json` field, defaulting to absent/empty, for sparse terrain samples and detected or owner-edited structure geometry. Use the existing file's unknown-field tolerance, additive serde defaults, and atomic write path. Each value stores source and uncertainty. Rebuild preserves owner overrides and drops stale camera-derived values only under a documented invalidation rule. Existing files open unchanged as 2D maps.

## 6. Evidence and model gate

Allowed inputs are masked stills, saved panorama products, existing `CameraPose` estimates, person bounding boxes with a bounded height prior, and explicit owner facts. Images from one PTZ camera can widen coverage but cannot create a translation baseline.

ADR-0064 O1 applies to implementation code, exact weights, and every training-data source. The current audit excludes DAv2 Metric-Outdoor Small, MoGe-2 ViT-S, VGGT and MASt3R. Do not download them. P2 is skipped unless a future candidate passes an itemized licence audit and the owner approves it. Only then may a fixed-shape ONNX tract spike run. If approved, inference is limited to the first full 2.5D build; incremental updates never run a model. A candidate download ceiling of 400 MB and helper peak memory ceiling of 1.5 GB remain proposed measurement gates, not benchmark results.

## 7. First build and incremental budgets

All figures in this section are proposed and unmeasured. The first build may use heavier CPU work; later work and the visible map must stay light.

| Mode | Proposed limits |
|---|---|
| First build | `peeper-stitch` subcommand through `spawn_helper`; target at most 30 min, hard stop at 60 min with atomic partial checkpoints; Job Object cap 2048 MB; one process, below-normal priority, at most 4 CPU threads, no reconstruction GPU. Progress JSON lines at 1-2 Hz. |
| Minimum hardware | At least 4 logical CPUs, 8 GB RAM and 3 GB free disk; explain and retain 2D plus owner facts below minimum. At 4-7 logical CPUs use at most 2 threads and half working resolution. Defer the heavy job on battery until AC. No hardware minimum for the 2.5D view. |
| Incremental | Pose invalidation, owner fact edit, or at least 50 new person-height samples per camera, throttled to once an hour; only affected cameras; one below-normal thread; at most 250 ms per camera and 16 MB temporary memory. |
| Isometric view | At most 4 MB in the app; cached projection for 500 shapes / 20,000 vertices at p95 at most 2 ms CPU/frame; zero idle repaints. Keep within the existing 125 MB app cap. |

PTZ resweeps are still explicit owner actions under ADR-0046's budgets. The existing `peeper-stitch` panorama stitch remains subject to its current 60 s limit; the first-build subcommand has a separate limit. On suspend, kill the helper and retain completed atomic checkpoints for resume on next start/resume. The app currently handles resume but not suspend, so a power-event hook is required.

## 8. Privacy and safety

All processing and storage stay local. Apply ADR-0046 section 6 masking before writing or passing images to a helper. The helper has no camera access or network dependency, runs only on explicit user request, uses a versioned protocol, and is terminated on timeout or cancellation. A model failure never blocks the 2D map. Real-camera trials, including read-only image capture, need separate owner approval. No PTZ movement is included in P0-P3.

## 9. Evaluation

Use deterministic synthetic yards with known camera poses, ground relief, walls/buildings of varied footprint and height, occluded people, ground masks and panorama edge cues. Do not add real images or identifiers. P0 targets: legacy/new file round-trips; exact camera projection error under 1 px; wall-footprint intersection-over-union at least 0.75; median building-height error at most 20% when observable; at least 90% detection recall with at most 10% false-positive structure rate on scenes with no structure cue; and uncertainty correctly widens when views disagree. P1 targets: usable person-height estimates within 10% in at least 90% of observations; `map_eval --budget` on an 8-camera / 4-PTZ yard completes within proposed budgets with CPU-time/wall-time at most 4.2; `map_eval --incremental` confirms only changed cameras are recomputed within 250 ms each using at most 16 MB temporary allocations. Report peak Job memory from `QueryInformationJobObject` (including `PeakProcessMemoryUsed`) in helper results and enforce it in budget evaluation. Add an active-build `tests/perf.rs` scenario: app private working set below 125 MB, first frame below 1 s, dropped frames no more than baseline +1 percentage point. Measure release egui paint p95 at most 2 ms and extend `zero_idle_repaints` to the isometric view. Cancel, timeout, suspend/resume and checkpoint recovery all have tests. Scaled-down CI checks deterministic metrics; owner-class hardware measures the full 8-camera budget. P2 metrics are only applicable if its O1 gate opens. These targets are proposed, not current results.

## 10. Open decisions

See the numbered [Owner questions](../plans/2026-12-10-3d-site-map.md#owner-questions) in the plan. P3 remains optional and needs a separate owner decision.
