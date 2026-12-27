# ADR-0064: Spatial site map and blind-spot tracking

- Status: Accepted (owner, 2026-12-09: O1 depth model only after its weights and training-data licences check out; O4 overdue cue on the map only; O7 at most 60 moves per camera per night; O8 background detection off by default with a per-camera switch; every real-camera trial asked for separately). Amended 2026-12-13 by ADR-0078: phase order, decisions 10 and 11, story default. Amended 2026-12-23: PTZ cameras scan by themselves for the 2D map
- Date: 2026-12-09
- Design: [spatial map design](../superpowers/specs/2026-12-09-spatial-map-design.md)
- Plan: [spatial map plan](../superpowers/plans/2026-12-09-spatial-map.md)

## Context

The owner has a few PTZ cameras (two EZVIZ H8c class today) over a large yard with many blind
spots, and wants three things: more information from those cameras, detection and prediction of
movement through the blind spots, and cameras that learn the site by themselves with PTZ and build
a 2D map (3D later).

What exists:

- [ADR-0060](0060-camera-areas.md): an abstract area sketch (`ui/map2d.rs`), logical units, no
  metres, no geometry from the cameras. It also defines the canonical camera of a LAN/cloud twin
  group (`AppState::area_canonical`, `AppState::physical_camera_groups`).
- [ADR-0046](0046-ptz-panorama-scan.md) (accepted, not implemented): safe owner-started PTZ
  panorama scans with an out-of-process stitcher helper.
- `detect/`: YOLOX person / vehicle / animal detections per camera at 416 px input;
  `detect/track.rs` is display-only box smoothing; `detect/worker.rs` reports `scene_jump`.
- EZVIZ and Imou PTZ are open loop (no position read back); only ONVIF reports `position()`.

Owner answers (Q-23): the tracking story is the goal and the map is the backdrop (Q1); the map must
be drafted **automatically from the cameras** with zero required input, a one-tap scale fix and
hand edits as optional tools, an imported image only as an overlay, no satellite tiles (Q2, Q5c);
only owner-started sweeps under ADR-0046 budgets now, scheduled quiet-hour exploration later (Q3);
appearance features RAM-only with a 10-minute wipe and a setting to turn them off (Q4); 3D is a
research spike (Q5a); heavy work in an opt-in helper with an optional MIT/Apache model download of
100-400 MB (Q5b).

Since the story is the goal, it can start in **image space** (zones and travel times between
cameras) before any metric map exists. Metric accuracy from a single camera at 20-25 m is tens of
percent until measured, so the map must not be a prerequisite for the story.

## Decision

1. **Auto-draft first.** One "Build map" action. Peeper estimates per camera the ground plane,
   tilt, height and coverage; per camera pair the overlap and the relative placement; and the area
   extent. Every value carries a confidence and its source (auto, owner, default). When unsure,
   the UI asks **one** skippable question, never a form.
2. **Phases.**
   - P0a: the tracking story in image space (per-camera tracker, learned entry/exit zones,
     transit-time windows per camera pair, overdue, sink states), no camera moves, no helper.
   - P0b: the metric draft from the cameras' current views (ground plane, height/tilt, cones,
     occupancy, placement, named blind spots, one question, edit tools), no camera moves, no
     helper. **Build map works without the helper.**
   - P0c: the opt-in helper with depth and segmentation, built **only if** the P0b evaluation
     shows the draft is not good enough.
   - P1: owner-approved panorama sweep (ADR-0046) to widen the draft.
   - P2: opt-in scheduled exploration in owner-set quiet hours.
   - P3: offline 3D spike.
3. **Geometry is classic and pure.** A new pure crate `camdeck-geo` holds the camera model with
   lens distortion, ground homographies, vanishing points, robust fits, **RANSAC and homography
   (owned here; ADR-0046's `camdeck-pano` depends on it)**, the occupancy grid and a `synth`
   feature with a synthetic yard for tests. Height and scale come from people of known height
   range, then from straight lines, then from the depth prior (P0c), then from an optional owner
   tap. Cross-camera placement comes from shared features when views overlap and from pedestrian
   transit (time + direction) when they do not. Rotation-only PTZ gives panoramas, not depth.
4. **Logic in pure crates, thin wiring in the app.** A new pure crate `camdeck-sitemap` holds the
   tracker, zones, transit model, story filter, ephemeral appearance, poses, file formats and the
   build state machine. The app gets thin `story/` and `sitemap/` modules, effects in
   `composition/`, and a `ui/sitemap_view.rs`. peeper.exe stays under its 125 MB budget.
5. **One helper binary.** Depth and segmentation are new subcommands (`depth`, `segment`) of the
   ADR-0046 helper next to `stitch`, under ADR-0046's rules (child process, versioned JSON lines,
   timeout, kill on cancel, no network code, never opens cameras, exits when idle). It starts on
   `tract` CPU; a faster backend is a later option.
6. **Poses per view, invalidated by PTZ.** Poses and zones are keyed by (canonical camera, view),
   where view is home or a preset; the camera key is ADR-0060's canonical twin key. Any manual PTZ,
   scheduled preset move or tap-to-point sets the pose to unknown; it is restored only after the
   view settles and matches the stored reference still. While unknown, the camera's story pauses
   with "camera moved".
7. **Detection tap.** The story reads detections before the class filter and the per-preset
   detection-area filter, at ≥2 fps per mapped camera. In P0 only cameras already decoded and
   detected feed it (background detection for hidden cameras is owner question O8).
8. **Models.** Only models whose code, **weights and training data terms** allow redistribution
   under MIT / Apache-2.0 / BSD. First candidate: Depth Anything V2 Metric-Outdoor Small, subject
   to a model-card and training-data (including Virtual KITTI) check; MoGe-2 ViT-S as the
   alternative; else no P0c. Non-commercial models (DUSt3R, MASt3R, UniDepth, Depth Pro 2) are
   excluded. Downloaded only on an owner click, to the data folder, from a pinned URL with a
   SHA-256 pinned in the release manifest the same way as ADR-0057 pins release assets. Re-ID
   models trained on Market-1501 or DukeMTMC are not used.
9. **Privacy.** Everything local.
   - Appearance vectors (colour histograms) and tracks live in RAM for at most 10 minutes and are
     never written, logged or synced; the appearance type is neither `Serialize` nor `Debug`.
     Fresh-install loading enables appearance matching; existing installs keep their value.
     There is no separate Settings switch for `story_appearance` (amended 2026-12-27).
   - Story text is never written to the alarm history.
   - No MCP tool or agent reads tracks, stories, appearance or the map; none of it is synced.
   - `site.json` holds geometry only; `learned.json` holds aggregates only (zones, transit
     histograms without time of day, height sums, owner edits). Both are written atomically and
     tolerate unknown fields.
   - Tracks outside the owner-marked boundary are dropped.
   - Build stills are deleted after the build and the helper temp folder is swept on every start;
     scan images follow ADR-0046 masking.
10. **PTZ safety.** ADR-0046 budgets and aborts, plus:
    - an explicit owner approval per session for every real P1 move; no MCP or agent start;
    - abort on any detector event on that camera not caused by the sweep and on any recording
      start; never while an event is recorded or a story involving that camera is active;
    - park at home; Peeper's alerts suppressed on the scanning camera, and the approval dialog
      says that vendor push alerts and SD-card recording cannot be suppressed;
    - P2 uses a **standing per-camera opt-in** with quiet hours. This amends ADR-0046 requirement 1
      (per-session approval) for P2 only. P2 is off by default, stays inside the P1-approved pan
      range and outside exclusion sectors, and has a daily cap (O7).
11. **Honesty.**
    - The UI shows ranges and confidence ("~18 m, ±3 m"; "rough / fair / good"), never bare
      precise numbers.
    - Likelihood is ordinal ("likely", "possible"), never a percentage.
    - A camera pair shows "learning (k of N)" until it has enough transits (N starts at 20).
    - The story model includes sink states (left the site, went indoors, standing still), so it
      does not force every missing person into a blind spot.
    - "Overdue / possibly in blind spot" notifications stay off (map-only) until transit-interval
      coverage, measured on recorded and synthetic scenes, is acceptable to the owner (O4).

## Consequences

- P0a and P0b are useful without any camera moving, without ADR-0046 being built and without any
  model download.
- Map accuracy is metre-level near the cameras and tens of percent at 20-25 m until measured; it
  improves with people walking through. With no traffic between two cameras they stay unlinked
  rather than guessed.
- The ADR-0046 helper grows two subcommands instead of a second helper binary. A model download
  (P0c only) adds release and licence work: manifest hash and model-card and training-data audit.
- Two new pure crates (`camdeck-geo`, `camdeck-sitemap`); `camdeck-pano` (ADR-0046) depends on
  `camdeck-geo` for RANSAC and homography rather than owning them.
- `ui/settings.rs`, `app.rs` and `state.rs` get one-line wiring only; logic lives in the new crates
  and modules.
- The site map sits next to ADR-0060's area sketch and changes neither its file nor its areas. It
  reuses ADR-0060's canonical twin key and may later suggest areas through the existing
  suggestion flow.
- Amends ADR-0046 requirement 1 for P2 only (standing per-camera opt-in).
- 3D stays research; no 3D UI is promised.

## Alternatives considered

- **Draw-first** (site-map mockups' earlier recommendation): rejected by the owner; kept as an edit
  tool.
- **Imported image as base**: kept as an optional overlay only.
- **Full 3D reconstruction first**: zero-baseline PTZ, little overlap and non-commercial models make
  it unfit as a product path; P3 spike only.
- **Satellite tiles**: rejected; Peeper never fetches them.
- **A second helper binary for vision**: rejected; one helper with subcommands keeps one process
  protocol, one release artefact and one set of safety rules.
- **Metric map before the story**: rejected; the story works in image space first and the map is
  the backdrop (Q1).

## Addendum 2026-12-10: one map screen

The site map no longer sits behind a second view of the area sketch. ADR-0070 merges both into one Map screen: the sketch before a build, the site canvas with the areas drawn as zones after it. The site file, the build and the map data are unchanged. Where this ADR says the site map sits next to the area sketch, read it as two phases of one screen.

## Addendum 2026-12-10: P1 panorama sweep in the app

P1 is built as an opt-in step before Build map. The owner decided that the map uses PTZ to sweep when the camera can.

- **Flow.** A "Sweep PTZ cameras first" checkbox sits under Build map. It shows only when a camera passes the scan feature's `can_scan` (PTZ with at least two saved positions) and starts unticked each session. Each camera's plan is the scan dialog's default plan, with home at the first saved position. Ticked, Build map sends the session approval if none was given yet, then `SitemapMsg::SweepThenBuild(plans)`. `sitemap/sweep.rs` runs the scans one at a time, each through the scan feature's own approved `Start`, so the ADR-0046 budgets, aborts, alert quieting and masking apply unchanged. The map never sends a PTZ command itself. The scan reducer calls back into the sweep when a scan finishes; after the last one the still build starts.
- **Reach.** Each finished scan gives a `PanReach` (`camdeck-sitemap::model::reach`): the yaw range of the stitched frames, relative to the pose of the frame taken at the home position (0 when no frame was placed there). The range's `Estimate` gives the label. It is good when at least 90 % of frames were placed and the scan was not cut by its budget, fair from 60 %, and rough below that. Fewer than two placed frames, or a range of zero or over 360°, gives no reach. Reaches are stored in `SiteFile.reach` by canonical camera, follow a camera rekey, and are dropped for cameras not on the map. The side panel shows them rounded to 10° with the label.
- **Fallback.** A refused start, an aborted scan or a failed stitch skips the remaining sweeps and builds from stills, with a one-line reason (no camera, refused, stopped early, no usable range). A shutdown during a sweep starts no build. Cancel stops the running scan and the build.
- **Not done in this step.** No pan-range wedge on the canvas, only the side-panel line. The reach does not yet widen the ground estimate or the cones. Using it for placement belongs to the panorama viewer and click-to-point work. Detector events on the scanned camera follow ADR-0046: only the camera's own sweep-impossible alarms abort, and Peeper's own detection does not abort a sweep. This narrows item 10's "abort on any detector event" until the story can tell sweep-caused motion apart.

## Amendment 2026-12-13: ADR-0078

[ADR-0078](0078-2d-map-automatic-calibration.md) (accepted 2026-12-13) changes four parts of this ADR for the 2D map. The text above is kept as the record.

- **Phase order (decision 2).** Autonomy no longer comes last. For the 2D map the build order is ADR-0078's slices S0 to S8: an honest screen, transit persistence, prediction, live facing and the PTZ scan, notification pictures, then blind spots and placement. Prediction comes before PTZ because it needs no camera movement and no consent. 3D (P3) stays paused until 2D is complete.
- **PTZ wording (decision 10).** The approval is one tap per PTZ camera per scan, in the scan card on the Map, not one approval per session. There is no standing opt-in: P2's standing per-camera opt-in with quiet hours is not taken, so ADR-0046 requirement 1 holds for the map without the P2 exception. A camera is scanned once; a re-scan is only offered, never started. ADR-0046 budgets, aborts, masking, alert quieting and park are unchanged.
- **Percent rule (decision 11).** "Likelihood is ordinal, never a percentage" is replaced. A camera pair with at least 20 transits shows a rounded percentage and a time range, the nominal 80% window (for example "At least 8 in 10 arrive within 12-25 s"). A pair below 20 shows "Learning k of 20" with no number. The rule applies per pair.
- **Story default.** On a fresh install only, `story_tracking` and `story_appearance` are on for cameras that are already decoded and running detection. Existing installs keep their values. One Map toolbar switch turns the prediction layer off. Background detection for hidden cameras (O8) stays off by default. (The original decision is amended below.)

## Amendment 2026-12-23: PTZ cameras scan by themselves (ADR-0078)

The approval wording of decision 10, and the "PTZ wording" item of the 2026-12-13 amendment, no longer apply to the 2D map. [ADR-0078](0078-2d-map-automatic-calibration.md) section 4 replaces them: PTZ cameras that are due scan by themselves while the Map screen is open. The rest of decision 10 still applies, including no start by an agent or MCP tool, the aborts, the park and the alert quieting. Its check "not while a story involves the camera" is still not built.

## Amendment 2026-12-27: prediction defaults and window wording

- **Defaults.** The earlier story-default text applies only to a fresh install, where the data folder is missing or empty. Existing installs keep their saved values. The Map prediction setting defaults to on. `story_appearance` has no Settings switch.
- **Window wording.** A pair with at least 20 transits shows a rounded percentage and a whole-second window, worded "At least 8 in 10 arrive within 12-25 s". Before 20 transits it shows "Learning k of 20".
