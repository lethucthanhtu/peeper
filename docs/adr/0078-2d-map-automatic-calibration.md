# ADR-0078: 2D map: automatic calibration and the target 2D view

- Status: Accepted 2026-12-13 (owner decisions 1 to 7 below, all A); amended 2026-12-14 (the 2D map rebuild, see the amendment at the end); S1b (section 6a) implemented 2026-12-21 (the config-reset wipe path does not apply: the app has no config reset); amended 2026-12-22 (the 2D map ships in release builds, see the amendment at the end); amended 2026-12-23 (PTZ cameras scan by themselves while the map is built, section 4); amended 2026-12-24 by [ADR-0088](0088-map-auto-scan-setting.md) (a setting switches the automatic scan of section 4 off); amended 2026-12-27 (the time window wording and its score, and Confirm and Change for Field of view and Reach, see the amendment at the end)
- Date: 2026-12-13
- Supersedes: ADR-0070 decision 2 (area sketch before a build) and ADR-0075 (sketch walls) for the Map screen; ADR-0068 decision 4 (asking the heading); ADR-0069's "row of unlinked cameras" drawing
- Amends: ADR-0046 requirement 1 (who may start a scan), ADR-0064 (phase order, decision 10 PTZ wording, decision 11 percent rule, story default), ADR-0060 (areas become labels), ADR-0056 and ADR-0046 picture-source rules (owner decision 2 is yes)
- Builds on: ADR-0046, 0064, 0067, 0070, 0071, 0073 (footprint estimator only; 3D stays paused), 0074

All paths are relative to the repo root.

## Context

Owner story, 2026-12-13: 3D waits until 2D is complete. Peeper must:
- tell by itself whether each camera is inside or outside;
- turn PTZ cameras and use notification pictures to build the map;
- ask no calibration question and place items exactly;
- show a top-down view with each camera's position, FOV, current facing and blind spots;
- draw a predicted path (an object seen on cam1, where it goes next).

The owner says 2D is "not what I pictured" after many rounds.

Why the rounds missed (W21 research):
- Autonomy was sequenced last. ADR-0064 put auto PTZ, inside/outside and prediction behind plumbing.
- The product asks. Heading (ADR-0068), height, distance and the inside/outside card patch what monocular tracking cannot see.
- There are two map concepts: an abstract sketch (1000 x 650 units) and a metric site map. They are still two phases on one screen.
- No mockup of the target was ever made. Rounds were judged by tests and numbers, not by screenshots.
- Placeholders look like results: a default 90 deg HFOV (`src/camdeck-app/src/sitemap/analysis.rs:13`), "placed in a row 6 m apart", an empty canvas with dots.

### Baselines (measured; the source is named for each)

Placement and blind spots:
- Source: ADR-0067, Results table. Command `map_eval --synthetic 1 --seeds 5`.
- Aggregation: each value is the mean over cameras for one seed, then the mean of the 5 seed means (the table also prints min and max). There are no percentiles and no thresholds.
- The group is "placement, true-walker pairs and true hand-offs". That is the oracle row: it is given the true pairs, so it is a ceiling for the method, not the shipped engine.

| Row | Camera position error | Camera yaw error | Blind-spot top-1 |
|---|---|---|---|
| Oracle (true pairs and hand-offs) | 7.57 m | 29.4 deg | 36.7% |
| Shipped engine, appearance on | 8.06 m | 37.2 deg | 30.0% |
| Shipped engine, appearance off | 115.8 m | 83.9 deg | 6.7% |

Mount guess (inside/outside):
- Source: `src/camdeck-sitemap/src/mount/accuracy.rs`, run with `--nocapture`; 4000 trials per set; fixed seeds.
- Quoted from an earlier measurement that is not stored in any repo file: it decides 58.0% of clean cases at 97.8% right, and 37.3% of hard cases at 82.3%. A window showing sky is right 53% of the time. S0 re-measures these and stores them (M2D-28).

Not measured today:
- `map_eval` has no FOV, heading median or p90, inside/outside, live-heading, blind-spot IoU or recall, next-camera top-1 or 2 s ground-error metric.
- It does have story metrics (handoff precision and recall, transit interval coverage with a nominal 80% window, arrivals with a ready window, false overdue per hour; `src/camdeck-app/src/bin/map_eval/story_metrics.rs`). They run with appearance off and are reused.
- `docs/map-eval.md` documents only `--budget` and `--burn`. `--clips` is not implemented.

### Existing limits (implemented today)

- `ASK_BELOW` 0.5 (`src/camdeck-sitemap/src/mount.rs:70`) and `OVERRULES_WALL` 0.8 (`mount.rs:74`).
- `LOW_CONFIDENCE` 0.5 (`src/camdeck-app/src/ui/sitemap_view/iso/solid.rs:20`).
- Minimum blind-spot region 16 cells of 1 m (`src/camdeck-geo/src/grid/blind.rs:7`).
- `LEARN_N` 20 transits (`src/camdeck-sitemap/src/transit.rs:11`); tracks and appearance kept 600 s in RAM (`src/camdeck-sitemap/src/lib.rs:41`).
- Mount calibration test: bands from 0.5 to 1, at least 30 calls per band, slack 0.10 (clean set) and 0.20 (hard set).
- App memory budget 125 MB private working set (`tests/perf.rs`, ignored test); build budgets in `docs/map-eval.md`.
- `Config::default()` has `story_tracking`, `story_alerts` and `story_appearance` off (`src/camdeck-config/src/model.rs`). Fresh-install loading turns tracking and appearance on when the data folder is missing or empty.

Everything else in this ADR is a **proposed target**. It has a one-line rationale and no measured source.

### What exists and is reused

- Mount guess `src/camdeck-sitemap/src/mount.rs:105`. It feeds only the 3D card.
- Cones `src/camdeck-app/src/ui/sitemap_view/canvas.rs:202`. Blind spots `src/camdeck-geo/src/grid/blind.rs:29`: unknown regions, no occluders, no PTZ reach.
- Tracker, transit model and story engine. Gaps:
  - `LearnedFile` (`src/camdeck-sitemap/src/model/learned.rs`, version 1) is only used in tests; the app never writes it.
  - Sink data (left site, indoors, standing still) is not stored anywhere.
  - Tracks never reach ground metres live: `image_to_ground` (`src/camdeck-geo/src/camera.rs:166`) runs at build time only (`src/camdeck-app/src/sitemap/pairs.rs:119`).
- Scan budgets, aborts, park and masking (`src/camdeck-app/src/state/scan/`), pan-range measure, and the ONVIF pan observer.
- Stitch `locate_frame` (`src/camdeck-pano/src/stitch/locate.rs:27`): yaw within 1.5 deg and at least 25 inliers on the synthetic set; an open-loop sweep has 1.23 deg yaw error (`src/camdeck-pano/tests/stitch_synth.rs`).
- Alarm pictures: `AlarmEvent.has_picture` and a local cache `<DataDir>/toast-cache` (downscaled JPEG, at most 364 x 180). Nothing in sitemap, geo or pano reads them. The file name is a hash of the alarm id, so a file alone does not say which camera it came from; only the alarm-time effects know (section 9).

## Decision

### 1. One map concept

The Map is one metric, top-down canvas in a relative site frame: the anchor camera sits at the origin. It is always shown. Before data it shows an honest empty state and scan progress, never a sketch.
- This supersedes the sketch phase (ADR-0070 d2, ADR-0075). Areas (ADR-0060) stay as labelled zones. Section 1a lists what stays and what goes in the saved config.
- Kept: ADR-0070's single sidebar entry, ADR-0071 wall/corner placement, and the ADR-0074 pan-range measure as one input.
- Unlinked cameras go to a tray beside the map, not onto the canvas.
- **Navigation is unchanged.** The "2D map" row under Camera stays (`area_map_row` in `src/camdeck-app/src/ui/shell.rs`). Areas are shown as a zone strip above the canvas. The strip is shown in the placed, prediction off, correct, corrected, low confidence, offline and stale frames, and hidden in empty, scanning, blind spots, prediction and scan failed, to give the map more room.
- **North: decided.** The frame is relative and there is no north arrow. North is not asked and not estimated. A later ADR may add an optional "set north" edit if the owner wants one.

### 1a. Retiring the area sketch: exact fields

Persisted fields today (`src/camdeck-config/src/areas.rs`, `model.rs`, `migrate.rs`; config version 2):

| Field | Decision |
|---|---|
| `[[areas]]` `id`, `name`, `cameras` | **Stay.** Areas remain as named zones; the names are drawn as labels on the canvas. |
| `[[areas]]` `map_rect` (sketch rectangle, logical units, `MAP_WORLD_W` 1000 x `MAP_WORLD_H` 650) | **Stays readable, never written by new code.** Used only to derive the weak Inside / OnWall / Outside class (`src/camdeck-app/src/map_placement.rs`, ADR-0075). Never converted to metres. Never used for placement or scale. |
| `map_cameras` (sketch marker positions, logical units) | **Same as `map_rect`.** Readable for the weak class; never written by new code. |
| Config version and migration | **No bump, no migration.** Old builds still open the file. Physical removal of the two fields waits for a later ADR, after one release with no writes. |

Rules:
- Sketch coordinates are never treated as metres. The weak class is a prior with a small weight; it never overrules a footprint cue.
- Drag, resize and `Msg::ResetMapLayout` leave the Map screen. An owner edit of a camera position on the canvas goes to the site data (`site.json`, source `owner`), not to `map_cameras`.
- Area names, area membership suggestions and Ignore stay as they are today.

### 2. Detection pipeline per map item

**Confidence model (all items).**
- Every fact is an `Estimate`: value, covariance and source (auto, owner or default; `src/camdeck-geo/src/estimate.rs`).
- Confidence c is the calibrated probability that the value is within the gate tolerance. The calibration method is in section 5b.
- Badges: Good, Fair, Low, with the cutoffs in T1 below. They replace `mount::ASK_BELOW` and the app's `LOW_CONFIDENCE`.
- Below an item's accept line, the fact is drawn as a region or marked unknown, never as a precise point.

| Item | Evidence, strongest first | Auto-accept (no prompt) | Below the line |
|---|---|---|---|
| Inside/outside | Footprint containment weighted by pose covariance (the G fixture is defined in 5e); sky and exposure variation over the day (live frames and cached notification pictures); sketch class (weak) | At the accept line (T2): shown as fact. Between the lines: "probably" (Fair) | "Unsure" marker, never a question |
| PTZ scan | Home preset, short pulses, yaw from homography on the stitched overlap, stall = 3 stable reads or 3 low-motion pairs, then park | Range = the observed interval. Good and Fair by the share of frames placed (T8); scan not cut by the budget | No wedge drawn; "turning range unknown" |
| Notification pictures | The small picture the app saves for a notification, handed over once at alarm time with its camera id; people and vehicles masked; features registered to the camera's panorama or home view | Enough RANSAC inliers (T5) give one yaw sample | Dropped; the map says "pictures used n of m" |
| Placement, scale | Shared static ground landmarks in a robust pose graph with covariance; hand-offs and person foot points as weak links; scale from a person-height prior and shared distances | 90% radius r90 (T3); scale sigma (T4) | r90 above Fair or no anchors: tray, "not linked" |
| FOV, live heading | HFOV: ONVIF, then a lens table, then the panorama focal length. Heading: fixed cameras use the stored value; ONVIF uses pan with the measured range; open-loop cameras match the live frame to the panorama on `scene_jump`, on Peeper's own PTZ command, and on the cadence in T6 while the Map is open | HFOV: Good = known lens, Fair = panorama, Low = default (dashed). Heading: Good = match accepted and not older than the cadence | Grey "moved, unknown" cone; a stale arrow is never drawn |
| Blind spots | Ray casting on a 1 m grid. Occluders are structure edges with c at or above the Fair cutoff. Coverage is the union of cones and PTZ reach. Two grids: optimistic (pose and FOV widened by 1 sigma) and pessimistic (narrowed) | Blind = uncovered in the optimistic grid, area at or above the floor (T7), inside the site boundary | Uncovered only in the pessimistic grid: "maybe", light hatch |
| Path prediction | Section 6 | Shown with a number only when the pair has `LEARN_N` (20) transits | "Learning k of 20", dashed, no number |

**Proposed targets used above (no measured source).**

| ID | Value | Rationale |
|---|---|---|
| T1 | Good c >= 0.85, Fair 0.60-0.85, Low < 0.60 | At most 15% wrong among Good; 0.60 sits just above the existing 0.5 ask line. |
| T2 | Inside/outside accept p >= 0.80; "probably" 0.50-0.80 | Equals the existing `OVERRULES_WALL` level (0.8), so one number for "strong enough to overrule". |
| T3 | r90: Good <= 2 m, Fair <= 4 m | 2 m is about a car width; 4 m is the side of the smallest blind region today. |
| T4 | Scale: Good sigma <= 10% | A 10% scale error moves a feature 20 m away by 2 m, matching T3. |
| T5 | Notification registration: inliers >= 30 and >= 50% of matches | Start value, slightly above the 25 used on full frames in `locate_frame`. S5 re-derives it on a 364 x 180 fixture (see "Notification pictures"). |
| T6 | Live heading re-match every 60 s | PTZ cameras rarely move unseen faster. Measured by S4: about 2.4 s of CPU and 1.6 s of wall time per match, so about 4% of one core (see "Live heading of cameras without a position report"). |
| T7 | Blind-spot floor 4 m2 (today 16 m2) | A person footprint plus margin; 16 m2 hides small real gaps. Checked against false-blind area in the gate. |
| T8 | Scan Good: >= 90% of frames placed; Fair: >= 60% | The 60% Fair line comes from the ADR-0064 addendum; 90% is a proposed Good line. |

Notes that change code:
- **Inside/outside** reuses the `src/camdeck-sitemap/src/mount/lean.rs` log-odds and adds two cues: day/night variation in cached notification pictures, and footprints from the 2D build. A sky-only cue never decides (a window shows sky). A confirmed owner fact wins.
- **Footprints** come from the ADR-0073 cue estimator (pure crate). It runs in the 2D build without 3D rendering. S6 first measures its cost with `map_eval --budget`. If it is too heavy, inside/outside abstains more instead.
- **Notification pictures** follow the rules in "Notification pictures" below.
- **Coverage definition.** Coverage is the visible outdoor area divided by the outdoor area, on the optimistic grid, with cameras in their parked pose. This is the headline figure. The PTZ sweep is a second segment, shown as "+x% when PTZ turns". What is neither visible nor reachable by the PTZ sweep is "never seen". A camera that goes offline recomputes the figures, with a before and after (M2D-21).
- **Small blind remnants.** Blind regions under 4 m2 (T7) are not listed one by one. They are lumped into one row, "smaller areas: n, total m2".
- **No "Boundary / Far range" layer.** It is dropped from the map. If it is wanted later it needs its own frame and its own accuracy gate.
- **Scale and heading** cannot be observed without shared landmarks. Without them the camera stays unlinked and its cone is Low. Rotation-only PTZ is never used as a stereo baseline (ADR-0064 d3).

### 2a. Data the map displays

The mockup review found displays that the schema did not feed. These fields are added. All are proposed; each slice that draws one adds its test.

| Display | Field | Where |
|---|---|---|
| Badge on every fact | `source` (auto, owner or default), `confidence` (calibrated c), `owner` flag (true once the owner confirms or changes the fact) | `site.json`, on each `Estimate` (`src/camdeck-geo/src/estimate.rs`) |
| Scale text | scale sigma and its level (Good "+/-10%", Fair "+/-30%", Low "scale unknown", bar hidden); the tooltip says "1 sigma" | `site.json` |
| Blind-region rows | region id and area in m2, with the T7 floor and the count of smaller areas | derived from the grids; not stored |
| Coverage figures | areas of the outdoor polygon, of each camera's visible polygon and of the PTZ reach polygon, from the grids | derived; not stored |
| "Before" coverage when a camera goes offline | recompute with that camera masked | derived live; not stored |
| Prediction rows | per-pair `count`, per-sink counts and the source total | `learned.json` (section 6a) |
| Arrival time range | the `bins` histogram of the pair; a range longer than 300 s is clipped, and the card says so | `learned.json` |
| Scan progress after a restart | frames kept and frames taken for the last scan | `site.json` (per camera, counts only) |
| "Pictures used n of m" | accepted and rejected counts | `site.json` (section 9) |

Decimal numbers on the map go through one formatter: a comma in Vietnamese, a dot in English, a thin space before the unit.

### 3. Automatic by default

**"No questions" means no calibration prompts.** Calibration facts are never asked. Two other things can still appear, and they are not calibration questions:
- **A scan in progress** (section 4): a progress line with a Stop button. It asks nothing.
- **Consent to a new use of stored data** (owner decisions 2 and 3).

Rules:
- The build starts by itself once cameras are live. PTZ cameras that are due are scanned first (section 4); the build itself only reads pictures. It runs again when the camera set changes, or at 10:00 when the stills were taken at night (existing `daylight.rs`). The "Build map" click, the sweep checkbox and every build question go away.
- Every fact carries a badge (Good/Fair/Low plus source) with a "why" tooltip. Correction is optional and takes one tap: Confirm or Change on the badge (Field of view and Reach too, see the amendment of 2026-12-27). An owner edit becomes source `owner` and wins.
- **Never asked (calibration prompts):**
  - heading, or "which way it looks";
  - height, or distance between cameras;
  - inside/outside;
  - scale, or north;
  - whether a camera is PTZ, or its pan range in degrees;
  - area membership (suggestions above the line apply silently; Ignore stays as undo);
  - wall or building outlines;
  - any required text field.
- A skipped or unanswered fact never blocks or degrades the map.
- A camera moves only for the scan of section 4, which starts only while the Map screen is open.

### 4. PTZ scan policy

**Decided (owner decision 1 as changed on 2026-12-23; it replaces "one tap per camera per scan").** Every PTZ camera that can be scanned turns by itself while the map is built. There is no consent step and no setting.

**When a scan starts**
- Only while the Map screen is open, and only from the map's own start. The 10:00 retry, timers, agents and MCP tools never start one.
- A camera is due when it has no scan record. After a technical failure it is tried at most twice more, each time at least 20 hours after the last attempt.
- A finished scan is never repeated by itself; a re-scan is only offered. A scan that the owner stopped, or took over by moving that camera, is not repeated by itself either.
- The camera must pass the start checks of ADR-0046: it is live, it is not recording, Eco is off, no other scan runs, and the move budget has room. It must also have a saved position, because that is where it returns to. A camera without PTZ or without a saved position never moves.

**While it runs**
- One camera at a time. The Map shows the camera, the progress and a Stop button.
- A camera that is refused, fails or is cut short does not hold back the others: the next due camera is scanned, then the map is built. A refusal before the first move leaves no record, so the camera is due again the next time the Map opens.
- Stop, or any manual PTZ command, ends the whole pass. The map is then built from stills, and cameras not reached yet wait for the next time the Map opens.
- Leaving the Map screen lets the current camera finish and return to its home position. No further camera starts until the Map is open again.
- The budgets, aborts, masking, alert quieting and park of ADR-0046 apply unchanged (`src/camdeck-app/src/state/scan/`).

**The scan record**
- `<DataDir>\sitemap\scans.json` keeps, per camera: the state, the time, the number of attempts, the number of moves, and whether the camera confirmed its return.
- It is written before the first move and again at the end. If it cannot be read or written, no camera moves by itself.
- A record still open after a crash or an exit counts as a failed attempt. If the return was not confirmed, the camera is sent home once, the next time the Map is open, under the same start checks. A manual PTZ command on that camera cancels this.
- If the user cancelled a scan the map started, the camera stays recorded as declined even when the app exits before the scan has finished stopping, so it is not scanned again by itself.

**What is not guaranteed**
- A camera's reply to "return home" is an acknowledgement, not proof that it arrived. Until the return is confirmed, the heading is drawn as unknown.
- **What confirms a return.** After the stitch, a live picture is located on the finished panorama. It confirms the return when its yaw is within 1.5 degrees of the home frame's yaw (wrapped to -180..180), with at least 25 matched points. If it is further off, one more picture is taken about 4 s later and its answer is kept, because the camera may still have been turning. A pitch more than 5 degrees from the home frame counts as not located. If the stitcher did not place the home frame there is no reference, so nothing is confirmed. The answer alone is never proof. A picture is used only when it differs from one taken just before it, so a stream that has stalled on an old picture proves nothing.
- **How long the check may take.** The first picture is taken 4 s after the camera answered at the earliest. Grabbing one picture may take 3 s, masking it 3 s and locating it 20 s. The whole check, with its second look, ends after 90 s; without an answer by then, nothing is confirmed.
- **What is recorded.** `parked` is `true` for a confirmed return, `false` for a failed command or a picture that shows another place, and unknown when nothing could be located or compared. An answered home command still counts as the one try of the crash rule above, so after a scan that ended, the next opening of the Map does not move the camera again. That is recorded only when the scan ends, after the check: a crash or an exit while the check runs leaves the record open, and the next opening of the Map sends the camera home once more. A cancelled scan has no panorama and is never proven.
- **Accuracy.** The thresholds were measured on synthetic pictures only (`locate_frame`, section "What exists and is reused"); no real camera has been measured.
- The check "not while a story involves the camera" (ADR-0064 decision 10) is still not built.
- Vendor apps may push motion alerts while a camera turns. Peeper cannot stop those; the progress line says so for cloud cameras.

Options not taken:
- A (taken 2026-12-13, replaced 2026-12-23): one tap per camera per scan.
- B: a standing per-camera opt-in, quiet hours only, at most 60 moves per camera per night (ADR-0064 O7). It would also need a move ledger that survives a restart.
- C: no camera movement at all; live frames and cached notification pictures only.
- D: a scan on every build. A camera is scanned once, not on each build.

### 4a. Live heading of cameras without a position report

A camera that reports its position is never matched by picture; its pan gives the heading. The others are followed like this.

- **Which cameras.** The camera can turn, its newest finished scan has a panorama, and the stitcher placed the home frame of that scan. Without a placed home frame there is no reference, and none is assumed.
- **Order.** One camera at a time: first a camera whose return after a scan is not confirmed, then one whose heading is unknown, then the one with the oldest match.
- **When.** 60 s after the last match (T6). After a PTZ command from Peeper or a scene jump, 10 s later, so that the picture has settled; a move that goes on counts from its stop. A move whose stop never came is looked at after 60 s.
- **How long a match counts.** 3 minutes from the moment its picture was asked for. After that the heading is unknown until the next match. A move or a scene jump makes it unknown at once, and a match whose picture was asked for before the move is dropped.
- **Heading.** The heading stored for the home position plus the turn from the home frame to the live picture, wrapped to 360 degrees. Only a picture at home, by the yaw and pitch rule of section 4, also confirms the return after a scan.
- **After a failure.** A match that takes longer than 60 s in all, or that crashes, is given up and counts as a failure too. The camera waits 60 s, then twice as long each time, up to 10 minutes. A match resets this. A scan that can never answer is not asked again until the Map is reopened or the camera is scanned again.
- **The stream.** It is opened for the picture only, for at most 5 s, and is closed before the helper starts. A picture is used only when it differs from one taken just before it. The next match waits until the one before it, also one that was ended early, has deleted its picture.
- **When it does not run.** The Map is closed, the window is hidden, Eco is on, or a scan, a build, a pan measurement or a send-home runs or waits. If one of these begins, the match ends and its stream is closed, at once in most cases and within 5 seconds in all. With no camera to follow there is no timer, no stream and no helper.
- **What Stop means.** Stop on the Map holds what moves a camera. Matching moves none, so it goes on after Stop.
- **Cost.** Measured with the release helper on synthetic 2560 x 1440 pictures (Intel Core i5-13600K): a panorama of 12 frames takes 1.6 s of wall time (at most 2.0 s) and 2.4 s of CPU (at most 2.8 s) with about 210 MB of memory; 14 frames, the most the helper accepts, take 2.1 s and 3.0 s. A picture that does not match costs the same. At one match a minute that is 4 to 5% of one core. Opening the stream and masking people and vehicles are not included.
- **Limits.** The scan does not store the zoom it was made at, so a camera that was zoomed since is not recognised as such; its picture either fails to match or gives a less exact heading. No real camera has been measured.

### 5. Evaluation plan and accuracy gates

#### 5a. Three ways to measure

| Class | What it is | What it can prove | What it cannot prove |
|---|---|---|---|
| G | Geometry-only synthetic yards (`src/camdeck-geo/src/synth/yard`, `yard3d`). They give truth structures, occluders, camera truth, person tracks (foot and head 3D points) and projected edges. They render **no pixels**. | Placement, heading, FOV, footprints, blind spots, prediction, calibration of geometric confidence. | Anything that needs an image: sky, exposure, picture registration. |
| I | Deterministic image fixture. Seeded renderer in the style of `src/camdeck-pano/tests/common` (synthetic panorama, noise, vignette). S0 extends it (M2D-32) to render a day/night variation, a window showing sky, and a 364 x 180 downscaled JPEG. The I runner and its CI job are in 5d. | Inside/outside image cues, notification-picture registration, live heading match. | Real lighting and real lens behaviour. |
| R | Locked, consented real-clip set from the owner's own cameras. Frozen before any tuning; stored outside the repo; deleted after scoring unless the owner keeps it. | A sanity check. It is not a gate. | A general accuracy claim (one site). |

Pass rule for a G or I gate:
- Seeds: all 120 held-out seeds. They are disjoint from the tuning seeds.
- Pooling: per-camera (or per-case) values are pooled over seeds. Minimum pooled sample: 100 cameras, or 200 decided cases for a rate. If the 120 seeds give fewer, add seeds, not tolerance.
- Statistic: the one-sided 95% bootstrap bound must meet the gate (upper bound for an error, lower bound for a rate). Median and p90 are reported next to the mean.
- Resampling unit: the bootstrap resamples whole (seed, camera) clusters, not single cameras, because the replicates of one camera in one seed share the same truth and are not independent (S0 implementation, 2026-12-14).
- A row passes only if its abstention cap also passes.
- A gate the method cannot reach goes back to the owner. It is never lowered silently.

R check rule: at least one run per accepted slice that touches that item, with the owner's permission for that trial and the owner present. Every fact shown Good must be right. Any Good fact that is wrong opens a defect before the slice is called done.

#### 5b. How "calibrated probability" is calibrated

- Method: reliability bands, extending `src/camdeck-sitemap/src/mount/accuracy.rs`. Bands are 0.1 wide from the item's lowest shown confidence to 1. Per band, the promise is the mean confidence, and the outcome is the share within tolerance.
- Minimum samples: 30 outcomes per band (as today). Adjacent bands under 30 are merged. A band that cannot reach 30 in the pooled set is reported as "no evidence", and its facts may not be badged Good.
- Fit: a raw score is mapped to confidence by a monotone fit (pool-adjacent-violators) on the tuning seeds, at least 200 outcomes per item. With fewer, the item is capped at Fair.
- Check on held-out seeds: every band has observed >= promise - 0.10, and the mean gap across bands (ECE) is <= 0.05 with at least 200 outcomes.
- The mount test today uses slack 0.10 on the clean set and 0.20 on the hard set. Asking 0.10 on both is a **proposed target**: Good badges must stay honest on hard cases. If the hard set cannot reach it, hard-set facts are capped at Fair.

#### 5c. Gates

All gate values are **proposed targets** unless a baseline is shown. Rationale: each target is the smallest accuracy that makes the item look right on a map the owner would read (1.5 m is about a cone-icon width at fit zoom, 10 deg about a visible arrow error). None has a measured source yet.

| Metric | Class | Proposed gate | Abstention cap | Sample and pass rule | Baseline |
|---|---|---|---|---|---|
| Inside/outside, right among decided (footprint cue) | G | >= 95% clean, >= 90% hard; calibration per 5b | undecided <= 20% clean, <= 40% hard | 5a rule; >= 200 decided | Mount guess 97.8% / 82.3% at 58% / 37% decided (earlier measurement; S0 re-measures) |
| Inside/outside, sky and exposure cue, window-sky case | I | not worse than the footprint-only result; sky alone never decides | same caps | 200 rendered cases, half with a window showing sky | window-sky 53% (earlier measurement) |
| Camera XY error | G | median <= 1.5 m, p90 <= 3 m | unlinked <= 20% | 5a rule over cameras | 7.57 m mean, oracle row |
| Heading error | G | median <= 10 deg, p90 <= 20 deg | unknown <= 20% | 5a rule | 29.4 deg mean, oracle row |
| FOV edge error | G | <= 5 deg | Low-FOV cameras <= 25% | 5a rule | none |
| Live heading, matched | I | <= 5 deg; wrong by > 15 deg while shown Good <= 2% | unknown after a move <= 30% | 200 rendered moves | none |
| Notification registration | I | yaw sample within 5 deg of truth for accepted pictures; false accept <= 2% | accepted share reported, no cap | 200 rendered pictures at 364 x 180 | none |
| Blind spots (regions >= T7 floor) | G | IoU >= 0.70, recall >= 0.80, false-blind area <= 10% | "maybe" area <= 25% of blind area | 5a rule over seeds | none |
| Blind-spot top-1 (existing metric) | G | >= 60% | n/a | existing `map_eval` mean over 5 seeds, then the 5a rule | 36.7% oracle row |
| Next camera, per pair with >= 20 transits | G | top-1 >= 70%; the time window covers 70-90%: the 70% floor is scored on the window the app shows, the 90% ceiling on the unrounded window (amendment 2026-12-27) | "learning" pairs reported | transits from the live pipeline over 120 seeds; >= 200 transits | story metrics exist (coverage), top-1 does not |
| 2 s ahead, Good-pose camera | G | median ground error <= 1.5 m | no prediction <= 30% | 5a rule over track points | none |
| Cost | G | peak RAM inside the 125 MB app budget (heavy work in the helper); CPU and wall time per `docs/map-eval.md` | n/a | `map_eval --budget` | build budgets in `docs/map-eval.md` |

The 120-seed count, the pooled sample sizes and the abstention caps are also **proposed targets**.

#### 5d. How the gates run (S0 delivers this; nothing is enforced before it)

Today there is no executable gate. `map_eval --synthetic` prints metrics and asserts nothing; `--clips` is not implemented; `--budget` and `--burn` are separate checks (`src/camdeck-app/src/bin/map_eval/args.rs:71-92`, `main.rs:84-119`). S0 builds the harness; no later slice may cite a gate that S0 has not made executable.

- **G runner.** A new `map_eval --gates` mode. It runs the metrics of M2D-28 to M2D-30 on the 120 held-out seeds (M2D-31), applies the 5a pass rule, and prints one row per gate: class, n, mean, median, p90, 95% bound, abstention rate, baseline and PASS, FAIL or NOT BUILT. It exits non-zero on any FAIL. The S2 prediction runner currently uses the first 20 seeds instead (see the 2026-12-27 amendment).
- **I runner (the image-fixture runner).** Built on the M2D-32 renderer and run from the same `--gates` command, so one command prints both classes. The renderer sits in a feature-gated module (feature `fixture`, off in the app build), so `map_eval` and `cargo test` share it. This placement is proposed; S0 may move it if the crate graph needs it.
- **CI.** One job runs `map_eval --gates` in release mode on every change to the sitemap, geo, pano or app map code, and nightly on main. It is seeded and CPU only: no camera, no network, no real clips. If S0 measures the I gates above 10 minutes (proposed limit), they move to the nightly job. A slice that touches an I item must then run them locally and attach the output before it is called done.
- **R is never in CI.** It follows the R check rule in 5a.
- **NOT BUILT never passes.** A gate whose metric does not exist yet prints NOT BUILT. A slice cannot claim a gate that prints NOT BUILT.
- **Which slices have accuracy gates.** S2 (prediction), S3 (FOV), S4 (live heading, I), S5 (registration and day/night cue, I), S6 (blind spots) and S7 (placement). S1 and S1b have none: S1 is checked by screenshots and UI tests, S1b by the tests in 6a.

#### 5e. Footprint-containment fixture (class G, no pixels)

M2D-29 builds this from `yard3d` truth (`src/camdeck-geo/src/synth/yard3d/schema.rs`) and the case construction already in `src/camdeck-sitemap/src/mount/accuracy.rs`.

- **Label.** `CameraTruth.mount` of the yard. `Indoor` is inside, `Outdoor` is outside. `OnWall` is scored in its own row (right = any answer on the true side, or abstain) and is not in the right-among-decided rate. `Unknown` is excluded. The label never depends on any perturbed input below.
- **Observable.** Per camera: the estimated position with its covariance, and the estimated structure footprints. The cue is p_in, the probability that a point drawn from the position estimate falls inside a building footprint (analytic or fixed-seed Monte Carlo, 2000 draws). Decided inside at p_in >= T2, outside at p_in <= 1 - T2, else undecided.
- **Clean set.** Footprints are the true `StructureTruth` buildings. The position is truth plus Gaussian noise with sigma drawn from {0.3, 1, 3} m (as `accuracy.rs`), and the reported covariance is that sigma squared, so it is honest.
- **Hard set.** Equal parts (20% each), each built by changing one input of a clean case:
  - no footprint: the structure list is empty;
  - wrong footprint: the true outline scaled 0.6-1.4 and shifted 2-5 m in x and up to 3 m in y, still reported with high confidence;
  - on a wall: the true position lies on a building outline, so the label is `OnWall`;
  - unlinked: the position is a made-up point in a 40 m x 30 m box, covariance 36 m2, source Default;
  - no wall cue: the yard's `HardCase::NoWall` camera (`wall_cue_visible` false), whose footprint is dropped.
- For every hard kind except "on a wall", the label stays the true `Indoor` or `Outdoor` mount.
- **Reproducible.** Every perturbation is drawn from a seeded generator keyed on the yard seed and a fixed salt per hard kind. The 120 held-out seeds plus the 5a pooling rule apply; the pooled hard set must hold at least 200 decided cases.
- **Out of scope here.** Sky and exposure cues need pixels and belong to class I.

### 6. Prediction drawn as geometry, visible by default

- **Within a view:** the existing constant-velocity track, 0.5-2 s ahead, projected to site metres with `image_to_ground` and the camera pose. It is hidden when the pose is Low. Putting `image_to_ground` on live tracks is new work in S2.
- **Across cameras:**
  - A corridor band runs from the exit point to the expected next camera's entry zone and widens with time. It is drawn only between cameras that are placed. For unlinked cameras the chip shows beside the camera in the tray, with no geometry.
  - Chips show the time window (p10-p90, for example "8-15 s") and the share (Likely >= 0.5, Possible >= 0.15, top 3, using the existing filter).
  - Sinks are drawn: left site, indoors, standing still, "maybe in the blind spot near X". Never "must be".
- **The v1 corridor is a straight chord; v2 follows walked cells.** v2 stores counts of ground points per 1 m cell, with no time or id, and routes along them. It starts only if v1 misses the gate.
- **Learning prerequisite.** All cross-camera prediction needs learned data that survives a restart. That is a separate slice, S1b (section 6a), and S2 depends on it.
- **Visible by default (owner decision 3, amended 2026-12-27).** Fresh installs turn `story_tracking` and `story_appearance` on for cameras that are already decoded and running detection; existing installs keep their values. The `[map] prediction` setting defaults to on. One Map toolbar switch turns the whole prediction layer on or off (within-view and across cameras). When the switch is off, the Map shows "Prediction is off", the panel explains it, and the counts keep running. `story_appearance` has no Settings switch.
  - Options not taken: B (`story_tracking` only, no appearance across cameras, top-1 measured with appearance off) and C (both off until the owner turns them on).
- **The 20-transit rule applies per pair, not per camera.** A pair below 20 transits shows "Learning k of 20", dashed, with no number, even when another pair of the same camera has enough.
- Rounded percentages follow owner decision 4: a rounded percentage plus a time range shows only when the pair has n >= 20; before that the map shows "Learning k of 20". This amends ADR-0064 decision 11. The time range is the nominal 80% window with its ends rounded outward to whole seconds, written as "At least 8 in 10 arrive within 12-25 s" (amendment 2026-12-27).
- **No identity path persists:**
  - Tracks and appearance vectors stay in RAM for 600 s (`src/camdeck-sitemap/src/lib.rs:41`).
  - `learned.json` holds aggregates only (section 6a), with no id and no time of day.
  - No MCP tool reads any of it.

### 6a. Transit persistence and learning (slice S1b)

Why it is a separate slice: today `LearnedFile` is only written by tests, nothing writes sinks, and tracks are not turned into transits against a saved file. Prediction without this would restart from zero every launch.

**Schema.** `<DataDir>/sitemap/learned.json`, `LEARNED_VERSION` 1 to 2 (`src/camdeck-sitemap/src/model/learned.rs`):

| Part | Content |
|---|---|
| `zones` (existing) | Per camera view key: zones. |
| `transits` (existing) | Per zone pair a, b: `bins` of 1 s counts (300 bins) and `count`. |
| `sinks` (new) | Per exit zone: counts for `left_site`, `indoors`, `still`, `blind`. |
| `cells` (new, optional, v2 corridor only) | Counts of ground points per 1 m cell. Written only if the v2 corridor is built. |
| Forbidden | Person or track ids, appearance vectors, timestamps, time of day, pictures. |

- A v1 file reads as v2 with empty new parts. A newer version opens read-only (existing rule).
- Writes are atomic (temp file, then rename) and debounced: at most once per minute and once on exit.
- Confidence counts are the existing `count` against `LEARN_N`; no separate store.

**Opt-out and wipe.**
- Turning `story_tracking` off wipes the RAM state and deletes `learned.json`.
- A "Forget learned paths" action on the Map toolbar deletes the file and resets the RAM aggregates.
- Removing a camera drops its zones, pairs and sinks. A config reset deletes the file.
- No existing wipe function covers the file today; it is new work. PRIVACY.md is updated in the same slice (owner decision 3 is recorded).

**Tests and acceptance.**
- Round trip; a v1 file reads as v2; a newer version opens read-only.
- A schema test lists the allowed keys and fails on any id, timestamp or time-of-day field.
- Restart: a synthetic walk through the live pipeline (Tracker, then StoryEngine, then the saver) writes the file; a reload gives the same counts and the same top-1 answer.
- Acceptance uses **real transitions** produced by that pipeline, not hand-built `TransitStats`.
- Sinks: a walker who leaves the site, enters a door or stands still increments the right sink; none of them creates a transit.
- Confidence: a pair at 19 transits shows "Learning 19 of 20"; at 20 it shows the number.
- Wipe: switch off, Forget and camera removal each remove the data, checked on disk.

### 7. Build order: thin vertical slices

Each slice ships visible Map behaviour and is compared with its mockup frames. The owner's headline items come before precision work. **Decided order:** honest screen, then persistence, then prediction, then live facing and PTZ, then notification pictures, then blind spots and placement. Prediction comes before PTZ because it needs no camera movement and no consent.

Each claim below is limited to what the slice's prerequisites support.

| Slice | Ships (visible) | Depends on | Visible claim, limited to | Mockup frames |
|---|---|---|---|---|
| S0 | Design approval (the 13-frame mockup, kept outside the repo, this ADR and the feature list). Tool-only work that delivers the executable harness (section 5d): `map_eval --gates` (G thresholds, exit code), the image-fixture runner (I), the seed list and bootstrap, and the CI job. No product UI change | none | Nothing in the app changes. Before S0's harness runs in CI, no later slice may cite an accuracy gate | all 13 |
| S1 | One canvas, scale bar, zoom/pan/fit, label halos, badges, tray, no calibration prompts, inside/outside label from the existing guess, the anchored popover and the Undo toast. The Map screen has no Flat/3D toggle and no Build again button | S0 | Positions are drawn as the current build gives them, with badges. No claim of metre accuracy. Inside/outside is "Unsure" unless the existing guess has data. S1 is done only when its frames (index, empty, placed, e-low, correct, correct-done) pass the output check against the mockup | index, empty, placed, low confidence, correct, corrected |
| S1b | Transit persistence and learning (section 6a). No visible change except a "Forget learned paths" action | S0 | Learned paths survive a restart; nothing identifying is stored | none |
| S2 | Predicted path on the map, sinks, within-view ground prediction. On by default; tracking and appearance are on only for fresh installs. One toolbar switch turns the layer off | S1, S1b | Corridors only between placed cameras; chips elsewhere. Within-view metres only when the pose is Fair or better (few cameras before S7) | prediction, prediction off |
| S3 | Lens FOV, live facing for fixed and ONVIF cameras, "moved" state | S1 | FOV from the lens or panorama; open-loop facing waits for S4 | placed, offline, stale |
| S4 | PTZ scan card, PTZ wedge, live-frame heading match for open-loop cameras | S3 | PTZ cameras scan by themselves while the Map screen is open (section 4); no scan starts without it | scanning, scan failed |
| S5 | Notification-picture intake (the toast's own saved copy, used once at alarm time), day/night cue for inside/outside | S1, S3, fixture result (see below) | Pictures saved while the feature is on; older cache files are not used; "pictures used n of m" | placed |
| S6 | Footprints and walls, blind spots with occluders, "never covered" vs "covered when the PTZ turns" | S1, S3 (S4 for PTZ reach) | Blind areas respect walls with c at or above Fair; others are "maybe" | blind spots |
| S7 | Landmark pose graph, person-height scale, uncertainty ellipses | S1, S6 | Cameras with shared landmarks only; others stay in the tray | placed |
| S8 | Real-site acceptance (R check): one field test in the owner's yard after S7, owner present and asked first | all above | A report, not a general claim | all |

S0 delivers the executable harness (section 5d) before any later slice relies on a gate. Until then the gate values are proposals and no slice may call one passed. S1 and S1b have no accuracy gate (see 5d). All seven owner questions are answered (Owner decisions below), so no slice waits for an owner answer. S5 still waits for its fixture result and for the `PRIVACY.md` change.

### 8. Definition of done = looks like the approved mockup

- **S0 is design approval only.** The mockup has 13 frames: 7 main states (empty, scanning, placed with badges, blind spots, prediction, correct, corrected), 5 edge states (prediction off, scan failed, low confidence, offline, stale) and an index page. It is the approval artifact and is kept outside the repo. No implementation slice starts before the S0 harness exists.
- The mockup uses a seeded, messy demo site, not three tidy cameras. A frame title says "(proposed: ...)" for anything the code does not have yet.
- A slice is done only when QC has compared build screenshots with the mockup frames, using the same demo site, sizes, theme and language. Required elements, positions, legend and badge states must match, and the slice's gates must pass.
- The screenshot harness lives in the repo as test-only code behind the `map-shots` feature (`ui/sitemap_view/shots/`). It ships in no build. The demo site is a test fixture. The steps are in `docs/design/map2d-output-check.md`.
- **New toast actions.** The mockup adds three `ToastAction` variants to the existing set in `src/camdeck-app/src/ui/toast_action.rs`: "Retry from here", "Reconnect" and "Re-scan Gate cam".
- **Frame to slice.** index S1; empty = S1 layout; it has no consent card since 2026-12-23; scanning S4; placed S1 and S3; blind spots S6; prediction S2 (after S1b); prediction off S2; scan failed S4; low confidence S1; offline S1 and S3; stale S3; correct S1; corrected S1.
- Reports to the owner go through the story items one by one: position, FOV, facing, blind spots, path, automatic inside/outside, automatic PTZ, no calibration prompts. Never a component list.

### 9. Notification pictures

Rules (owner decision 2 = A):
- **Use the toast's own saved copy only.** The copy is a file in `<DataDir>/toast-cache` (named `sha256(alarm_id)[..8].jpg`, at most 364 x 180, JPEG quality 80). The toast path already fetches the picture for the notification. The map never calls `Events::picture` (`src/camdeck-core/src/traits.rs:430`) itself and never fetches anything from a vendor or cloud. Add an architecture test that the map crates do not import that call.
- **How a picture is tied to a camera, without keeping alarm ids.** The file name is a hash of the alarm id, so the file alone does not name a camera, and there is no index. The camera is known only at alarm time: `Effect::FetchToastPicture` and `Effect::ShowPreviewToast` carry `device_id`, `alarm_id` and the time label, and write the file through `save_toast_image` or `save_toast_preview` (`src/camdeck-app/src/composition/mod.rs:1298-1385`, `src/camdeck-app/src/notify_toast.rs:99-180`). So intake happens only there:
  - when the save returns a path, the effect hands `(device_id, saved path, alarm time)` to the map helper. The alarm id is not passed;
  - the helper reads that file once, registers it, updates the per-camera numbers below and drops the tuple;
  - no new index and no file-to-camera table on disk; the map never scans `toast-cache`;
  - files already in the cache at start-up, or saved while the feature was off, are never used (no backfill), because nothing says which camera they came from;
  - if one device id covers several cameras and the alarm does not name a channel, the picture is dropped. S5 checks the alarm model for this.
- **Retention of the association:** in memory only, in a queue of at most 8 pending pictures (the oldest is dropped), until registration ends, normally seconds. Nothing of it survives a restart and nothing of it is logged.
- **What is deleted:** nothing new. The existing pruning stays: at most 300 files and 7 days (`MAX_TOAST_IMAGES`, `MAX_TOAST_IMAGE_AGE`, `prune_toast_cache_at_startup`). Deleting a picture after processing is not allowed: the notification still points at the file.
- **What is not stored:** pixels, thumbnails or any feature set that can rebuild a picture.
- **What is stored, per camera:** yaw samples (degrees, count capped at 50, no timestamps), a count of accepted and rejected pictures, and mean brightness in 4 day-parts (night, dawn, day, dusk). The alarm time is used in memory to pick the day-part and then dropped. These go to the site data (`site.json`), not to `learned.json`.
- **Masking:** people and vehicles are masked before registration, as for build stills.
- **PRIVACY.md:** the row "Alarm pictures" says only that small copies are kept for notifications and deleted at start. It changes in the same slice as the code (S5). The new text says the map reads each copy once, on this PC, when it is saved, and keeps per-camera numbers only.
- **Feasibility risk:** 364 x 180 may be too small for the T5 registration. S5 starts with the image-fixture test (M2D-32) at that size. If it fails, S5 is limited to the day/night cue or dropped, and the result is reported back to the owner.

## Consequences

- One map and one coordinate world. The sketch drag tools leave the Map screen; moving a camera on the canvas stays as an optional owner edit stored as site data.
- The `src/camdeck-app/src/ui/map/` sketch code, the heading/height/distance question cards and the 3D inside/outside card are removed or reduced to badges. Config keeps the old sketch fields readable (section 1a).
- `LearnedFile` starts being saved, aggregates only, with a wipe path. The story default flips to on (owner decision 3).
- New pure code: relocalisation in the helper, a landmark pose graph, a visibility grid and flow cells (v2). New `map_eval` metrics and asserted thresholds. A new image fixture renderer (test code).
- Monocular geometry may not reach the placement gate. Then cameras stay unlinked with ellipses. That is honest but looks less complete; the owner decides.
- Per-camera heading cannot be observed without landmarks, so some cameras will show Low cones.
- Gates mix synthetic geometry, a rendered fixture and one real yard. Image cues can pass on the fixture and still fail on real light; the R check only catches that on one site.
- The 3D lane stays paused and untouched, apart from reusing its estimator.

## Alternatives considered

- **Keep the sketch and the site map as two phases and add features.** Rejected: this is root cause 5.
- **Manual-first plan editor** (the 2026-12-06 mockups). Rejected by the owner (Q-23); its tools remain only as optional edits.
- **Ask for heading and scale as a fallback.** Rejected: the owner wants no calibration prompts. Badges and an optional one-tap correction replace them.
- **Depth or 3D reconstruction for placement.** Rejected: licences (Q-33) and zero baseline.
- **A scan on every build.** Not taken: a camera is scanned once (section 4, D).
- **Persist tracks to learn paths.** Rejected: identity paths are never stored.
- **Fetch older alarm pictures from the vendor cloud.** Rejected: the map never contacts a vendor for pictures (section 9).

## Revisit if

- Synthetic p90 placement stays above 3 m after S7: relax the gate or accept unlinked groups.
- Notification pictures register in fewer than half of the fixture cases: drop S5 or ask the owner again.
- The helper cannot meet the RAM or CPU budget for live matching: match only on `scene_jump` and PTZ commands.
- The owner supplies a mockup of their own: replace the S0 mockup and keep the gates.

## Feature list

"Depends on" lists the slices that must be done first.

| ID | Feature | Done means (user-visible) | Acceptance check | Slice | Depends on |
|---|---|---|---|---|---|
| M2D-00 | Approved mockup | The owner has approved 13 frames (7 main, 5 edge, an index) from a messy seeded demo site, this ADR and this list | Owner OK recorded (2026-12-13); frame PNGs stored outside the repo; the mockup is the artifact | S0 | none |
| M2D-01 | Gate harness | One command (`map_eval --gates`, section 5d) prints every gate with its abstention rate, class (G/I) and baseline, runs the G and I runners, and exits non-zero on a FAIL. Unbuilt gates print NOT BUILT | Test with a seeded failing case that the exit code is non-zero; CI job runs the command on held-out seeds (I gates in the nightly job if over the time limit in 5d) | S0 | M2D-28 to M2D-32 |
| M2D-02 | One metric canvas | The Map is always the top-down canvas; no sketch frame, no "area sketch" wording | Screenshot vs frames "empty" and "placed" | S1 | M2D-00 |
| M2D-03 | Scale bar, zoom, pan, fit, readable labels | A scale bar is shown; cones are cut at the edge of the map, as in the mockup; camera names have a halo and do not overlap | Screenshot; keyboard zoom test | S1 | M2D-02 |
| M2D-04 | Confidence badge and one-tap correction | Every fact shows Good/Fair/Low and its source; one tap confirms or changes it. Field of view and Reach have it too (implemented after S1, 2026-12-27) | Screenshot per badge state; test that an owner edit wins | S1 (done) | M2D-02 |
| M2D-05 | Build without calibration questions | The map builds by itself; no heading, height, distance, inside/outside, scale or north prompt can appear | UI test: no calibration-question state is reachable; the build starts when cameras are live. The scan progress line (M2D-16) asks nothing and has its own tests | S1 | M2D-02 |
| M2D-06 | Unlinked tray | Unlinked cameras sit beside the map with a reason, not in a fake row | Screenshot "low confidence" | S1 | M2D-02 |
| M2D-07 | Inside/outside label | Each camera shows an inside/outside icon, word and badge; "Unsure" is neutral. Before S6 it uses only the existing guess | Screenshot; mount accuracy test | S1 | M2D-04 |
| M2D-08 | Predicted path corridor | For an object last seen on cam1, a corridor runs to the expected placed camera with a time-window chip and a share chip | Screenshot vs "prediction"; synthetic top-1 >= 70% on transits from the live pipeline | S2 | M2D-30, M2D-33 |
| M2D-09 | Learning state | Pairs with fewer than 20 transits (counted per pair) show a dashed corridor and "Learning k of 20", no number | Unit test on pair state; screenshot | S2 | M2D-33 |
| M2D-10 | Sinks on the map | Left site, indoors, standing still and "maybe in blind spot near X" are drawn with their share | Story filter test; screenshot; sink counts from M2D-33 | S2 | M2D-33 |
| M2D-11 | Prediction default and switch, private | Visible by default; fresh installs enable both story switches, existing installs keep their values; one toolbar switch; a "Prediction is off" state when it is off; no per-person file on disk | Fresh-install default test; schema test that `learned.json` has no id, timestamp or time of day | S2 | M2D-33, M2D-34 |
| M2D-12 | Within-view ground prediction | The next 2 s of a moving object are drawn in metres when the pose is Fair or better | Synthetic median error <= 1.5 m on Good-pose cameras | S2 | M2D-30, S1 |
| M2D-13 | Lens FOV | Cones use the real lens width; Low (default) cones are dashed with an uncertainty fan | FOV edge error <= 5 deg; screenshot | S3 | M2D-28 |
| M2D-14 | Live facing | A distinct "looking now" arrow; fixed and ONVIF cameras use stored or pan data; open-loop cameras recover it only after M2D-17 and S4; a stale arrow is never shown | Live-heading gate (class I) for the open-loop case; "stale" and "offline" screenshots | S3, S4 | M2D-28, M2D-32 |
| M2D-15 | PTZ reach wedge | A light wedge shows how far a PTZ camera can turn, separate from the current cone | Screenshot; reach from the scan matches truth | S4 | M2D-16 |
| M2D-16 | Scan progress | Due PTZ cameras scan by themselves (section 4); progress, Stop, return result; no consent step, no sweep checkbox | Screenshot "scanning"; tests for the due rule and the scan record; budget and abort tests unchanged | S4 | none |
| M2D-17 | Moved-camera state | A camera found moved shows a grey cone and a one-line "re-scan?" offer, never an automatic repeat of a finished scan | `scene_jump` test; screenshot "stale" | S3 | M2D-13 |
| M2D-18 | Notification-picture intake | Each picture the app saves for a notification is used once, at alarm time, with its camera id (section 9); it refines heading and coverage; the map says "pictures used n of m"; the cache files are left as they are | Registration unit test on the fixture; test that the map never calls `Events::picture`; test that the intake gets no alarm id; test that a file in the cache with no intake call is never read; test that no cache file is deleted by the map | S5 | M2D-32, M2D-35 |
| M2D-19 | Day/night inside/outside cue | Inside/outside improves from exposure variation across the day | Class I hard-set gate: >= 90% right, undecided <= 40% | S5 | M2D-18, M2D-29 |
| M2D-20 | Footprints and walls in 2D | Building outline and walls drawn with badges; weak ones dashed as "possible wall" | Synthetic IoU >= 0.7 (existing cue gate); screenshot | S6 | M2D-02 |
| M2D-21 | Blind spots with occluders | Blind areas respect walls; "maybe" areas are lighter; each has an area chip; regions under 4 m2 are lumped into "smaller areas: n, total m2"; coverage uses the definition in section 2 | Blind-spot gate: IoU >= 0.70, recall >= 0.80, top-1 >= 60% | S6 | M2D-20, M2D-30 |
| M2D-22 | PTZ coverage union | "Covered when the camera turns" is shown separately from "never covered" | Synthetic yard with a PTZ; screenshot "blind spots" | S6 | M2D-15, M2D-21 |
| M2D-23 | Landmark placement | Cameras with shared landmarks land within the gate; others stay unlinked | XY median <= 1.5 m, p90 <= 3 m; unlinked <= 20% | S7 | M2D-28 |
| M2D-24 | Metric scale | The scale bar is Good or marked "~"; an optional two-point tap fixes it | Scale sigma <= 10% on synthetic | S7 | M2D-23 |
| M2D-25 | Uncertainty ellipses | Placed cameras show a position ellipse sized from the covariance | Calibration bands per section 5b | S7 | M2D-23, M2D-29 |
| M2D-26 | Real-site acceptance | An owner-permitted trial on the real yard with a taped truth set; report vs gates | Owner present and asked first, right before the test; report; images deleted | S8 | all slices before it |
| M2D-27 | Story-item report | Each slice report goes through the story items one by one, with screenshots next to mockup frames | QC checklist signed; owner report page | S1-S8 | each slice |
| M2D-28 | Metrics: placement, heading, FOV | `map_eval` prints camera XY median and p90, heading median and p90, FOV edge error, and the unlinked and unknown rates, with n and the 95% bound | Test on a seeded run; output matches 5a pass rule | S0 | none |
| M2D-29 | Metrics: inside/outside and calibration | `map_eval` prints inside/outside accuracy and undecided rate (clean and hard, built as in 5e) and the reliability bands and ECE of section 5b | Test on a seeded run; the 5e labels and hard kinds are reproducible from the seed; re-measures the mount baseline and stores it | S0 | none |
| M2D-30 | Metrics: blind spots and prediction | `map_eval` prints blind-spot IoU, recall and false-blind area, next-camera top-1 and 2 s ground error | Test on a seeded run | S0 | none |
| M2D-31 | Held-out seed set and bootstrap | A fixed list of 120 held-out seeds, kept apart from tuning seeds, and the bootstrap bound used by every gate; the S2 prediction runner currently uses the first 20 | Unit test on the bootstrap; seed list stored in the repo | S0 | none |
| M2D-32 | Image fixture renderer | A seeded renderer makes day/night frames, a window showing sky and 364 x 180 JPEG pictures from a yard camera | Determinism test: same seed gives the same bytes | S0 | none |
| M2D-33 | Transit persistence | Learned transits and sinks are saved and reloaded across a restart (section 6a) | Tests in section 6a: round trip, restart, sinks, confidence at n = 19 and 20 | S1b | M2D-00 |
| M2D-34 | Learning opt-out and wipe | Switching story tracking off or "Forget learned paths" deletes the file; removing a camera drops its data | Disk check after each action; schema test for forbidden fields | S1b | M2D-33 |
| M2D-35 | Sketch fields retired | New code never writes `map_rect` or `map_cameras`; they are read only for the weak class; no config version bump | Config round-trip test with an old file; test that saving writes no sketch field | S1 | M2D-02 |

## Owner decisions (2026-12-13)

The owner answered every question A on 2026-12-13. The numbers are the question numbers used in this ADR.

1. **Unattended PTZ: A** (replaced on 2026-12-23, see the last amendment). One tap per camera per scan, in the scan card. There is no standing opt-in. After the scan, live frames and cached notification pictures keep the camera current. Options B (standing opt-in) and C (no movement) are not taken. S4 may start.
2. **Notification pictures: A.** The map uses a picture already cached on this PC for a notification, once, when it is saved. Nothing is fetched from a vendor, nothing is indexed, nothing is deleted by the map, and older cache files are not used. Only per-camera numbers are kept. `PRIVACY.md` must change in the same slice that ships the intake (S5); ADR-0056 and ADR-0046 need their picture-source amendment then.
3. **Prediction default: A.** `story_tracking` and `story_appearance` default to on, for cameras that are already decoded and running detection. One Map toolbar switch turns the layer off. `PRIVACY.md` must change in the slice that flips the default (S2).
4. **Prediction numbers: A.** A rounded percentage plus a time range once a pair has 20 transits; "Learning k of 20" before that.
5. **Accuracy gates: A.** The proposed targets in section 5c stand as written. A gate the method cannot reach comes back to the owner and is never lowered silently.
6. **Real-site check: A.** One field test in the owner's yard, run as S8 right after S7. The owner is present and is asked first, right before the test.
7. **Area sketch: A.** Retire it from the Map screen. One metric canvas; areas stay as labelled zones; the old sketch fields stay readable, are never written, and are used only as a weak inside/outside prior (section 1a).

## Follow-ups outside this ADR

This ADR does not edit other documents. These amendments are still to be made, each in the slice named:

- `PRIVACY.md`: changes in S1b (learned paths and `learned.json`) and S5 (the "Alarm pictures" row), as in sections 3 and 9. The fresh-install default also needs matching privacy wording; the current file still says tracking is off by default. It is outside the files changed here.
- ADR-0056 and ADR-0046: picture-source rules (S5).
- ADR-0064: phase order, decision 10 (PTZ wording), decision 11 (percent rule) and the story default (amended; see its 2026-12-27 amendment). ADR-0060: areas become labels.
- ADR-0070 decision 2, ADR-0075, ADR-0068 decision 4 and ADR-0069's row of unlinked cameras: add a "Superseded by ADR-0078" note.

## Amendment 2026-12-14: the 2D map rebuild

The owner allowed a rebuild of the 2D Map screen on 2026-12-14. This amendment changes three parts of the decision above:

- **S1 scope and done.** S1 includes the anchored popover and the Undo toast. The Map screen has no Flat/3D toggle and no Build again button. S1 is done only when its frames (index, empty, placed, e-low, correct, correct-done) pass the output check against the mockup.
- **Harness.** The screenshot harness lives in the repo as test-only code behind the `map-shots` feature (`ui/sitemap_view/shots/`). It ships in no build. The mockup itself stays outside the repo.
- **Empty frame.** The empty frame is the S1 layout. It has no consent card since 2026-12-23 (section 4).

## Amendment 2026-12-22: the 2D map ships in release builds

The owner decided on 2026-12-22 to ship the 2D map in the normal release builds. Until then only
builds with the `preview` cargo feature showed it.

- **What ships.** Everything built so far: S1, the rebuild and S1b. That is the **Map** row in the
  sidebar, **Open map** in Settings > Areas, the automatic build while the Map screen is open,
  **Re-scan**, the daylight retry, the inside/outside card and the learned paths with **Forget
  learned paths**.
- **Learned paths.** Every build now writes `learned.json` under the rules of section 6a: only
  while `story_tracking` is on, and turning it off, **Forget learned paths** and removing a camera
  wipe it. At the time of this amendment, `story_tracking` stayed off until the user turned it on;
  the fresh-install default is changed by the 2026-12-27 amendment below. The
  hint of that setting now says that the map keeps counts. Someone who turned it on in an earlier
  release gets the file after the update, without a new question.
- **What stays behind `preview`.** The 3D build (its check of the PC and its start), which has no
  entry on the Map screen. At the time of this amendment, the prediction layer (S2) and the audio
  features of ADR-0079 used the same gate. S2 is built since the amendment of 2026-12-27.

## Amendment 2026-12-23: PTZ cameras scan by themselves

The owner changed decision 1: every PTZ camera turns by itself when the map is built. Section 4 is rewritten, and the text that asked for a tap per camera is replaced in section 3, the slice table and the backlog.

- `ScanEvent::Start` carries its origin. A start from the scan dialog still needs the session's approval; a start from the map does not. All other start checks apply to both.
- The empty frame of the mockup has no consent card any more. The scan shows as progress.
- The owner also decided that walls are estimated from the PTZ scan with the existing 3D wall code and drawn dashed. That is slice S6. It needs the newest finished scan of each camera, so that one is kept.

## Amendment 2026-12-24: the owner's answers on S1, 3D and walls

- **Cones.** A view cone is cut at the edge of the map, as the mockup draws it. M2D-03 said "cones are not clipped"; it now follows the mockup.
- **Field of view and Reach.** They have no Confirm or Change in S1. A later slice of its own adds them, with a place to save the owner's answer. Until then the rule in section 3 (one tap on every fact) does not hold for these two. (Done since: see the amendment of 2026-12-27.)
- **Empty map.** It gets no extra buttons ("Start scan", "Place by hand"). The map starts to build by itself.
- **3D map.** It is dropped from the next release, not only paused. The code stays behind `preview`, and ADR-0073 is not continued.
- **Walls.** Finding walls automatically is stopped, because a small error in the camera angle gives false walls. M2D-20 and the wall part of S6 are not planned. If walls come later, the user draws them by hand.

## Amendment 2026-12-27: the time window score, Field of view and Reach

- **Wording.** The time range is written as "At least 8 in 10 arrive within 12-25 s". The learned window runs from the 10th to the 90th percentile of the transits, and the app rounds its ends outward to whole seconds. The shown window is therefore never narrower than the learned one, so "8 in 10" understated it. The label on the map stays short (for example "65% · 12-25 s").
- **Window score.** The 70-90% target stays, but its two sides are scored on different windows. The 70% floor is scored on the window the app shows, and it is enforced. The 90% ceiling is scored on the unrounded window, because rounding alone lifts the coverage from 88.8% to 96.3%. `map_eval` still prints the coverage of the shown window beside the ceiling, marked as not judged.
- **Result.** The shown window covers 96.3% of the judged transits (bound 94.7%), so the floor passes. The unrounded window covers 88.8%, but its bound is 91.8%, so the ceiling is not met yet and is not enforced. Why the unrounded window covers more than its nominal 80% is still open. The figures are in [map-eval.md](../map-eval.md).
- **Field of view and Reach.** Both now have Confirm and Change, so the rule in section 3 covers them too. Confirm is one tap and shows only while the value is not the owner's yet. Change opens a number field. The answer is saved with the owner's other edits in `site.json` and applied again after every rebuild.
- **Limits.** While the map scale is Low, Reach shows no metres and has no Confirm or Change. A Field of view outside the accepted range has Change only.
- **Prediction defaults and completion.** The S2 layer is built and drawn. Tracking and appearance are enabled only on a fresh install; existing installs keep their saved values. The `[map] prediction` setting defaults to on, and `story_appearance` has no Settings switch. The 2D map has not been tried on real cameras. S2 and S4 still need the owner's real-camera check before a 2D map version is released.
- **Gate seed count.** The acceptance target is 120 held-out seeds. The current prediction runner uses only the first 20 (`src/camdeck-app/src/bin/map_eval/gates/predict.rs` and `gates/seeds.rs`), so it does not yet meet that target. The recorded S2 metrics remain the first-20-seed results in [map-eval.md](../map-eval.md).
