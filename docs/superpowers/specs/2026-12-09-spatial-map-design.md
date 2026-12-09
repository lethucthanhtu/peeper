# Spatial map and blind-spot tracking: design

- Date: 2026-12-09
- Status: Draft for owner sign-off (no product code yet)
- ADR: [ADR-0064](../../adr/0064-spatial-map-and-blind-spot-tracking.md) (Proposed)
- Plan: [spatial map plan](../plans/2026-12-09-spatial-map.md)
- Builds on: [ADR-0046](../../adr/0046-ptz-panorama-scan.md) (PTZ panorama scan, accepted),
  [ADR-0060](../../adr/0060-camera-areas.md) (camera areas and the 2D sketch map),
  [ADR-0057](../../adr/0057-pinned-release-signature.md) (pinned hashes),
  [3D scan research](../../research/3d-scan.md), [site-map mockups](../../design/site-map/README.md)
- Owner answers: Q-23 (recorded in the vault owner-questions note)

## 1. Intent

The owner has a few PTZ cameras (today two EZVIZ H8c-class cameras) that cover a large garden and
yard with many blind spots. The owner wants Peeper to:

1. get more out of those few cameras;
2. know where things are when nobody can see them: detect, map and **predict** movement through
   blind spots;
3. learn the site by itself: cameras use PTZ to explore, work out where they are relative to each
   other, and build a 2D map (3D later).

The headline is the **tracking story**, not the picture (owner, Q1):

> "Person left Garden cam heading to the gate. Expected at Gate cam in 8-15 s. Not seen after
> 40 s: possibly in the blind spot near the shed."

The map is the backdrop that makes this story readable. The owner also asked that the user does
almost nothing (Q5c): **one "Build map" action**, an explicit yes before any camera moves, and
everything else detected automatically and shown with a confidence.

A key finding of this design: **the story does not need the map.** Cross-camera transit learning
works in image space (where a person leaves camera A, where they appear on camera B, how long it
took). So the story ships first (P0a), the metric map second (P0b), and the heavy model helper only
if measurements show it is needed (P0c).

## 2. Goals, non-goals, anti-goals

### Goals

- G1. A top-down map of the site built automatically from the cameras, with no required input.
- G2. Each camera placed on that map with its field of view and the ground it covers; blind spots
  are the uncovered ground between cameras.
- G3. Cross-camera tracking story: "left A heading X, expected at B in t1-t2 s, overdue, possibly in
  blind spot Z", shown on the map and as a live notification.
- G4. Self-calibration: camera height, tilt, view overlap between each pair, which cameras share an
  area, the size of the area. Each with a confidence.
- G5. Optional, owner-approved PTZ sweeps that widen what each camera has seen (P1), and later
  owner-scheduled exploration in quiet hours (P2).
- G6. Everything local. No new cloud, no satellite tiles, no upload.
- G7. Honest accuracy: the UI shows confidence and ranges, never fake precision.

### Non-goals (this design)

- Survey-grade or CAD floor plans. The map is "good enough to tell the story".
- Indoor room-layout reconstruction.
- Identity: we never say *who* a person is. Matching only links "the same track" for minutes.
- Face recognition, licence plates, biometrics of any kind.
- Moving cameras to follow a person automatically (auto-tracking). Out of scope.
- 3D as a product. 3D is a P3 research spike only (Q5a).
- Fetching satellite or map tiles. Peeper never does that (Q2).
- Seeing beyond the owner's land. Cameras may see a street or a neighbour's yard; the map never
  extends tracking or blind-spot naming past an owner-marked boundary (§10).

### Anti-goals (would be a failure even if it "works")

- A camera moves when the owner did not approve it, during a recorded event, or while someone is
  being followed by the story.
- The user faces a form full of numbers (height, focal length, distances) before anything shows up.
- The map or the prediction looks precise when it is a guess.
- Appearance features or tracks leave the PC, or survive on disk.
- peeper.exe gets heavier: no big models inside it, no `wgpu`, RAM budget (<125 MB, architecture
  §4.6) unchanged.
- `ui/settings.rs`, `app.rs`, `state.rs` grow (owner code-quality bar).

## 3. Constraints

- Hardware today: 2 cameras, EZVIZ H8c class: 1/2.7" sensor, ~4 mm lens, 2K stream, pan 340°, tilt
  ~80°, **open-loop PTZ through the cloud bridge** (direction + speed + time; no position read
  back). Tap-to-point exists. ONVIF cameras (camdeck-lan) do report `position()`.
- Detection runs on a **416 × 416** detector input (`detect/model.rs` `INPUT`), not on the 2K
  stream. Geometry that needs precision uses main-stream stills, not detector boxes.
- PC: i5-13600K, 32 GB RAM, RTX 5070, no CUDA toolkit. ONNX via `tract` (CPU) or WinML/DirectML
  (GPU) as the detector already does (`detect/backend.rs`, `detect/winml.rs`). DirectML is in
  maintenance mode; WinML is its successor.
- Licences: only MIT / Apache-2.0 / BSD / ISC / Zlib code and **weights** (`deny.toml`), and the
  weights' training data must not carry a research-only or non-commercial term. This rules out most
  strong 3D models (DUSt3R, MASt3R, UniDepth: non-commercial).
- Elm-style app: pure reducer `update(state, Msg) -> Vec<Effect>`; I/O in `composition/`.
- 5 lanes run in parallel on the PC: heavy work must be on demand and out of process.
- Repo is public: no camera IDs, IPs, serials or real-site pictures in tests or fixtures.

## 4. Approaches considered

### A. Draw-first (old site-map Q1 recommendation)

The user draws walls and paths and places cameras by hand; scans come later.

- Pro: deterministic, cheap, no models.
- Con: puts all effort on the user. **Rejected by the owner (Q2/Q5c).** Drawing survives only as an
  optional edit tool on top of the auto draft.

### B. Imported image as the base

The user imports a site plan or screenshot and pins cameras on it.

- Pro: nice backdrop with real shapes.
- Con: still manual; images of the site raise privacy questions; Peeper must never fetch tiles.
- **Kept as an optional overlay** (Q2), never the main path.

### C. Auto-draft from cameras (chosen)

Peeper builds the story and the map from what each camera sees: image-space entry/exit zones and
transit times first, then ground-plane geometry from people and straight lines, and only if needed a
permissive depth/segmentation model in a helper.

- Pro: matches the owner's "zero input" rule; improves by itself as more people walk through.
- Con: approximate (tens of percent at range until measured), slow to trust on a quiet yard. Honest
  limits in §9.

### D. Full 3D reconstruction first (COLMAP / Gaussian splatting / VGGT)

- Con: PTZ rotation has **zero baseline** (the camera turns about its own centre), so one camera
  gives panoramas, not depth. Two cameras with little overlap give almost no stereo. The strongest
  feed-forward 3D models are non-commercial. **Rejected** as a product; kept as the P3 spike.

**Choice: C**, with A as an editor and B as an optional overlay. D is research only.

## 5. User stories

- U1. As the owner, I press **Build map** once and, after a short wait, see a top-down draft of my
  yard with both cameras, their view cones and the blind spots, each fact with a confidence.
- U2. As the owner, when Peeper is unsure of one thing, it asks me **one** simple question (for
  example "Is this camera about 3 m high?" with Yes / Change), never a form.
- U3. As the owner, I can say yes to a one-off **panorama sweep** so each camera can see more and
  the map gets wider. I see what will move, for how long, what cannot be paused, and I can stop it.
- U4. As the owner, when a person leaves one camera, I see where they are likely heading and when
  they should appear, and I see if they are overdue and possibly in a blind spot.
- U5. As the owner, I can fix the draft with one tap: drag a camera, set one known distance or the
  camera height, mark "this is a wall", "this is a gate", "this is the boundary".
- U6. As the owner, I can turn off appearance matching and keep only time + direction + class.
- U7. (P2) As the owner, I can allow scheduled exploration per camera in quiet hours I set.

## 6. Phases

| Phase | What ships | Camera moves | Helper |
|---|---|---|---|
| **P0a** | **Tracking story in image space**: per-camera tracker, learned entry/exit zones (image coords), transit-time histograms per camera pair, expected window, overdue, sink states, "learning" state. Story card + a schematic camera graph (no metres). | None | No |
| **P0b** | **Metric draft**: ground plane per camera from people and straight lines, height/tilt, coverage cones, occupancy grid, relative placement, named blind spots, one question, edit tools. Story drawn on the map. | None | No |
| **P0c** | **Helper** (opt-in): depth and ground segmentation to tighten scale and mark obstacles. Built **only if** the P0b eval shows the draft is not good enough. | None | Yes |
| **P1** | Owner-approved **panorama sweep** (ADR-0046) feeding the draft: wider coverage, overlap search across the full pan range | Owner-started sweeps only, ADR-0046 budgets | Stitch subcommand |
| **P2** | **Scheduled exploration**: per-camera standing opt-in, owner-set quiet hours, frontier-driven view choice | Scheduled, opt-in, all safety gates | Stitch subcommand |
| **P3** | **3D research spike**: offline, throwaway | Saved P1 scans only | Spike only |

P0a and P0b do not need the helper or any model download: **Build map works without the helper.**
P1 is gated on ADR-0046's S0-S6 packages (none built yet; they land in their own lanes).

### 6.1 What "done" means for P0

- **P0a done**: on synthetic data and on owner walks (§12), the expected window contains the real
  arrival time at the agreed rate (threshold set after the first eval, not guessed now), the false
  "overdue" rate per hour is reported, and the UI shows "learning" until enough transits are seen.
- **P0b done**: camera placement and scale errors reported on synthetic scenes; on the real site,
  the owner confirms the draft "looks right" after one optional question.
- **Blind-spot naming** ("possibly near the shed") needs a placed, linked camera pair. When two
  cameras are not linked, the story says only "between Garden cam and Gate cam". The blind-spot hit
  rate is measured on synthetic data only (there is no ground truth on the real site).

## 7. UX: the minimal path

### 7.1 Entry

Map tab (the existing `ui/map2d.rs` area sketch keeps working). A new **Site map** mode sits next to
the area sketch.

```
┌ Map ─────────────────────────────────────────────────────────────┐
│  [ Areas ]  [ Site map ]                                          │
│                                                                   │
│        No site map yet.                                           │
│        Peeper can draw one from your cameras.                     │
│        Nothing moves and nothing leaves this PC.                  │
│                                                                   │
│                    [ Build map ]                                  │
│                                                                   │
│  Works best after a few people have walked between cameras.       │
└───────────────────────────────────────────────────────────────────┘
```

### 7.2 Building (no camera moves)

```
┌ Building site map ───────────────────────────────────────────────┐
│  ✓ Found 2 cameras with a picture                                 │
│  ✓ Garden cam: ground found · height about 3 m · tilt about 30°   │
│  … Gate cam: finding ground …                                     │
│  · Linking cameras from 7 walk-throughs seen so far               │
│                                                      [ Cancel ]   │
└───────────────────────────────────────────────────────────────────┘
```

The first build on an empty yard is coarse. The always-on learner keeps collecting zone and transit
statistics, so later builds get better without any action.

### 7.3 Draft ready

```
┌ Site map · draft ───────────────────────── confidence: fair ───┐
│                                                                 │
│      ▓▓▓▓ wall/hedge                                            │
│   ◢ Garden cam ░░░░░░░░                                         │
│      ░░ seen ░░░░░░  ┆ blind spot "near shed" ┆   ░░░░ ◣ Gate cam │
│                       ┆   (not covered)        ┆                  │
│   scale: rough  ·  cameras roughly 15-25 m apart (7 walk-throughs)│
│                                                                   │
│  One question: Is Garden cam about 3 m above the ground?          │
│        [ Yes ]   [ It's ___ m ]   [ Skip ]                        │
│                                                                   │
│  [ Widen with a scan… ]   [ Edit ]   [ Better accuracy… ]         │
└───────────────────────────────────────────────────────────────────┘
```

Rules for the one question:

- At most **one** question on screen, the one whose answer cuts the most uncertainty (usually the
  scale: one camera height or one known distance).
- Always skippable. Skipping keeps the auto value and its confidence.
- Never ask about anything the system already knows with good confidence.
- Never more than one question per build; the next build may ask the next one.

### 7.4 Optional helper (P0c, opt-in, once)

Shown only behind "Better accuracy…", and only if P0c ships.

```
┌ Better accuracy ─────────────────────────────────────────────────┐
│  A separate helper program can estimate depth and find walls and  │
│  hedges. It downloads a model (about 250 MB) to your data folder, │
│  open licence, runs only while building. Peeper itself stays small.│
│                                                                   │
│        [ Download and build ]        [ Not now ]                  │
└───────────────────────────────────────────────────────────────────┘
```

### 7.5 Widen with a scan (P1, explicit approval)

```
┌ Scan to widen the map ───────────────────────────────────────────┐
│  Garden cam will turn left and right for about 3 minutes          │
│  (at most 15 moves), then go back to where it is now.             │
│  • It stops at once if you touch PTZ or something is detected.    │
│  • Peeper's alerts for this camera are paused while it scans.     │
│  • The camera's own app may still send motion alerts and the      │
│    memory card may still record; Peeper cannot pause those.       │
│  • People in the pictures are blurred before anything is saved.   │
│                                                                   │
│  [ Scan Garden cam ]   [ Scan both, one after the other ]  [ No ] │
└───────────────────────────────────────────────────────────────────┘
```

Approval is per session: closing Peeper forgets it.

### 7.6 The tracking story

```
  Garden cam ◢ ── person ──→ · · · · · · ⇢ ◣ Gate cam
                              ╰ expected in 8–15 s
  ... 40 s later ...
  ⚠ Not seen at Gate cam after 40 s. Possibly in blind spot "near shed".
```

Wording rules:

- Likelihood is **ordinal**: "likely" or "possible", never a percentage like "62%".
- **Sink states** are always among the outcomes: "may have left the site", "may have gone indoors",
  "may be standing still out of view". A person who does not reappear is not assumed to be hiding.
- Before a camera pair has enough transits (N set by the builder from the eval, see §9.6), the pair
  shows **"learning (5 of 20 walk-throughs)"** and makes no prediction.
- While a camera's pose is unknown (it was moved, §8.5), the story for that camera **pauses** with
  "Garden cam moved, waiting to re-locate".

Where the story appears: on the site map and as a live notification text only when the owner
enables alerts (O4). The story text is **not** written to the alarm history (§10). Tracks fade from
the map after 10 min.

### 7.7 Edit (optional)

Drag a camera, rotate its cone, paint "wall / path / gate", mark the **property boundary**, rename
blind spots, set one known distance. Every edit is anchored to a camera (its position relative to
that camera's pose), so a rebuild that moves the camera moves its edits with it. An imported image
(option B) is an optional backdrop layer here.

## 8. Architecture

### 8.1 Where things run

```
peeper.exe (UI + reducer, light)               peeper-stitch.exe (ADR-0046 helper, opt-in)
├─ detect/ (existing YOLOX)                     ├─ stitch      (P1, ADR-0046)
│    └─ tap before class/area filters ─┐        ├─ depth       (P0c, ONNX on tract CPU)
├─ story/   wiring into the reducer ◄──┘        ├─ segment     (P0c)
├─ sitemap/ wiring into the reducer             └─ exits when idle
├─ composition/sitemap.rs (effects) ◄─ stdin/stdout JSON lines ─►
└─ ui/sitemap_view.rs

camdeck-sitemap (lib crate, pure):  story logic, zone learning, transit model, sitemap model + file
camdeck-geo     (lib crate, pure):  camera model, homography, RANSAC, grid; feature "synth"
camdeck-pano    (lib crate, ADR-0046): sweep manifest, FakePtzCamera; depends on camdeck-geo
```

- **peeper.exe** gets only thin wiring: forwarding detections to the story engine, running effects,
  drawing the view. All logic is in the two pure lib crates and is tested with fake inputs.
- **One helper binary.** The heavy work is new subcommands of the ADR-0046 helper rather than a
  second helper. The binary name is the builder's call (ADR-0046 calls it `peeper-stitch`); the
  rules are ADR-0046's: child process, versioned JSON-lines protocol, timeout, kill on cancel, no
  network code, never opens cameras itself, reads still frames from a temp folder under the data
  dir.
- **Helper backend**: start on `tract` CPU (already a dependency, no GPU driver risk). The first
  P0c task is a spike: does a ViT-S depth model load and run on `tract` within the budget? WinML is
  a later speed-up, not a requirement.
- **Model download** (P0c only): on owner opt-in only, to `<DataDir>\models\map\`, pinned URL and
  SHA-256 in the release manifest, verified the same way as ADR-0057 pins release assets. No
  download without a click.

### 8.2 Modules (new code)

| Module | Crate / path | Responsibility | I/O |
|---|---|---|---|
| `camdeck-geo` | new crate `src/camdeck-geo` | Pure maths: camera model with lens distortion (k1, k2), ground homography, IPM, vanishing points, similarity fits, **RANSAC and homography (owned here; `camdeck-pano` depends on it)**, occupancy grid, `Estimate` and confidence types | None |
| `camdeck-geo::synth` | feature `synth` | Synthetic yard: camera poses, distortion, intrinsics error, walking agents with noisy detections at 1-5 fps and simple ground/line frames | None |
| `camdeck-sitemap::tracker` | new crate `src/camdeck-sitemap` | Per-camera multi-object tracker (OC-SORT/ByteTrack-style, hand-written) | None |
| `camdeck-sitemap::zones` | same | Learn entry/exit zones per (camera, view) in image space (Ellis/Makris clustering) | None |
| `camdeck-sitemap::transit` | same | Transit-time histograms per zone pair, expected window, overdue, sink states, "learning" state | None |
| `camdeck-sitemap::story` | same | Zone-graph forward filter: where an unseen track likely is; story text model | None |
| `camdeck-sitemap::appearance` | same | Ephemeral colour histograms, RAM only, 10-min wipe, setting to disable; type is neither `Serialize` nor `Debug` | None |
| `camdeck-sitemap::pose` | same | `CameraPose` per (camera, view), invalidation and re-validation state | None |
| `camdeck-sitemap::model` | same | `SiteFile` (derived) and `LearnedFile` (aggregates) formats, unknown-field tolerant | None |
| `camdeck-sitemap::build` | same | Build-map state machine (`Idle → Capturing → Analysing → Draft → Asking → Ready`), one-question picker | None |
| `story/` | `src/camdeck-app/src/story/` | Thin wiring: detection tap → engine; story → UI / notification | None |
| `sitemap/` | `src/camdeck-app/src/sitemap/` | Thin wiring: `Msg` → `build` reducer; PTZ events → pose invalidation | None |
| `composition/sitemap.rs` | app | Effects: grab main-stream stills, atomic file save/load, spawn/feed helper | Files, child process |
| `composition/map_helper.rs` | app | Helper client behind `trait MapHelper` (fake in tests) | Process |
| `ui/sitemap_view.rs` | app | Draw the site map, cones, blind spots, story, question card | egui |
| helper subcommands | ADR-0046 helper crate | `depth`, `segment` (P0c); `stitch` (P1) | Files, ONNX |

`story/` is new and separate from `detect/track.rs` (display-only box smoothing), which stays as is.
`ui/settings.rs`, `app.rs`, `state.rs` get only one-line wiring (a `Msg` variant forwarding to the
sub-reducer, a sub-state field), no logic.

### 8.3 Camera identity

Every map key is the **canonical camera** of ADR-0060 §2 (`AppState::area_canonical`, which picks
one `DeviceId` per group from `AppState::physical_camera_groups`). A LAN camera and its cloud
bridge twin are one camera on the map. If the canonical choice changes (a twin is removed or
added), the map file is re-keyed by matching the old key against the new group.

### 8.4 Data model (sketch)

```rust
// camdeck-geo
pub struct Estimate<T> { pub value: T, pub cov: Cov<T>, pub source: Source }
// Cov<f32> = variance; Cov<[f32; 2]> = 2x2 covariance (position errors are not round)
pub enum Source { Auto(Method), OwnerSet, Default }

// camdeck-sitemap::pose
pub struct ViewKey { pub camera: CameraKey, pub view: View }   // View = Home | Preset(u8)
pub struct CameraPose {                        // site metres, z up
    pub xy: Estimate<[f32; 2]>,
    pub height_m: Estimate<f32>,
    pub yaw_deg: Estimate<f32>,
    pub tilt_deg: Estimate<f32>,
    pub hfov_deg: Estimate<f32>,
    pub distortion: [f32; 2],                  // k1, k2
}
pub enum PoseState { Known(CameraPose), Unknown { since: Timestamp }, Revalidating }

// <DataDir>\sitemap\site.json  (derived, rebuilt by Build map)
pub struct SiteFile {
    pub version: u32,
    pub origin: Origin,                        // canonical camera 0 at (0,0), +y along its home yaw
    pub poses: BTreeMap<ViewKey, CameraPose>,
    pub grid: PackedGrid,                      // 0.25 m cells: one byte plane (Unknown/Ground/Obstacle)
                                               // + one u32 camera-bitmask plane
    pub scale: Estimate<f32>,
    pub built_at: Timestamp,
}

// <DataDir>\sitemap\learned.json  (aggregates, kept across rebuilds)
pub struct LearnedFile {
    pub version: u32,
    pub zones: BTreeMap<ViewKey, Vec<Zone>>,   // image-space entry/exit clusters
    pub transits: Vec<TransitStats>,           // per (zone A, zone B): histogram of seconds, counts;
                                               // no time of day, no per-person rows
    pub heights: BTreeMap<ViewKey, HeightAgg>, // running sums from people, not samples
    pub edits: Vec<OwnerEdit>,                 // anchored to a ViewKey
}
```

File rules: written atomically (temp file + rename), unknown fields kept on read and ignored, a
newer `version` is opened read-only. No secrets, serials, IPs or URLs; only canonical camera keys.

### 8.5 PTZ invalidates poses

A PTZ camera that moves has a new view, so its ground homography and zones no longer apply.

- Poses and zones are keyed by **(camera, view)**, where view is home or a preset.
- Any of `Msg::Ptz`, a scheduled `GotoPreset`, or a tap-to-point on a camera sets that camera's
  pose to `Unknown`. If the move was a preset recall, the pose of that preset is used once
  re-validated.
- **Re-validation**: after `detect` reports `scene_jump` settling (or 10 s with no motion), the
  current frame is matched against the stored reference still for that view. A match restores the
  pose; no match leaves it `Unknown` until the next build.
- While `Unknown`, no map-space tracks are produced for that camera and the story for it pauses
  with "camera moved" (§7.6). Image-space zone learning for that camera is also paused.

### 8.6 Detection tap

The story engine taps detections **before** the class filter and the per-preset detection-area
filter, so a camera set to alert only on vehicles still feeds people to the story. It needs at least
**2 fps** of detections per mapped camera. In P0, only cameras that are already decoded and detected
(the grid's visible tiles) feed the story; see open question O8 for hidden cameras.

### 8.7 Relation to ADR-0060

- The site map is separate from ADR-0060's area sketch (`MAP_WORLD_W/H` logical units). Neither
  changes the other's file.
- ADR-0060's `Area.map_rect` and `map_cameras` keep their meaning (abstract layout). The site map
  can **suggest** areas later ("these two cameras overlap, put them in one area?") through the
  existing suggestion flow; it never edits areas by itself.
- This design reuses ADR-0060's canonical twin key (§8.3), which is the only dependency.

### 8.8 Budgets

| Part | When | CPU | RAM | Notes |
|---|---|---|---|---|
| Tracker + zones + transit + story in peeper.exe | always, when detection is on | <1% of one core | <3 MB | runs on existing detections, no extra inference |
| Appearance vectors | always (setting) | <1% | <2 MB | colour histograms, ring buffer, 10-min wipe |
| Site map view | when visible | egui paint only | <5 MB | zero idle repaints like `map2d.rs` |
| P0b build in peeper.exe | on "Build map", ~1 min | one core, below normal | <20 MB transient | main-stream stills, freed after |
| Helper `depth`/`segment` (P0c) | on build, opt-in | 1-2 cores | ≤1.5 GB peak | exits when done |
| Helper `stitch` (P1) | per sweep | per ADR-0046 | per ADR-0046 | — |

peeper.exe stays inside the <125 MB budget. The helper runs at below-normal priority and waits if
another heavy job is running.

## 9. Algorithms and honest accuracy

Numbers below are estimates for H8c-class cameras (main stream f ≈ 1400 px at 1920 px width,
height ~3 m). They must be measured (§12, §13) before the UI shows anything sharper than "rough",
"fair" or "good".

### 9.1 Ground plane, height and tilt (P0b, per camera, no moves)

1. Grab a few **main-stream stills** over time; take a background median (removes moving people).
2. Correct lens distortion (k1, k2: default per camera model, refined from straight lines).
3. **Vanishing points** from straight lines (fences, walls, paths, house edges) give tilt and roll.
4. **Ground** = where tracked people put their feet (P0b); segmentation model only in P0c.
5. **Height**: from people. A standing person is 1.5-1.9 m; with tilt known, foot and head points
   give camera height. Running aggregates in `learned.json` tighten it over days. Fallback: default
   3.0 m with a "rough" badge; the one question then asks for it.
6. Result: a ground homography per (camera, view) and a top-down patch.

**Honest accuracy** (worst at range; R = range, h = height):

- Range error per pixel ≈ R²/(f·h). Detector boxes are on a 416 px input (f ≈ 300 px), so at 25 m
  and 3 m height one detector pixel is about **0.7 m**; at 10 m about 0.1 m. Main-stream stills are
  about 4.6× finer.
- Range error from tilt ≈ R²/h per radian: **±2° of tilt at 25 m and 3 m height is about ±7 m.**
- A ±15% height error scales every range by ±15%.
- So: about 0.3-0.5 m near the camera; **tens of percent at 20-25 m until measured.** The UI says
  "rough" there.

### 9.2 Depth prior and obstacles (P0c, helper, only if needed)

- Model: **Depth Anything V2 Metric-Outdoor Small** (Apache-2.0 code; weights' licence and its
  **training data, including Virtual KITTI**, must be checked before shipping); alternative MoGe-2
  ViT-S (MIT code, weights to be checked). ONNX on `tract` CPU first.
- Used as a **scale prior and obstacle hint only**: pixels where depth disagrees with the ground
  plane are obstacles. Per-pixel depth is not trusted for the map.
- Limits: out-of-domain error can reach ~30%; garden scenes are unbenchmarked. Glass, water, night
  IR, fog and rain break it. Night frames are skipped.

### 9.3 Occupancy (P0b)

Top-down grid at 0.25 m, origin at canonical camera 0, +y along its home yaw. Ground cells (seen,
free), obstacle cells (owner-painted, or P0c), unknown. Each cell keeps a camera bitmask. **Blind
spots = ground-like unknown cells between covered areas inside the owner boundary**, clustered and
named by nearest landmark or default ("Blind spot 1"), renamable.

### 9.4 Overlap and relative placement (P0b)

Per camera pair, two independent sources:

- **Shared features** (when views overlap): match features between the two ground patches, RANSAC
  a ground-plane similarity. Strong but needs real overlap; foliage and lighting changes hurt.
- **Shared tracks**: people seen in both at once → direct correspondences; seen in A then B →
  exit/entry zones and transit times constrain where B sits relative to A (Rahimi et al. 2004).
  Needs ~5-20 walk-throughs; improves for days.

Fused by a small least-squares solve; each pose carries a 2×2 covariance. Without overlap, expect a
placement good to several metres and ±10-20° yaw after a day of normal traffic. With no traffic
between two cameras the pair stays **unlinked** (drawn apart, labelled "not linked yet"); the
solver never invents a placement.

### 9.5 Scale

Scale comes from (in order of trust): owner one-tap value (height or a known distance) → height
from people → depth prior (P0c). Shown as "rough / fair / good", with the range on hover.

### 9.6 Cross-camera tracking story (P0a, image space)

- **Tracker**: per camera, hand-written OC-SORT/ByteTrack-style association with a
  constant-velocity Kalman filter in image space. Existing Rust crates (jamtrack-rs, trackforge)
  have unverified licences; hand-writing is a few hundred lines and avoids the risk.
- **Zones**: track start and end points are clustered per (camera, view) into entry/exit zones
  (Ellis & Makris 2003). Zone pairs are linked by learning which exits are followed by which
  entries within a time window (space-time kernel density, Javed et al. CVIU 2008).
- **Transit model** per (exit zone of A, entry zone of B): histogram of travel times and the share
  of exits that reach B. Expected window = 10th-90th percentile. **Overdue** after the 95th
  percentile plus a margin.
- **Learning state**: a pair predicts nothing until it has N transits (builder sets N from the
  synthetic eval, starting point 20). Before that the UI shows "learning (k of N)".
- **Where is it now**: a forward filter (HMM) over a small graph whose nodes are zones, blind spots
  (P0b) and three **sink states**: left the site, went indoors, standing still. Probability flows
  along learned edges with learned delays. The UI shows only the top outcomes, ordinal ("likely",
  "possible"). The story ends after 10 min or when a track reappears.
- **Matching on re-entry**: time window + direction + class first; colour histogram of the box (RAM
  only) as a tie-breaker. A learned re-ID model (for example OSNet x0.25, ~1 MB) only later and
  only with weights of documented provenance: the common Market-1501 training set is
  research-only, and DukeMTMC was withdrawn and must not be used.
- **Limits**: with 1-2 people at a time, handoff should be right most of the time; with groups or
  long gaps the story says "a person" without linking. Night IR and similar clothes make appearance
  near useless. The view may include a street or a neighbour's yard; tracks that start and end
  outside the owner boundary are dropped (§10).

### 9.7 Panorama sweep (P1, ADR-0046)

Open-loop PTZ has no position feedback and backlash. Each sweep moves in small steps, settles ≥2 s,
grabs a frame, **measures** the real rotation between frames by feature matching rather than
trusting the command, fits a per-camera command-to-angle table (always approaching from the same
side), stitches, then runs the §9.1-9.4 pipeline on the panorama. Rotation-only gives **no depth**:
the sweep widens coverage and finds overlap, nothing more.

### 9.8 Exploration (P2)

Coverage grid + frontier cells (unknown cells next to known ground). Pick the next view that sees
the most frontier per move, within the move budget, **only inside the pan range the owner approved
in P1 and outside ADR-0046 exclusion sectors.** Start with a fixed sweep schedule; greedy
next-best-view only after P1 is reliable.

### 9.9 3D (P3 spike)

Offline, throwaway: try permissive models on saved panoramas to build a coarse 2.5D height map;
measure against the synthetic scene. No product promise.

## 10. Privacy

- Everything runs on the PC. The helper has no network code; the P0c model download is the only
  outbound call, on an explicit click, from a pinned URL with a pinned hash (ADR-0057 style).
- **Legal frame**: appearance vectors used to link a person across cameras are close to biometric
  data under GDPR Art. 4(14), and Vietnam Decree 13/2023 treats biometric data as sensitive. The
  design therefore keeps them weak (colour histograms), short-lived and local, and lets the owner
  turn them off.
- **Appearance vectors**: RAM only, ring buffer wiped after 10 min, never written, never synced,
  not in logs or crash reports. The type is neither `Serialize` nor `Debug`, so it cannot be
  printed or saved by accident. Setting "Match people by appearance" (default on, Q4) falls back to
  time + direction + class when off.
- **Tracks and stories**: RAM only for 10 min. Story text is **not** written to the alarm history.
  If the owner enables story alerts (O4), only the live notification is shown.
- **Learned file**: aggregates only (zone clusters, transit histograms without time of day, height
  sums, edits). No per-person rows, no timestamps of individual crossings.
- **Site file**: geometry only. Main-stream stills used for the build are deleted after the build;
  the helper temp folder is also swept on every helper start. P1 scan images follow ADR-0046:
  people and vehicles masked (fail-closed) before save, local only.
- **Boundary**: tracks outside the owner-marked boundary are not stored or named.
- **MCP / agents**: no tool reads tracks, stories, appearance or the map. Not part of sync
  (ADR-0051/0061).
- No faces, no plates, no identities. Docs and UI never claim to recognise a person.

## 11. PTZ safety (P1 and P2)

All of ADR-0046's rules apply, plus:

| Rule | Value |
|---|---|
| Approval (P1) | Explicit owner click per session; every real move needs it (Q3). Agents/MCP cannot start a scan. |
| Approval (P2) | A **standing per-camera opt-in** set by the owner in Settings, with quiet hours. This amends ADR-0046 requirement 1 (per-session approval) for P2 only. |
| Per camera | ≤15 moves per scan, ≤5 min per scan |
| App-wide | ≤40 moves per rolling hour |
| Timing | ≥3 s cooldown between moves, ≥2 s settle |
| Abort | Any manual, gamepad or MCP PTZ input; any detector event (person, vehicle, animal) on that camera that the sweep itself did not cause; any recording start. Motion caused by the pan itself is ignored. App losing focus is **not** an abort. |
| Never | While an event is being recorded on that camera, or a story involving that camera is active |
| Range | P2 stays inside the P1-approved pan range and outside exclusion sectors |
| End | Always park at the saved home position (preset or recorded start) |
| Alerts | Peeper's alerts suppressed on the scanning camera, with a visible "scanning" badge. Vendor push alerts and SD-card recording cannot be suppressed; the approval dialog says so. |
| P2 extra | Owner-set quiet hours only, skipped if any event in the last 10 min, daily move cap (O7), off by default |
| Logging | Each move logged locally (time, direction, duration), no images |

`PresetScheduler::note_manual` is reused so a scan counts as activity and the preset schedule does
not fight it.

## 12. What needs the real cameras, and when

Nothing in this design is tried on the real cameras without asking the coordinator first.

| Step | Needs | When |
|---|---|---|
| P0a story check | Owner walks from cam A to cam B a few times; detection on, no PTZ | After P0a passes on synthetic data |
| P0b build from current view | Main-stream stills from both cameras (read-only, no PTZ) | After P0b passes on synthetic data |
| Height check | Owner's tape-measure height of one camera (one number) | Same session, optional |
| Recorded clips | Owner's existing recordings, replayed locally, never committed | Gate item before enabling story alerts (O4) |
| P1 sweep | One real sweep per camera, owner present | After P1 passes on `FakePtzCamera`; explicit owner approval |
| P2 exploration | Days of scheduled runs | After P1 is trusted; owner opt-in |

## 13. Test and accuracy-evaluation strategy

No real PTZ moves in any automated test.

- **Unit (pure)**: `camdeck-geo` maths with closed-form cases (known homographies, vanishing points
  of synthetic lines, RANSAC with outliers, distortion round trip); tracker ID stability on
  scripted crossings; zone clustering; transit windows; forward filter mass conserved including
  sinks; "learning" until N; pose invalidation on PTZ and re-validation; file atomic write and
  unknown-field round trip; question picker.
- **Synthetic generator** (`camdeck-geo` feature `synth`): a procedural yard with known camera
  poses, lens distortion, intrinsics error and detector noise; walking agents with known paths,
  emitting noisy detections at 1-5 fps for the tracker, and simple frames (ground, lines, people
  boxes) for the ground plane. Ground truth for pose, height, scale, overlap, transit times and
  blind-spot crossings.
- **Recorded clips**: owner recordings replayed through a fake camera source, local only.
- **`FakePtzCamera`** (ADR-0046) for P1/P2: open-loop error and backlash.
- **Metrics** (an eval binary; thresholds set after the first run, not guessed now): **transit
  interval coverage** (share of real arrivals inside the expected window), false "overdue" per hour,
  handoff precision/recall, camera position error (m), yaw error (°), height and scale error (%),
  overlap precision/recall, blind-spot top-1 hit rate (synthetic only).
- **Budget tests**: peeper.exe RAM with the story and map on stays <125 MB.
- Fixtures in the repo are synthetic only. Nothing from the real site.

## 14. Open questions (parametrised)

| ID | Question | Default in this design | Who |
|---|---|---|---|
| O1 | Which depth model ships in P0c, and its download URL | DAv2 Metric-Outdoor-S if weights and training-data licence check passes; else MoGe-2 ViT-S; else no P0c | Owner sign-off after licence check |
| O2 | Helper download size cap | ≤400 MB (Q5b) | Owner signed |
| O3 | Appearance matching default | On, RAM-only, 10-min wipe (Q4) | Owner signed |
| O4 | Live notification for "overdue / possibly in blind spot" | Off; map-only until transit-interval coverage is measured on recorded and synthetic data | Owner sign-off |
| O5 | Grid cell size | 0.25 m | Builder |
| O6 | Ground segmentation model (P0c) | Choose after licence check; fallback: tracks-only ground | Builder |
| O7 | P2 daily move cap | 60 per camera per night | Owner sign-off |
| O8 | Should mapped cameras that are not on screen keep detecting in the background so the story sees them? | **No** in P0: only cameras already decoded and detected feed the story. Option: an opt-in "keep mapped cameras watching" switch, costing about one decoder and detector per camera in CPU/RAM | Owner sign-off |

## 15. Left to the builder

Calls made in this design that the builder may revisit with a reason: the helper binary name, the
tracker's tuning, N for "learning" (start at 20), zone clustering parameters, the 10 s
re-validation wait, the reference-still matcher (ORB-class in pure Rust first), exact JSON-lines
fields, file names under `<DataDir>\sitemap\`, helper lifetime and priority mechanics, grid
rendering, and the exact text of UI strings (within the tone and wording rules of §7).
