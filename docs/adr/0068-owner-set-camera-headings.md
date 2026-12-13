# ADR-0068: Asking the owner for guessed camera headings

- Status: Proposed 2026-12-10 (owner-approved, Q-32). Decision 4 superseded 2026-12-13 by ADR-0078
- Date: 2026-12-10
- Builds on: ADR-0064 (spatial map), ADR-0067 (placement cues and the weighted solve)

## Context

After ADR-0067, a camera linked to the rest only through hand-offs across ground no camera sees
gets a usable position, but its heading is a guess: on the map_eval synthetic yard such cameras
stay about 8 m and 30° off even with true pairs. The owner knows which way each camera looks, and
one answer fixes more than that camera: every camera placed through it turns with it.

## Decision

1. **The solve says what a heading rests on (`camdeck_geo::solve::Heading`).** Each placement
   carries `Reference` (camera 0), `Overlap` (shared ground points along the whole chain),
   `Owner` or `HandOff`. `HandOff::needs_owner()` is the flag: no overlap and no owner answer
   pin the heading. This stays in the geometry crate, not the UI.
2. **Owner headings are hard constraints (`solve_fixed`).** A `FixedHeading` replaces the yaw
   of the link that places that camera with the owner's value at zero variance, so it survives
   the fusion floor and every camera downstream follows it. The map still never moves a real
   camera: this only changes the drawing.
3. **The map records the heading's source.** The app maps `Heading` to the yaw estimate's
   source (`Reference` → Default, `Overlap` → Auto(SharedFeatures), `Owner` → OwnerSet,
   `HandOff` → Auto(Transit)). `SiteFile::guessed_headings` treats Auto(Transit), and Default on
   any camera but the origin, as guessed.
4. **One question at a time, headings first.** `Question::CameraHeading` is asked before heights
   and distances, the guess with the largest variance first (first in camera order on ties).
   The owner turns an arrow on the map (drag; arrow keys 5°, Shift 15°) and presses
   "Looks right", or skips. The answer, wrapped to 0–360°, is stored as an owner `CameraYaw`
   edit on every view of the camera, and the build re-solves with it fixed.
5. **Kept until changed or moved.** Every Build map feeds the kept `CameraYaw` edits (home view
   first) back into `solve_fixed`; a new answer comes last and wins. When a camera has moved to a
   view no stored pose matches (`PoseState::Unknown`), Build map drops its heading edit first
   (`SiteFile::forget_heading`), so evidence places it again and the question may come back.

## Consequences

- Hand-off-only cameras become accurate after one answer each; numbers are in the map_eval
  owner-answer scenario.
- In the app, pairs come only from shared points today, so most flagged cameras are ones with no
  link at all; an answer then sets their heading but cannot fix their position.
- There is no explicit "mark as moved" button yet; `Unknown` is the moved signal.

## Implementation notes (2026-12-10): facing marks on the map

The owner asked for the map to show which way each camera is facing. This lives here rather than
in a new ADR because it only draws what this ADR stores: the per-view heading and its source,
with `SiteFile::guessed_headings` saying which ones are guesses.

- **One mark per placed camera.** Each camera gets a short arrow from its dot, on its home view
  (else its first view). A guessed heading is drawn dashed and faded, and its name ends in
  "guessed". The tooltip and AccessKit name say the compass point and degrees, for example
  "Camera Gate, facing north-east, 40 degrees".
- **Live direction without a rebuild (`camdeck_sitemap::facing`).** A pure function picks the
  shown heading, in this order: the pan the camera itself reported, turned from the pan it
  reported while its stored home view still applied (`PanTrack`); the stored heading of the
  preset view a recall aimed at; otherwise "moved, direction unknown", with a grey cone and a
  "?" on the map.
- **Pans come from reads that already happen.** The PTZ observer's existing ONVIF `position()`
  reads also send the pan to the map. The map never polls or moves a camera. Pans are kept in
  memory only and cleared by a rebuild, which takes fresh anchors.
- **Which moves give a live direction.** A recall of a preset that has a view on the map shows
  that view's heading, and a scan that parks or steps to a preset counts as such a recall. A
  turn made outside Peeper (the vendor app, a remote) shows once the observer reads the new pan.
  A manual move, tap-to-point, a scan's timed pulse or an absolute move makes the direction
  unknown until the next stable pan read. A camera whose pan was never read while its home view
  applied stays unknown until a rebuild.
- **Approximation.** One unit of the ONVIF generic pan space is taken as 180° (`-1..1` is a full
  turn), clockwise seen from above. Cameras with a shorter pan range stretch it over the same
  space, so a reported heading is approximate.
- **The area sketch shows no facing mark.** It is drawn only before a build, when no heading is
  known yet, and a guessed mark there would mislead.

## Superseded in part 2026-12-13: decision 4 (ADR-0078)

Decision 4 (asking the owner for a heading) is superseded by [ADR-0078](0078-2d-map-automatic-calibration.md): the map asks no calibration question. A heading it cannot observe shows a Low cone with one optional Confirm or Change tap; an owner edit is still stored with source `owner`. The other decisions stand. The text above is kept as the record.
