# ADR-0069: Every camera on the site map after Build map

- Status: Proposed 2026-12-10
- Date: 2026-12-10
- Builds on: ADR-0064 (spatial map), ADR-0067 (placement cues), ADR-0068 (owner-set headings)

## Context

Build map could end with a single camera on the map. Four things each dropped cameras:

- stills came only from cameras open in a tile, so a camera nobody opened gave no picture;
- a camera whose pictures were night or infrared was skipped;
- a camera with no picture, or with too little ground in it, had no analysis;
- the layout was built from the analyses alone, so a camera without one vanished from the
  site file, with its kept pose and the owner's edits.

The owner saw "the map builds for only one camera" and nothing said why the others were missing.

## Decision

1. **Every canonical camera ends in the site file.** The build keeps the full camera list and
   hands it to the solve with the analyses (`SitemapEffect::Solve { cams, .. }`). `build_all`
   adds an unmeasured entry for each camera without an analysis. Such a camera keeps its views
   from the previous site file, with the owner's edits; one that never had a place goes on the
   unlinked row, drawn Rough, so the owner can drag it there.
2. **Each camera has an outcome** (`camdeck_sitemap::build::Outcome`): placed, night, no
   picture, or not enough ground. `Summary` counts them. The side panel says it in plain words
   ("Placed 2 of 6 cameras. 3 had night pictures, 1 gave no picture."), in English and
   Vietnamese, as a normal label a screen reader reads. A build whose cameras all had night
   pictures still reaches the solve, so those cameras keep their place.
3. **A camera nobody opened gives a still through its device.** `CameraStills` uses the tile's
   snapshot when the camera is open, else the device or bridge snapshot API (a single HTTP
   snapshot). Neither path moves the camera, switches its stream or opens a session. When a
   camera still gives no picture, the panel suggests opening it once in Peeper, then building
   again.
4. **"Try again in daylight".** When any camera was skipped for night pictures, the panel offers
   to build again at the next 10:00 local time (`DAYLIGHT_HOUR`). The wait sleeps in short steps
   against the wall clock, so it survives the PC sleeping. It lasts for this session only. Cancel,
   a newer wait, or a build started by hand ends it (a ticket makes a stale wake-up do nothing).
   It never restarts a build that is running: if a build or an open question is still there at
   10:00, it waits for the next morning. A read-only map never waits. If local time is unknown
   the wait ends with a warning in the log; the ticket keeps that from ending a newer wait.
5. **One log line per build, counts only.** No camera ids, names or addresses.

## Consequences

- Kept poses are in the frame of the previous build, so they are kept only when the origin is
  the same camera. The last origin is placed first when it is measured or when nothing is, so
  that is the usual case. If the origin changes (the last one gave no picture this time), the
  cameras without a picture go on the unlinked row instead; the owner's edits still apply there.
- A camera with no picture this time keeps its old place, which is not proof it is still there:
  a recorded PTZ move on it stays (Settling/Unknown) after the build.
- The daylight time is a fixed local offset read when the wait starts; a daylight-saving change
  during the wait can shift it by an hour.
- A camera that refuses device snapshots without a session (some cloud cameras) still needs to be
  opened once; the hint says so.
