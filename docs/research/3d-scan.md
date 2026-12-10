# Research: Multi-Camera Active 3D Garden Scan

Status: research (2026-12-05). No code changed.

## 1. Problem

A garden has several cameras (some fixed, some PTZ). The owner wants Peeper to combine their views into a 3D map of the scene, detect areas where 3D coverage is missing (holes, occluded corners), and automatically steer PTZ cameras to look at those gaps and capture additional views until the map is complete.

## 2. Current State in This Repo

- **PTZ traits & providers (`src/camdeck-core/src/caps.rs`, `src/camdeck-core/src/traits.rs`, `src/camdeck-lan/src/onvif/ptz.rs`, `src/camdeck-lan/src/onvif/soap.rs`):** `PtzCaps` already reserves `absolute: bool` and `relative: bool`, but the `Ptz` trait only implements `continuous_move`, `stop`, `presets`, `goto_preset`, `set_preset`, `remove_preset`, and `point(x, y)` (cloud tap-to-point). **No `AbsoluteMove`, `RelativeMove`, or `GetStatus` (pan/tilt/zoom telemetry) exist** in `camdeck-core`, `camdeck-lan`, or the bridges (`src/camdeck-bridge-ezviz/src/ptz.rs`, `src/camdeck-bridge-imou/src/ptz.rs`).
- **Snapshot & frame capture (`src/camdeck-media/src/snapshot.rs`, `src/camdeck-media/src/runner.rs`):** Peeper already captures full-resolution JPEGs (ONVIF `GetSnapshotUri` with decoded-frame fallback) and raw decoded BGRA frames.
- **Local ML runtime (`src/camdeck-app/src/detect/model.rs`, `winml.rs`, `sentinel.rs`, `docs/adr/0030-gpu-detection.md`):** Runs ONNX models via `tract-onnx` (CPU) and WinML/DirectML (GPU) with crash-marker protection.
- **PTZ safety primitives (`src/camdeck-app/src/preset_schedule.rs`, `src/camdeck-app/src/mcp.rs`, `src/camdeck-bridge-ezviz/src/ptz.rs`):** Already enforce bounded move durations, `stop_all()` on shutdown, and a manual-move hold in `PresetScheduler` (a manual move keeps that camera where the user put it until its next scheduled transition) whenever the user moves a camera by hand.
- **Resource & crate boundaries (`docs/architecture.md` §2, §4.6, `docs/adr/0005-decode-render-path.md`):** `camdeck.exe` enforces a 125 MB RAM cap and bans `wgpu` inside the desktop app. Any 3D reconstruction engine must run as an **on-demand out-of-process worker/sidecar**, never inside the always-on viewer.

## 3. Core Geometric Reality & PTZ Calibration

Before comparing algorithms, one fundamental constraint shapes everything:
- **Zero-baseline rotation trap:** A PTZ camera panning/tilting in place rotates around (nearly) a single optical center. Two views from the same camera at different pan angles are related by a **2D homography**—they have **zero translation baseline** and yield **no stereo depth triangulation**. Panning one camera builds a 360° panorama, not a 3D map.
- **Where 3D depth actually comes from:**
  1. **Multi-camera baseline:** Overlapping views from **>= 2 spatially separated cameras** triangulate metric 3D structure in the shared overlap region. (With only 2 cameras on opposite walls, overlap may be wide-baseline and tricky for classical feature matchers; 3–6 cameras or a one-time phone walkthrough gives much denser baselines.)
  2. **Monocular / learned geometric priors:** Modern feed-forward models (VGGT, MASt3R, Depth Anything V2) infer plausible 3D depth even in single-camera-only corners, anchored to metric scale by the multi-camera overlap.
- **Calibrating PTZ positions:** Consumer EZVIZ H8c / Imou Cruiser cameras rarely expose reliable ONVIF `AbsoluteMove` or `GetStatus` angles ([ONVIF/HA reports](https://community.home-assistant.io/)), and cheap stepper gears have 1–3° backlash. Open-loop motor timing is **not accurate enough** for 3D projection (1° error at 10 m = 17 cm misalignment).
  - **Viable calibration pipeline:** Estimate per-camera intrinsics once (fixed lens on H8c -> constant focal length + radial distortion), solve camera mounting positions `(x_i, y_i, z_i)` and exact per-frame orientations `R_ij` **visually** via bundle adjustment / feed-forward geometry (COLMAP/GLOMAP or VGGT/MASt3R), and use PTZ presets or coarse pan/tilt steps *only* as rough navigation priors (plus one known real-world distance, e.g., door width or distance between two cameras, to set metric scale).

## 4. Feasible 3D Reconstruction Methods Compared

| Method | Representative Tools | Multi-view / Wide-baseline Handling | Home PC Hardware & Speed (30–60 images) | Output Quality & Coverage | Integration Fit for Peeper |
|---|---|---|---|---|---|
| **1. Classical SfM + MVS** | [COLMAP](https://colmap.github.io/) / GLOMAP + OpenMVS | Struggles on wide baselines, foliage, and low-overlap views; brittle without many views | CPU: 10–30 min; NVIDIA CUDA GPU (6+ GB): 2–5 min | Accurate metric point cloud / mesh where overlap is dense; fails in single-cam zones | External CLI worker; mature, zero training instability |
| **2. 3D Gaussian Splatting (3DGS)** | [Brush (Rust + Burn + wgpu)](https://github.com/ArthurBrussee/brush), Nerfstudio `splatfacto` | Needs initial camera poses + sparse points (from SfM or VGGT); sensitive to moving leaves/shadows | **8–12 GB VRAM** (RTX 3060/4060+ or AMD/Intel via Brush `wgpu`); 2–6 min for ~500k splats; impractical on CPU | Photorealistic novel views, real-time 60 fps viewer; floaters in poorly observed areas | **Brush is pure Rust + wgpu (no CUDA lock-in!)**, runs as a separate binary or WASM viewer |
| **3. Feed-forward 3D Transformers** | [VGGT](https://github.com/facebookresearch/vggt) (2025), [MASt3R](https://github.com/naver/mast3r) / DUSt3R | **Strong on wide baselines & sparse views** (2–100 uncalibrated images); predicts poses + dense 3D points in one pass | **8–16 GB VRAM** (PyTorch/ONNX GPU): **5–30 s**; CPU: very slow (several min, high RAM) | Dense metric-consistent point cloud + camera poses immediately; lower fine detail than 3DGS | Best pose + coarse-geometry front-end; feeds directly into 3DGS or voxel occupancy map |
| **4. Monocular Depth Lifting** | [Depth Anything V2](https://github.com/DepthAnything/Depth-Anything-V2) (ONNX) | Works from a single camera (no overlap needed), but outputs **relative** depth only (scale/shift ambiguity) | **CPU or DirectML/WinML**: 50–300 ms/frame, ~200–500 MB RAM (no heavy GPU required!) | Smooth per-view depth maps; misaligned seams when fused across cameras without pose/scale solver | Fits Peeper's existing `tract-onnx`/WinML stack; good for filling single-camera blind spots, not standalone |

## 5. Active-View Planning Loop (Next-Best-View) & Safety Limits

### Active Loop Architecture
1. **Voxel/Coverage Map:** Project reconstructed 3D points (from VGGT/SfM) into a coarse 3D occupancy grid (e.g., 10–20 cm voxels) inside a user-defined garden bounding box. Classify voxels as `free`, `occupied` (with view count & observation angle diversity), or `unknown`.
2. **Frontier & Gap Detection:** Find `unknown` voxels adjacent to `free` space or `occupied` surfaces seen from `< 2` views / grazing angles.
3. **Candidate View Scoring:** For each PTZ camera `c` at known mounting position `t_c`, sample reachable `(yaw, pitch)` directions (or existing presets + small deltas) outside forbidden exclusion zones. Raycast against the occupancy grid to estimate newly visible frontier voxels, penalized by angular travel distance.
4. **Actuate, Settle, Capture:** Issue a bounded PTZ move (or `goto_preset`), wait **2 s** for mechanical settle and IDR keyframe, grab a full-res snapshot (`camdeck-media::snapshot`), and check visual overlap with previous frames (using lightweight keypoint match / phase correlation to verify the camera actually moved where intended).
5. **Update & Stop:** Re-run incremental pose/point update (e.g., VGGT/MASt3R window or COLMAP image registration). Stop when frontier gain drops below threshold, max moves reached, or user cancels.

### Hard Safety Limits on Camera Movement
- **Explicit user start only:** Never run autonomous scanning in the background or on a schedule in v1.
- **Hard budgets:** Cap moves per camera (e.g., max 15 moves/camera, 40 total), max wall-clock time (5 min), and minimum dwell/cooldown (3 s between moves) to prevent gear/motor overheating.
- **Mandatory user priority:** Hook into `PresetScheduler::note_manual` signal—any manual PTZ input, gamepad move, or MCP PTZ call **immediately aborts** the scan and releases control.
- **Guaranteed park & `stop_all`:** Record starting preset/home before scanning; return cameras to their home preset on completion, cancel, error, or crash recovery.
- **Alert suppression:** Pause local motion detection (`MotionDetector::reset`) and tag scan window in Notification Centre so deliberate camera sweeps do not flood alerts.

## 6. Privacy Considerations

- **Neighbor & street exclusion zones:** A garden PTZ scan can easily pan onto neighbor windows or public roads and freeze them into a permanent 3D asset. Require the user to define **allowed pan/tilt sectors** (or start only from user-approved presets) before any automated sweep.
- **People & license-plate redaction:** Run Peeper's existing local YOLOX detector (`src/camdeck-app/src/detect/yolox.rs`) on every captured scan frame to mask out `Person` and `Vehicle` bounding boxes before reconstruction (which also improves static-scene 3D quality by removing moving objects!).
- **100% local processing & storage:** Never upload frames, point clouds, or splats to any cloud service; store scan outputs under `<DataDir>\scans\<id>` with one-click delete.

## 7. Recommendation: What Is Realistic for v1?

Full real-time autonomous Next-Best-View 3DGS with consumer PTZ cameras is a **research-grade problem** (outdoor foliage motion, wide-baseline sparse cameras, no PTZ encoders, GPU VRAM requirements). For a realistic, useful **v1**, split geometry acquisition from autonomous PTZ steering:

1. **Recommended Engine Stack (out-of-process sidecar):** Use **VGGT / MASt3R** (or COLMAP fallback) to recover poses + dense point cloud from sparse multi-camera views, optionally feeding **[Brush](https://github.com/ArthurBrussee/brush)** (pure Rust + `wgpu`, works on NVIDIA/AMD/Intel) for 3DGS rendering. Keep `camdeck.exe` untouched and under 125 MB.
2. **Realistic v1 Capture:** **Preset-sweep + guided multi-camera capture** (plus optional smartphone photo import to provide dense translation baseline across the garden!). Peeper steps each camera through user-approved presets/sweep stops with safety budgets, masks out people/cars with YOLOX, saves a clean capture bundle, and launches the external reconstructor.
3. **Active Gap-Filling in v2:** Once real garden captures prove that camera positions and overlap reconstruct reliably, add the coarse voxel coverage map and guided "Suggested next view" (human-approved first, then bounded autonomous PTZ NBV).

## 8. Risks

- **Insufficient camera overlap (2 cameras):** With only 2 H8c cameras, parts of the garden visible to only 1 camera have zero stereo baseline; 3D accuracy there relies purely on monocular priors (metric distortion).
- **Outdoor non-rigidity & lighting:** Wind moving leaves/branches and passing clouds break multi-view photometric consistency, causing noisy point clouds and 3DGS "floaters". Best captured on an overcast, calm day within 1–2 minutes.
- **No consumer PTZ feedback:** Without `GetStatus` angles, autonomous NBV cannot command exact `(yaw, pitch)` reliably; open-loop timed moves drift rapidly unless closed with visual servoing.
- **PC GPU requirements:** VGGT/MASt3R and 3DGS realistically need an **8–12 GB VRAM GPU**; a CPU-only mini-PC will be too slow (10–30+ min) for an interactive active loop.
- **External Python/CUDA dependencies:** VGGT/MASt3R currently ship as PyTorch weights (~1–5 GB download on `E:`), whereas Brush is a single Rust binary.

## 9. Open Questions for the Owner

1. **How many cameras** will cover the garden, and do their views **overlap**? (2 cameras with little overlap strongly favors allowing a one-time phone photo walk-through as a scaffold.)
2. **What GPU & VRAM** does the home PC running Peeper have? (Determines whether VGGT/Brush runs in seconds/minutes or needs an offline/remote machine.)
3. **What is the end use of the 3D map?** Visualization/navigation (clicking a spot in the garden to point the nearest camera there—very cool!), measurement, or occlusion planning?
4. Are you comfortable with an **optional companion worker/download** (e.g., Brush binary + ONNX/Python model weights on `E:`) kept strictly outside `peeper.exe`?

## 10. Phased Plan & Effort Estimate

| Phase | Scope | Effort |
|---|---|---|
| **P0: Feasibility Spike (Owner Garden)** | Capture 15–30 synchronized/preset snapshots from real cameras (+ optional phone views) manually; test COLMAP vs VGGT + Brush on the owner's GPU; measure overlap, quality, VRAM, runtime. | 2–3 days |
| **P1: Safe Sweep Capture & Privacy Masking** | Out-of-process scan job protocol; preset/bounded-sweep capture controller with move budget, settle delay, manual-PTZ abort, home-preset restore, and YOLOX person/vehicle masking. | 5–7 days |
| **P2: Offline 3D Reconstruction & Viewer** | Integrate VGGT/COLMAP pose+point sidecar and Brush 3DGS export; embed or launch viewer (point cloud / splat) with camera frustums shown in 3D space. | 6–9 days |
| **P3: Active Coverage & NBV Loop** | Voxel occupancy/view-count grid, coverage hole visualization, visual-odometry PTZ calibration (or ONVIF `GetStatus`/`AbsoluteMove` where supported), and human-confirmed -> autonomous gap-filling moves. | 10–15 days |

**Total effort:** ~2–3 days for P0 go/no-go spike; ~13–19 days for realistic v1 (P0–P2); +10–15 days for full active NBV loop (P3).

## 11. Follow-up: phase-1 site map (2026-12-10)

The owner requested plans for the 3D feature. [ADR-0073](../adr/0073-3d-site-map.md) narrows
phase 1 to an honest 2.5D view over the existing metric site map: camera heights and tilt,
optional owner-supplied extrusions, and uncertain blind volumes. Dense meshes and Gaussian splats
remain later offline research, not a product promise. The associated [design](../superpowers/specs/2026-12-10-3d-site-map-design.md)
and [implementation plan](../superpowers/plans/2026-12-10-3d-site-map.md) define the gates.

The current O1 audit found no eligible depth model. DAv2 Metric-Outdoor Small and MoGe-2 ViT-S
are excluded because of non-commercial or academic-use-only training data; no model has been
downloaded or run. See [map depth model research](map-depth-model.md). A model/helper phase stays
blocked until the complete code, weights and training-data licence chain passes and a separate
CPU/memory spike meets its gates. Nothing in this note authorizes camera access or movement.
