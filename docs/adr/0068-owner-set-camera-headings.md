# ADR-0068: Asking the owner for guessed camera headings

- Status: Proposed 2026-12-10 (owner-approved, Q-32)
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
