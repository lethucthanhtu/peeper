# ADR-0073: 3D site map

- Status: Proposed
- Date: 2026-12-10
- Builds on: ADR-0005 (decode and render), ADR-0046 (panorama helper), ADR-0064 (spatial map), ADR-0068 (owner-set camera headings), ADR-0069 (all cameras on the map), ADR-0070 (one map screen), ADR-0071 (owner site facts; reserved)
- Research: [3D scan](../research/3d-scan.md), [map depth models](../research/map-depth-model.md)
- Design: [3D site map design](../superpowers/specs/2026-12-10-3d-site-map-design.md)
- Plan: [3D site map plan](../superpowers/plans/2026-12-10-3d-site-map.md)

## Context

The Map screen now has a metric 2D site model in `SiteFile`. Camera poses include height and tilt estimates, and PTZ panoramas widen horizontal coverage. They do not provide translation baseline or reliable PTZ telemetry. A PTZ rotation alone cannot recover depth. Dense reconstruction also has substantial runtime, memory, hardware and licensing costs.

The owner asked for plans for a 3D feature. ADR-0064 makes 3D a research spike, and keeps heavy model work out of the app. ADR-0005 sets the app's private working-set cap at 125 MB with two live streams and rejects `wgpu`. The existing model research found no depth candidate whose code, weights and training-data terms all pass the O1 rule.

## Decision

1. **Phase 1 means an honest 2.5D site view, not a reconstructed mesh.** Reuse the current 2D ground layout. Show camera lens heights and tilt with vertical camera markers and view wedges. Permit owner-entered, approximate ground relief and simple wall/building extrusions only when their footprints and heights are supplied or supported by measured evidence. Show blind volumes as uncertain translucent volumes derived from the existing blind areas and occluder geometry. Do not claim metric accuracy unsupported by the input.
2. **Dense geometry is later research.** Textured meshes, point clouds and Gaussian splats are not part of phase 1 or the Map screen contract. A later offline spike may compare them using synthetic data and, only after separate owner approval, an approved real-camera trial.
3. **Keep the always-on app light.** Phase 1 geometry and projection are pure Rust data/math with no model and no `wgpu`. The existing egui/glow Map screen may draw a low-detail isometric 2.5D projection using CPU-side geometry and ordinary egui painting. It must add no always-on graphics process and must preserve the 125 MB measured cap. Any depth inference or dense reconstruction is an explicit opt-in, out-of-process helper, following ADR-0046's versioned JSON-lines, timeout, cancellation, resource-limit, and no-camera/no-network rules. A helper failure leaves the 2D map intact.
4. **Extend `SiteFile` additively.** Keep its current site coordinate frame: metres, +x east, +y north, z up; origin camera at (0,0), with +y along its home yaw. Add an optional, default-empty 3D section for sparse ground-height samples, owner-supplied extruded solids, and confidence/provenance. Missing section means a valid legacy 2D file. Preserve unknown fields, tolerate older files, and never silently replace owner geometry during rebuild. Version or read-only behavior changes only if an additive field cannot satisfy these invariants.
5. **Use existing evidence first.** Inputs can include existing masked stills and PTZ panorama products, camera height/tilt/pose estimates, people detections with a bounded population-height prior, and one-tap owner facts such as mounting height, wall/corner placement, and building height. PTZ panoramas add coverage but not stereo depth. People heights can help scale and tilt; they do not establish detailed surfaces. Owner facts must carry explicit owner provenance and uncertainty.
6. **No model is approved today.** O1 requires permissive code, weight, and training-data terms; an Apache/MIT weight label does not waive dataset restrictions. DAv2 Metric-Outdoor Small and MoGe-2 ViT-S are excluded by the currently documented training-data chain. They are research references only, not allowed downloads. Runtime, memory and speed values are not benchmarks.

| Candidate | Licence status | Size and CPU status | Source |
|---|---|---|---|
| Depth Anything V2 Metric-Outdoor Small | Verified: code and weight labels are Apache-2.0; excluded because fine-tuning uses Virtual KITTI 2, CC BY-NC-SA 3.0 | About 99 MB fp32 ONNX community export; tract compatibility, RAM and latency to verify; estimated CPU cost only | [Model repository](https://github.com/DepthAnything/Depth-Anything-V2), [VKITTI 2 terms](https://europe.naverlabs.com/research/computer-vision/proxy-virtual-worlds-vkitti-2/), [export](https://huggingface.co/77ukhtar/depth-anything-v2-metric-onnx) |
| MoGe-2 ViT-S | Verified: MIT code and model-card label; excluded because its data list includes academic-use-only datasets, including Waymo non-commercial terms | About 141 MB fp32 ONNX; dynamic shapes, post-processing, tract compatibility, RAM and latency to verify | [MoGe](https://github.com/microsoft/MoGe), [ONNX export](https://github.com/microsoft/MoGe/blob/main/docs/onnx.md), [Waymo terms](https://waymo.com/open/terms/) |
| VGGT-1B-Commercial | Verified: the commercial checkpoint has a custom licence, not MIT/Apache; gated checkpoint. The original checkpoint is non-commercial. Not eligible under O1 | Exact artifact size, tract fit, peak RAM and CPU cost to verify; no benchmark run | [VGGT licence and checkpoint notice](https://github.com/facebookresearch/vggt) |
| MASt3R | Verified: code is CC BY-NC-SA 4.0 and the checkpoint notice carries restrictive training-data terms; excluded by O1 and ADR-0064 | Large transformer; exact artifact size and CPU cost not benchmarked for this project | [MASt3R licence](https://github.com/naver/mast3r), [checkpoint notice](https://github.com/naver/mast3r/blob/main/CHECKPOINTS_NOTICE) |
| A future candidate with permissive full data chain | To verify: no candidate approved; verify code, exact weights, every training-data source and redistribution rights before download or use | Size, tract operators, peak RAM and latency all to verify; proposed download ceiling 400 MB, helper peak RAM ceiling 1.5 GB | [O1 model audit](../research/map-depth-model.md) |

No model weights are to be downloaded until the complete licence audit passes and the owner approves O1. No inference is to be added to the app process.

8. **Owner facts follow ADR-0071.** Mount height and a wall/corner fact are proposed one-tap inputs, using ADR-0071's owner-fact shape and provenance once that reserved lane lands. This ADR does not redefine its question flow.
9. **Privacy stays local.** No stills, depth maps, point clouds, site geometry or splats are uploaded or synced. Apply ADR-0046 section 6 masking before any image is persisted or sent to a helper. Derived geometry is local data, removable with the site map. Do not commit real site imagery or identifying camera data.

## Consequences

- Phase 1 can show useful camera heights, tilt and owner-known structures without pretending that sparse PTZ stills are dense 3D reconstruction.
- Existing 2D files remain readable and useful. New 3D values are optional and are stored in the same site frame.
- The 2D map remains the fallback and source of truth for existing coverage and blind spots.
- P2 inference is blocked until a model passes the licence audit and measured helper limits. If none passes, that phase is skipped.
- The proposed 400 MB model and 1.5 GB helper limits apply only to an opt-in child process, not to the 125 MB desktop cap.
- No real-camera trial, capture, PTZ move, model download or product-code change is approved by this ADR.

## Alternatives considered

- **Full mesh or Gaussian splats in phase 1.** Rejected: sparse, possibly non-overlapping views and moving outdoor scenes do not support reliable dense geometry; model licensing and hardware costs are unresolved.
- **Run inference inside `camdeck.exe`.** Rejected: conflicts with the 125 MB cap and risks the always-on viewer. `wgpu` remains prohibited by ADR-0005.
- **Use each PTZ position as a stereo baseline.** Rejected: rotation around nearly the same optical centre provides panorama coverage, not triangulated depth.
- **Replace the current 2D site file.** Rejected: it would break old files and conflate measured ground geometry with uncertain height/volume data.
- **Ship DAv2 or MoGe based only on a permissive model-card label.** Rejected: the O1 rule also covers the training-data terms.
