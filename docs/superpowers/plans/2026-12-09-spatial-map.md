# Spatial Map and Blind-Spot Tracking Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship P0a (the cross-camera tracking story in image space) and P0b (an auto-drafted
metric site map from the cameras' current views) with no camera moves and no model download. Then,
each behind its own gate: P0c (opt-in helper), P1 (owner-approved sweep), P2 (scheduled
exploration) and the P3 3D spike.

**Architecture:** Two pure crates hold all logic: `camdeck-geo` (camera model, homography, RANSAC,
grid, `synth` feature) and `camdeck-sitemap` (tracker, zones, transit, story filter, appearance,
poses, files, build state machine). camdeck-app gets thin wiring: `story/`, `sitemap/`, effects in
`composition/`, and `ui/sitemap_view.rs`. Heavy vision (P0c) is new `depth`/`segment` subcommands
of the ADR-0046 helper, behind `trait MapHelper`.

**Tech Stack:** Rust, egui (+ egui_kittest for UI tests), serde/JSON, `tract` (ONNX, CPU) in the
helper, JSON-lines child-process protocol from ADR-0046.

**Spec:** [docs/superpowers/specs/2026-12-09-spatial-map-design.md](../specs/2026-12-09-spatial-map-design.md),
[ADR-0064](../../adr/0064-spatial-map-and-blind-spot-tracking.md) (must be Accepted by the owner
before any lane starts).

## Global Constraints

- No real PTZ, flip, talk or calibration on a real camera in any lane without the coordinator's OK;
  all PTZ tests use `FakePtzCamera` (ADR-0046). No automated test moves a real camera.
- peeper.exe RAM stays < 125 MB with story and site map on; no `wgpu`.
- Code, model weights **and model training-data terms**: MIT / Apache-2.0 / BSD-2/3 / ISC / Zlib
  only (`deny.toml` for code; model-card check in the PR for weights).
- Appearance vectors, tracks and stories: RAM only, wiped after 10 min, never written, logged,
  synced or sent to MCP. Story text is never written to the alarm history.
- Camera keys are ADR-0060 canonical keys (`AppState::area_canonical`); poses and zones are keyed
  by `ViewKey { camera, view: Home | Preset(u8) }`.
- `ui/settings.rs`, `app.rs`, `state.rs`: one-line wiring only (a `Msg` variant, a sub-state field).
- Files `<DataDir>\sitemap\site.json` and `learned.json`: atomic write (temp + rename), unknown
  fields tolerated, newer `version` opened read-only. No secrets, serials, IPs or URLs.
- UI wording: ranges and confidence ("~18 m, ±3 m", rough / fair / good); likelihood ordinal
  ("likely", "possible"), never a percentage.
- Fixtures are synthetic. No camera IDs, IPs, serials or real-site images in the repo.
- PTZ (P1/P2): ≤15 moves per camera per scan, ≤5 min per scan, ≤40 moves per rolling hour
  app-wide, ≥3 s cooldown, ≥2 s settle, abort on manual/gamepad/MCP input, any detector event not
  caused by the sweep, or a recording start; park at home; Peeper alerts suppressed on the
  scanning camera.
- RAM is tight on the build PC: `CARGO_BUILD_JOBS=2`, one cargo command at a time; run the lane
  gate before `worker_done`.

## Review Focus

1. **No traffic between two cameras**: they stay unlinked ("not enough data"), never a guessed
   placement. Test: `solve_leaves_unlinked_pair_without_evidence` (Task A4).
2. **Owner pans a PTZ camera mid-story**: the pose goes Unknown, the story for that camera pauses
   with "camera moved", no map-space track is drawn from the stale pose. Test:
   `ptz_move_sets_pose_unknown_and_pauses_story` (Task M2).
3. **Two people leave A at once**: the story does not swap or merge them; with no tie-breaker it
   says "a person" without a link. Test: `ambiguous_reentry_is_not_linked` (Task S3).
4. **Camera alerts set to vehicles only**: the story still receives people. Test:
   `tap_sees_people_when_alert_class_is_vehicle` (Task W1).
5. **Night / IR frames during Build map**: they are skipped, not used for the ground plane. Test:
   `build_skips_night_frames` (Task M3).

---

## Lanes for Orca workers

Each lane owns its files exclusively. Arrows are dependencies.

```
A (camdeck-geo core) ─┬─► F (synth + eval) ─────────────┐
                      └─► S (story engine, P0a) ─► W (story wiring + card, P0a) ─► M (map build + view, P0b) ─► eval gate ─► H (helper depth/segment, P0c, only if needed)
ADR-0046 S0..S6 ─► E (P1 sweep → map) ─► G (P2 exploration)      X (P3 spike, after E; throwaway)
```

| Lane | Phase | Owns | Size | Parallel with |
|---|---|---|---|---|
| A | all | `src/camdeck-geo/**` except `synth/` | M | — (first) |
| F | all | `src/camdeck-geo/src/synth/**`, `src/camdeck-app/src/bin/map_eval.rs` | M | S (after A1) |
| S | P0a | `src/camdeck-sitemap/**` (tracker, zones, transit, story, appearance) | L | F (after A1) |
| W | P0a | `src/camdeck-app/src/story/**`, `ui/story_card.rs`, one tap line in `detect/` | M | — |
| M | P0b | `camdeck-sitemap::{pose,model,build}`, `src/camdeck-app/src/sitemap/**`, `composition/sitemap.rs`, `ui/sitemap_view.rs`, wiring lines | L | — |
| H | P0c | helper `depth`/`segment` subcommands, `composition/map_helper.rs`, `composition/model_download.rs` | L | — (after eval gate and O1) |
| E | P1 | `src/camdeck-app/src/sitemap/sweep.rs` + glue to ADR-0046 scan modules | M | after ADR-0046 S5 |
| G | P2 | `sitemap/explore.rs`, `ui/settings_sitemap.rs` | M | after E trusted and O7 |
| X | P3 | `docs/research/3d-spike.md` only | S | after E |

S and M share the `camdeck-sitemap` crate: S creates it and owns its story modules; M adds new
modules only (`pose.rs`, `model.rs`, `build.rs`) and one `mod` line each in `lib.rs`.

---

### Task A1: `camdeck-geo` crate, estimates and camera model

**Files:**
- Create: `src/camdeck-geo/Cargo.toml`, `src/camdeck-geo/src/lib.rs`, `src/camdeck-geo/src/estimate.rs`, `src/camdeck-geo/src/camera.rs`
- Modify: workspace `Cargo.toml` (members)
- Test: `#[cfg(test)]` in each file

**Interfaces:**
- Produces:
  - `pub struct Estimate<T: CovOf> { pub value: T, pub cov: T::Cov, pub source: Source }`; `f32` → variance `f32`, `[f32; 2]` → `[[f32; 2]; 2]`
  - `pub enum Source { Auto(Method), OwnerSet, Default }`; `pub enum Method { VanishingPoint, PersonHeight, DepthPrior, SharedFeatures, Transit }`
  - `pub enum ConfidenceLabel { Rough, Fair, Good }`; `impl Estimate<f32> { pub fn relative_sigma(&self) -> f32; pub fn label(&self) -> ConfidenceLabel }` (Rough > 30 %, Fair 10-30 %, Good < 10 %)
  - `pub struct PinholeCamera { pub f_px: f32, pub cx: f32, pub cy: f32, pub k1: f32, pub k2: f32, pub height_m: f32, pub tilt_rad: f32, pub roll_rad: f32 }`
  - `impl PinholeCamera { pub fn undistort(&self, px: [f32; 2]) -> [f32; 2]; pub fn distort(&self, px: [f32; 2]) -> [f32; 2]; pub fn image_to_ground(&self, px: [f32; 2]) -> Option<[f32; 2]>; pub fn ground_to_image(&self, g: [f32; 2]) -> Option<[f32; 2]>; pub fn range_error_per_px_m(&self, range_m: f32) -> f32 }`

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn image_to_ground_roundtrips() { /* f=1400, 1920x1080, k1=-0.2, k2=0.05, h=3.0, tilt=30°: ground_to_image(image_to_ground(p)) ≈ p within 1e-2 px for 20 points below the horizon */ }
#[test] fn distortion_roundtrips() { /* undistort(distort(p)) ≈ p within 1e-2 px over the frame */ }
#[test] fn above_horizon_is_none() { /* pixel above the horizon → None */ }
#[test] fn range_error_matches_spec() { /* h=3, f=1400: ≈0.024 m at 10 m, ≈0.149 m at 25 m (±20 %); f=300 (416 px detector): ≈0.69 m at 25 m (±20 %) */ }
#[test] fn labels() { /* relative sigma 0.35 → Rough, 0.2 → Fair, 0.05 → Good */ }
```

- [ ] **Step 2:** `cargo test -p camdeck-geo` → FAIL (crate missing).
- [ ] **Step 3:** Implement. `range_error_per_px_m = R² / (f · h)`; undistort by fixed-point iteration (≤ 10 steps).
- [ ] **Step 4:** `cargo test -p camdeck-geo` → PASS; `cargo deny check licenses` → ok.
- [ ] **Step 5:** Commit `feat(geo): estimates and camera model with distortion`.

### Task A2: homography and RANSAC (owned here; `camdeck-pano` depends on it)

**Files:** Create `src/camdeck-geo/src/homography.rs`, `src/camdeck-geo/src/ransac.rs`.

**Interfaces:**
- Produces: `pub struct Homography(pub [[f64; 3]; 3])` with `fn from_points(pairs: &[([f32; 2], [f32; 2])]) -> Option<Homography>` (DLT, ≥ 4 pairs, normalised), `fn apply(&self, p: [f32; 2]) -> Option<[f32; 2]>`; `pub fn ransac<M, S>(samples: &[S], min: usize, fit: impl Fn(&[S]) -> Option<M>, err: impl Fn(&M, &S) -> f32, thresh: f32, iters: u32, seed: u64) -> Option<(M, Vec<usize>)>` (model, inlier indices; deterministic for a seed).

- [ ] **Step 1: Tests** `homography_from_4_exact_points`, `ransac_homography_with_30pct_outliers_recovers_within_0_5px`, `ransac_is_deterministic_for_seed`, `degenerate_collinear_points_return_none`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(geo): homography and RANSAC`.

### Task A3: tilt/roll from lines, height from people, occupancy grid

**Files:** Create `src/camdeck-geo/src/calib.rs`, `src/camdeck-geo/src/grid.rs`.

**Interfaces:**
- Produces:
  - `pub struct Segment { pub a: [f32; 2], pub b: [f32; 2] }`
  - `pub fn tilt_roll_from_lines(lines: &[Segment], cam: &PinholeCamera) -> Option<(Estimate<f32>, Estimate<f32>)>` (vertical vanishing point via `ransac`)
  - `pub fn height_from_people(cam: &PinholeCamera, people: &[([f32; 2], [f32; 2])]) -> Option<Estimate<f32>>` (foot, head px; person-height prior mean 1.7 m, σ 0.1 m)
  - `pub enum Cell { Unknown, Ground, Obstacle }`; `pub struct OccupancyGrid { pub cell_m: f32 /* 0.25 */, … }` with `fn mark(&mut self, cam: u8, cell: (i32, i32), kind: Cell)`, `fn seen_by(&self, cell: (i32, i32)) -> u32` (bitmask), `fn blind_spots(&self) -> Vec<BlindSpot>`
  - `pub struct BlindSpot { pub id: u32, pub cells: Vec<(i32, i32)>, pub centroid_m: [f32; 2], pub area_m2: f32 }`
  - `pub struct PackedGrid { pub w: u32, pub h: u32, pub kinds: Vec<u8>, pub cams: Vec<u32> }` with `From<&OccupancyGrid>` and back

- [ ] **Step 1: Tests** `tilt_from_synthetic_lines_within_1deg` (tilt 32°, 5 % outlier lines), `tilt_error_2deg_gives_about_7m_at_25m` (pins the spec's sensitivity number via `image_to_ground`), `height_from_20_people_within_10pct` (h = 3.1 m, ±2 px noise), `height_from_1_person_is_rough`, `no_lines_returns_none`, `blind_spot_between_two_cones` (4 m gap → one blind spot ≈ gap area ±10 %), `no_blind_spot_outside_extent`, `obstacle_shadow_is_unknown`, `packed_grid_roundtrip`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(geo): self-calibration and occupancy grid`.

### Task A4: pairwise placement solve

**Files:** Create `src/camdeck-geo/src/solve.rs`.

**Interfaces:**
- Produces: `pub struct Similarity2 { pub tx: f32, pub ty: f32, pub yaw: f32, pub scale: f32 }`; `pub enum PairEvidence { SharedPoints(Vec<([f32; 2], [f32; 2])>), Transit { exit_a: [f32; 2], dir_a: f32, entry_b: [f32; 2], dir_b: f32, seconds: Vec<f32> } }`; `pub fn solve_layout(cams: usize, evidence: &[(usize, usize, PairEvidence)]) -> Vec<Option<Estimate<[f32; 2]>>>` (camera 0 at origin, +y along its home yaw; `None` = unlinked).

- [ ] **Step 1: Tests** `shared_points_recover_pose_within_0_5m` (30 points, 10 % outliers), `transit_only_recovers_within_5m` (12 walk-throughs at 1.3 ± 0.2 m/s), `solve_leaves_unlinked_pair_without_evidence` (3 cameras, evidence only 0-1 → camera 2 is `None`), `transit_position_cov_is_not_round` (cov along the walk direction > across).
- [ ] **Steps 2-5:** fail → implement (RANSAC similarity; transit distance = median speed × median time along exit/entry directions; weighted least squares) → pass → commit `feat(geo): pairwise camera placement`.

### Task F1: synthetic yard (`camdeck-geo` feature `synth`)

**Files:** Create `src/camdeck-geo/src/synth/mod.rs`, `synth/yard.rs`, `synth/walkers.rs`; add feature `synth` to `Cargo.toml`.

**Interfaces:**
- Consumes: `PinholeCamera`, `OccupancyGrid`.
- Produces: `pub struct Yard { pub cameras: Vec<(PinholeCamera, [f32; 2], f32 /* yaw */)>, pub obstacles: Vec<Polygon>, pub truth: Truth }`; `pub fn yard(seed: u64) -> Yard`; `pub fn walk(yard: &Yard, seed: u64, people: usize, minutes: f32, fps: f32) -> Vec<SynthDetection>` (`SynthDetection { cam: usize, t_s: f32, rect: [f32; 4], class: SynthClass, track_truth: u32 }`, box noise ±2 % and 5 % dropouts); `pub fn ground_frame(yard: &Yard, cam: usize) -> SynthFrame` (line segments + person boxes, no pixels).

- [ ] **Step 1: Tests** `yard_is_deterministic_for_seed`, `walkers_emit_at_requested_fps` (1 and 5 fps), `truth_has_transit_times_and_blind_spot_crossings`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `test(geo): synthetic yard generator`.

### Task S1: `camdeck-sitemap` crate and per-camera tracker

**Files:** Create `src/camdeck-sitemap/Cargo.toml`, `src/lib.rs`, `src/tracker.rs`; modify workspace `Cargo.toml`.

**Interfaces:**
- Produces: `pub struct ViewKey { pub camera: CameraKey, pub view: View }`, `pub enum View { Home, Preset(u8) }`, `pub struct CameraKey(pub String)` (canonical key string, opaque); `pub struct Det { pub rect: [f32; 4] /* normalised */, pub class: Class, pub score: f32 }`; `pub struct Tracker` with `fn update(&mut self, dets: &[Det], t: Instant) -> Vec<TrackEvent>`; `pub enum TrackEvent { Started { id: TrackId, at: [f32; 2] }, Ended { id: TrackId, at: [f32; 2], heading: f32, class: Class } }`.

- [ ] **Step 1: Tests** `constant_velocity_walker_is_one_id` (30 frames at 2 fps), `crossing_walkers_keep_ids` (OC-SORT-style re-association after a 3-frame occlusion), `ended_has_heading_within_10deg`, `tracks_wiped_after_10_minutes` (fake clock +601 s → tracker empty).
- [ ] **Steps 2-5:** fail → implement (constant-velocity Kalman in image space, two-stage high/low-score association) → pass → commit `feat(sitemap): per-camera tracker`.

### Task S2: zones and transit model

**Files:** Create `src/camdeck-sitemap/src/zones.rs`, `src/transit.rs`.

**Interfaces:**
- Produces: `pub struct Zone { pub id: ZoneId, pub centre: [f32; 2], pub radius: f32, pub kind: ZoneKind /* Entry | Exit | Both */, pub count: u32 }`; `pub struct ZoneLearner` with `fn observe(&mut self, view: &ViewKey, ev: &TrackEvent)`, `fn zones(&self, view: &ViewKey) -> &[Zone]`; `pub struct TransitModel` with `fn learn(&mut self, a: ZoneId, b: ZoneId, seconds: f32)`, `fn state(&self, a: ZoneId, b: ZoneId) -> PairState` where `pub enum PairState { Learning { k: u32, n: u32 }, Ready { window_s: (f32, f32) /* p10, p90 */, overdue_after_s: f32 /* p95 + 5 s */, share: f32 } }`; `pub const LEARN_N: u32 = 20`.

- [ ] **Step 1: Tests** `zones_cluster_track_ends` (3 doors on synthetic image → 3 zones), `zones_keyed_by_view` (Home and Preset(1) never share zones), `learning_until_n` (19 transits → `Learning { k: 19, n: 20 }`, 20 → `Ready`), `window_is_p10_p90`, `overdue_after_p95_plus_margin`, `histogram_has_no_time_of_day` (serialised `TransitStats` has no timestamp field).
- [ ] **Steps 2-5:** fail → implement (Ellis/Makris-style clustering; space-time KDE for pair linking per Javed) → pass → commit `feat(sitemap): zones and transit model`.

### Task S3: story filter, sink states and appearance

**Files:** Create `src/camdeck-sitemap/src/story.rs`, `src/appearance.rs`.

**Interfaces:**
- Consumes: `TransitModel`, `TrackEvent`, `ZoneId`.
- Produces: `pub enum Node { Zone(ZoneId), BlindSpot(u32), LeftSite, Indoors, StandingStill }`; `pub struct StoryEngine` with `fn on_end(&mut self, view: &ViewKey, ev: &TrackEvent, hist: Option<&Hist>) -> StoryId`, `fn on_start(&mut self, view: &ViewKey, ev: &TrackEvent, hist: Option<&Hist>) -> Option<(StoryId, LinkReason)>`, `fn tick(&mut self, t: Instant) -> Vec<Story>`, `fn pause_camera(&mut self, cam: &CameraKey)`; `pub struct Story { pub id: StoryId, pub from: CameraKey, pub toward: Option<CameraKey>, pub state: StoryState, pub top: Vec<(Node, Likelihood)> }`; `pub enum StoryState { Learning { k: u32, n: u32 }, Expected { window_s: (f32, f32) }, Overdue, Arrived, Paused /* camera moved */, Ended }`; `pub enum Likelihood { Likely, Possible }`; `pub struct AppearanceStore` (`fn put(&mut self, id: TrackId, h: Hist)`, `fn wipe_older_than(&mut self, d: Duration)`, `pub enabled: bool`), `Hist` neither `Serialize` nor `Debug`.

- [ ] **Step 1: Tests** `forward_filter_conserves_mass_with_sinks`, `quiet_pair_drifts_to_sinks_not_blind_spot` (no arrival after 3× window → `LeftSite`/`Indoors` outrank any blind spot), `likelihood_is_ordinal` (no `f32` in `Story`'s public fields), `ambiguous_reentry_is_not_linked` (two exits 1 s apart, same class, appearance off → no link, story says "a person"), `appearance_breaks_tie_when_enabled`, `appearance_never_serialises_or_debugs` (`static_assertions::assert_not_impl_any!(Hist: Serialize, Debug)`), `appearance_wiped_after_10_min`, `story_ends_after_10_min`, `paused_camera_produces_no_expectations`.
- [ ] **Steps 2-5:** fail → implement (HMM forward step per tick over zones + sinks; blind-spot nodes added when M provides them) → pass → commit `feat(sitemap): story filter and ephemeral appearance`.

### Task W1: detection tap and story wiring (P0a)

**Files:** Create `src/camdeck-app/src/story/mod.rs`, `story/wire.rs`; modify `detect/worker.rs` (one call to the tap before the class filter and the preset-area filter), `app.rs` and `state.rs` (one line each).

**Interfaces:**
- Consumes: `StoryEngine`, `Tracker`, `ZoneLearner`, `AppState::area_canonical`.
- Produces: `pub fn tap(cam: DeviceId, view: View, dets: &[Detection], t: Instant) -> Msg` (`Msg::Story(StoryMsg::Dets { .. })`); `pub fn update(s: &mut StoryState, m: StoryMsg) -> Vec<StoryEffect>`; `StoryEffect::Notify(StoryText)` only when setting `story_alerts` is on (default off, O4).

- [ ] **Step 1: Tests** `tap_sees_people_when_alert_class_is_vehicle`, `tap_sees_people_outside_preset_detection_area`, `twins_share_one_story_key` (LAN + cloud twin → one `CameraKey`), `under_2fps_marks_camera_degraded`, `story_never_written_to_alarm_history` (no `AlarmEffect` emitted), `story_alerts_off_by_default`, `no_mcp_tool_reads_story` (MCP tool list contains no story/map tool).
- [ ] **Step 2-4:** fail → implement → pass; `git diff --stat` shows ≤ 3 lines each in `state.rs`, `app.rs`, ≤ 5 in `detect/worker.rs`.
- [ ] **Step 5:** Commit `feat(story): detection tap and story wiring`.

### Task W2: story card and schematic camera graph (P0a UI)

**Files:** Create `src/camdeck-app/src/ui/story_card.rs`.

**Interfaces:** Consumes `Vec<Story>`; draws the card per spec §7.6 and a schematic graph (cameras as nodes, learned links as edges, no metres).

- [ ] **Step 1: Tests** (egui_kittest): `learning_shows_k_of_n`, `expected_shows_window_range` (text contains "in 20-35 s" style range, no single number), `overdue_wording_is_ordinal` (contains "likely" or "possible", no `%`), `paused_shows_camera_moved`, `unlinked_pair_says_between_a_and_b`, AccessKit labels on cards.
- [ ] **Steps 2-5:** fail → implement with theme tokens → pass → commit `feat(ui): tracking story card`.

### Task M1: poses and site files

**Files:** Create `src/camdeck-sitemap/src/pose.rs`, `src/model.rs` (+ `mod` lines in `lib.rs`).

**Interfaces:**
- Produces: `CameraPose`, `PoseState { Known(CameraPose), Unknown { since }, Revalidating }`, `SiteFile`, `LearnedFile`, `OwnerEdit` exactly as spec §8.4 (`grid: PackedGrid`, `origin`, `scale: Estimate<f32>`); `pub const SITE_VERSION: u32 = 1`; `pub fn to_bytes(&self) -> Vec<u8>`, `pub fn from_bytes(b: &[u8]) -> Result<Opened<Self>, FileError>` where `Opened { file, read_only: bool }` (I/O stays in `composition/sitemap.rs`).

- [ ] **Step 1: Tests** `roundtrip_v1`, `unknown_fields_are_kept_on_roundtrip`, `newer_version_opens_read_only`, `edits_anchored_to_viewkey_survive_rebuild` (`OwnerEdit::CameraHeight(3.0)` → after rebuild height source `OwnerSet`), `files_have_no_tracks_or_appearance` (serialised JSON has no `track`, `hist`, timestamp-per-crossing keys), `rekey_on_canonical_change` (old key in a twin group → new canonical key).
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sitemap): poses and site files`.

### Task M2: PTZ invalidation and re-validation

**Files:** Create `src/camdeck-sitemap/src/pose_watch.rs`; `src/camdeck-app/src/sitemap/mod.rs`, `sitemap/wire.rs`.

**Interfaces:**
- Consumes: `PoseState`, `StoryEngine::pause_camera`, `detect` `scene_jump`.
- Produces: `pub fn on_ptz(s: &mut PoseState, cause: MoveCause /* Manual | ScheduledPreset(u8) | TapToPoint */, t: Instant)`; `pub fn on_settled(s: &mut PoseState, view: View, matches_reference: bool)`; app side forwards `Msg::Ptz`, scheduled `GotoPreset` and tap-to-point.

- [ ] **Step 1: Tests** `ptz_move_sets_pose_unknown_and_pauses_story`, `preset_recall_revalidates_on_reference_match`, `no_match_stays_unknown_until_build`, `settle_waits_for_scene_jump_or_10s`, `zone_learning_paused_while_unknown`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sitemap): PTZ pose invalidation`.

### Task M3: Build-map state machine, effects and one question

**Files:** Create `src/camdeck-sitemap/src/build.rs`, `src/camdeck-app/src/composition/sitemap.rs`; modify `app.rs`, `state.rs` (one line each).

**Interfaces:**
- Produces: `pub enum BuildState { Idle, Capturing, Analysing { done: usize, of: usize }, Draft, Asking(Question), Ready, Failed(String) }`; `pub fn update(s: &mut BuildState, m: BuildMsg) -> Vec<BuildEffect>`; `BuildEffect { GrabStills { cam: CameraKey, n: u8 /* 5 */, spacing_s: u16 /* 20 */ }, Analyse(CameraKey), Solve, Save, DeleteStills, Ask(Question) }`; `pub fn pick_question(site: &SiteFile) -> Option<Question>`; `pub enum Question { CameraHeight { cam: CameraKey, guess_m: f32 }, KnownDistance { a: CameraKey, b: CameraKey, guess_m: f32 } }`. `composition/sitemap.rs` grabs main-stream stills, writes atomically, deletes stills after build.

- [ ] **Step 1: Tests** `build_flow_reaches_ready_without_helper`, `no_ptz_effect_in_p0` (exhaustive match: no `BuildEffect` moves a camera), `build_skips_night_frames`, `picks_scale_question_when_scale_is_rough`, `no_question_when_all_good`, `at_most_one_question_per_build`, `skip_keeps_auto_value`, `stills_deleted_after_build_and_on_cancel`, `atomic_write_leaves_old_file_on_crash` (fake fs fails between write and rename).
- [ ] **Steps 2-5:** fail → implement → pass; `git diff --stat` ≤ 3 lines each in `state.rs`, `app.rs` → commit `feat(sitemap): build-map flow`.

### Task M4: site map view

**Files:** Create `src/camdeck-app/src/ui/sitemap_view.rs`; modify the map tab host to add `[Areas] [Site map]` (≤ 10 lines; `ui/map2d.rs` unchanged otherwise).

**Interfaces:** Consumes `SiteFile`, `Vec<Story>`, `BuildState`, `PoseState`s. Draws grid, cones, named blind spots, stories on the map, question card (§7.3), empty state (§7.1), edit tools (§7.7), optional overlay image.

- [ ] **Step 1: Tests** (egui_kittest): `empty_state_shows_build_map_button`, `draft_shows_ranges_not_bare_numbers` (e.g. "~18 m, ±3 m"), `question_card_has_yes_change_skip`, `unknown_pose_camera_drawn_greyed`, `zero_idle_repaints`, AccessKit labels on cameras and blind spots.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(ui): site map view`.

### Task F2: evaluation binary and eval gate

**Files:** Create `src/camdeck-app/src/bin/map_eval.rs` (`required-features = ["dev-eval"]`).

- [ ] **Tests / output:** `map_eval --synthetic <seed>` prints transit-interval coverage, false "overdue" per hour, handoff precision/recall, camera position error (m), yaw error (°), height and scale error (%), overlap precision/recall, blind-spot top-1 hit rate. `--clips <folder>` reads owner recordings from a local path in argv, never from the repo. Test `eval_is_deterministic_for_seed`.
- [ ] **Gate:** the first numbers go to the coordinator. They decide (a) whether P0c (lane H) is needed, and (b) with the owner, whether story alerts (O4) may be offered. Commit `test(sitemap): evaluation binary`.

### Task H1: helper `depth` / `segment` subcommands (P0c; only if the eval gate says so, after O1)

**Files:** in the ADR-0046 helper crate: `src/depth.rs`, `src/segment.rs`, protocol additions; `src/camdeck-app/src/composition/map_helper.rs`, `composition/model_download.rs`.

**Interfaces:**
- Protocol v1 additions (JSON lines): `Depth { req: u64, frame: PathBuf }` → `DepthResult { req, ground_scale: Estimate<f32>, obstacles: Vec<[f32; 2]> }`; `Segment { req, frame }` → `SegmentResult { req, ground_mask_rle: Vec<u32> }`.
- `pub trait MapHelper { fn depth(&self, frame: &Path) -> Result<DepthResult, HelperError>; fn segment(&self, frame: &Path) -> Result<SegmentResult, HelperError>; }`; `ProcessMapHelper` (spawn on demand, below-normal priority, 120 s timeout, kill on cancel, exit when idle 60 s); `HelperError { NotInstalled, Crashed, Timeout, Protocol(String) }`.
- `pub fn download_map_model(m: &ModelManifest, dest: &Path, fetch: &dyn Fetch) -> Result<PathBuf, DownloadError>`; `ModelManifest { url, sha256, bytes, licence }`; size ≤ 400 MB.

- [ ] **Step 0 (spike):** load the O1 model on `tract` CPU; record load time, inference time and peak RAM (≤ 1.5 GB) in the PR. Stop and report if it does not fit.
- [ ] **Step 1: Tests** `protocol_roundtrip_all_messages`, `helper_crash_falls_back_to_tracks_only`, `helper_timeout_cancels`, `not_installed_keeps_build_working`, `temp_folder_swept_on_start`, `hash_mismatch_deletes_file`, `non_permissive_licence_refused`, `oversize_refused`, `no_download_without_click`.
- [ ] **Step 2-4:** fail → implement → pass; lane gate adds `cargo tree -p <helper> -e normal | grep -E 'reqwest|hyper|ureq'` → no output.
- [ ] **Step 5:** Commit `feat(map-helper): depth and segment subcommands`.

### Task E1: P1 sweep feeds the map (after ADR-0046 S0-S5)

**Files:** Create `src/camdeck-app/src/sitemap/sweep.rs`.

**Interfaces:** Consumes ADR-0046 `ScanController`, `camdeck-pano` panorama output. Produces `BuildEffect::StartSweep { cam }` only after `Msg::OwnerApprovedSweep { cam, session }`; runs §9.1-9.4 on the panorama.

- [ ] **Tests** (`FakePtzCamera`, open-loop error ±5°, backlash 2°): `sweep_needs_session_approval`, `mcp_cannot_start_sweep`, `budget_15_moves_5_min`, `app_wide_40_per_hour`, `detector_event_aborts_sweep_and_parks`, `sweep_caused_motion_does_not_abort`, `recording_start_aborts_sweep`, `active_story_blocks_sweep`, `measured_rotation_corrects_open_loop_error` (angle table error < 1° after fit), `alerts_suppressed_on_scanning_camera`, `approval_dialog_mentions_vendor_alerts_and_sd`. Commit `feat(sitemap): owner-approved sweep widens map`.

### Task G1: P2 scheduled exploration (after E trusted, owner opt-in, O7)

**Files:** Create `src/camdeck-app/src/sitemap/explore.rs`, `src/camdeck-app/src/ui/settings_sitemap.rs` (not `ui/settings.rs`).

- [ ] **Tests** `off_by_default`, `needs_standing_per_camera_opt_in`, `only_in_quiet_hours`, `skipped_if_event_in_last_10_min`, `daily_cap_60_per_camera`, `stays_inside_p1_pan_range_and_outside_exclusions`, `frontier_view_chosen_first`. Commit `feat(sitemap): scheduled exploration`.

### Task X1: P3 3D spike (throwaway)

Offline experiment on saved P1 panoramas with MIT/Apache models only; write findings to
`docs/research/3d-spike.md`. No product code merged.

---

## Owner gates

1. ADR-0064 accepted (before any lane).
2. O1 depth model and its download URL, after the model-card and training-data licence check
   (before H1; only if the F2 gate says P0c is needed).
3. O4 "overdue / possibly in blind spot" notifications stay map-only until F2 numbers are accepted.
4. O7 P2 daily cap, default 60 moves per camera per night (before G1).
5. O8 background detection for mapped cameras that are not on screen (default No; changes W1).
6. Real-camera sessions per spec §12 (owner walks, read-only stills, tape-measure height, recorded
   clips, one real sweep per camera), each asked through the coordinator first.
