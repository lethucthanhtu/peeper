# 3D site map (design)

- Date: 2026-12-10
- Status: Draft; ADR-0073 is Proposed
- ADR: [ADR-0073](../../adr/0073-3d-site-map.md)
- Builds on: [ADR-0005](../../adr/0005-decode-render-path.md), [ADR-0046](../../adr/0046-ptz-panorama-scan.md), [ADR-0064](../../adr/0064-spatial-map-and-blind-spot-tracking.md), [ADR-0070](../../adr/0070-one-map-screen.md)
- Research: [3D scan](../../research/3d-scan.md), [depth model audit](../../research/map-depth-model.md)

## 1. Intent

Prepare an incremental path from the existing metric 2D site map to a useful, honest 2.5D view. The first release is not a photorealistic reconstruction. It makes camera height, tilt, known structures and uncertain blind volumes legible while retaining the existing 2D map as the fallback.

## 2. Goals and non-goals

### Goals

- Preserve the existing site coordinate frame and legacy `SiteFile` behavior.
- Show camera height and tilt in an isometric view without adding a renderer dependency or model to the app.
- Add owner facts and their uncertainty without overwriting measured or previously edited geometry.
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
| **P0** | Optional 3D file data and a basic isometric view from current `SiteFile` poses, heights, tilt and 2D grid | None | Existing Map screen, egui/glow |
| **P1** | Height and tilt refinement using existing person detections and one-tap owner facts | Existing geometry only | Existing Map screen |
| **P2** | Optional helper depth result, only if licence and evaluation gates pass | Candidate model in child process | 2.5D data only; 2D remains available |
| **P3** | Offline dense reconstruction research report and go/no-go evidence | Spike tools selected by a separate approved plan | No shipped viewer commitment |

## 5. Phase 1 view and data

The view shares the site frame: metres, x east, y north, z up; origin camera at (0,0), +y along its home yaw. The ground grid remains the existing 2D geometry. The isometric projection is a view transform only; it must not change stored coordinates.

Camera markers rise to their estimated lens height and show downward tilt and horizontal coverage. Confidence and source remain visible in accessible labels. Owner-entered buildings and walls may be extruded only when a footprint and height exist. Unknown height is not silently set to a plausible default. A blind volume is visibly uncertain and derived from current blind spots plus known occluders; it must not imply occupancy.

Add an optional `site.json` field, defaulting to absent/empty, for sparse terrain samples and owner geometry. Use the existing file's unknown-field tolerance, additive serde defaults, and atomic write path. Each value stores source and uncertainty. Rebuild preserves owner geometry and drops stale camera-derived values only under a documented invalidation rule. Existing files open unchanged as 2D maps.

## 6. Evidence and model gate

Allowed inputs are masked stills, saved panorama products, existing `CameraPose` estimates, person bounding boxes with a bounded height prior, and explicit owner facts. Images from one PTZ camera can widen coverage but cannot create a translation baseline.

ADR-0064 O1 applies to implementation code, exact weights, and every training-data source. The current audit excludes DAv2 Metric-Outdoor Small and MoGe-2 ViT-S. Do not download either. A future candidate must pass an itemized licence audit before a fixed-shape ONNX tract spike. Candidate download is opt-in, at most 400 MB; helper peak private working set is at most 1.5 GB. These ceilings are proposals to test, not measured results. If the full chain cannot be verified or the CPU benchmark fails, P2 is skipped.

## 7. Privacy and safety

All processing and storage stay local. Apply ADR-0046 section 6 masking before writing or passing images to a helper. The helper has no camera access or network dependency, runs only on explicit user request, uses a versioned protocol, and is terminated on timeout or cancellation. A model failure never blocks the 2D map. Real-camera trials, including read-only image capture, need separate owner approval. No PTZ movement is included in P0-P3.

## 8. Evaluation

Use deterministic synthetic yards with known camera poses, ground relief, cuboid walls, and blind volumes. Do not add real images or identifiers. P0 should round-trip old and new site files and achieve camera projection error under 1 px for exact inputs; isometric view bounds and hit-testing must be deterministic. P1 height estimates should stay within 10% for at least 90% of usable synthetic person observations and correctly mark insufficient evidence as rough/unknown. P2 must report depth scale error, invalid-pixel fraction, peak helper RAM and CPU time; proposed go/no-go is median scale error at most 20% on synthetic scenes, invalid fraction under 10%, peak helper RAM under 1.5 GB, and no regression to the 125 MB app cap. These targets are gates to validate or revise before implementation, not claims of current performance.

## 9. Open decisions

See the numbered [Owner questions](../plans/2026-12-10-3d-site-map.md#owner-questions) in the plan. No question blocks writing or testing P0 with synthetic data; licence, model, hardware and real-capture decisions block P2/P3.
