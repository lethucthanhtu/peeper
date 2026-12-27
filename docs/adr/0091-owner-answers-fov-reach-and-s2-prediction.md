# ADR-0091: Owner answers for field of view and reach, and the S2 prediction layer

- Status: Accepted
- Date: 2026-12-27
- Builds on: [ADR-0064](0064-spatial-map-and-blind-spot-tracking.md) and [ADR-0078](0078-2d-map-automatic-calibration.md)

## Context

The 2D Map now has owner controls for camera field of view and reach. The S2
prediction layer is also built and drawn. Earlier text deferred both controls
and the visible layer to later work.

The owner answered the remaining questions from 2026-12-24 through 2026-12-27.
Those answers settle the fresh-install defaults, the prediction wording and
accuracy window, hand-drawn walls, and the real-camera check.

## Decisions

1. **Field of view and reach.** The Map shows **Confirm** for an automatic
   value and **Change** to enter an owner value. Both values are saved with the
   map and are reapplied after a rebuild. Changing an owner value sets another
   value; there is no control to reset it to automatic.
2. **Fresh-install defaults.** `story_tracking` and `story_appearance` are
   enabled when the data folder is missing or empty. Existing installs keep
   their current values. The prediction layer setting defaults to on.
   `story_appearance` has no Settings switch.
3. **Prediction display.** The layer shows predicted movement within a camera
   view and likely camera-to-camera hand-offs. A pair with fewer than 20
   transits says **Learning k of 20**. At 20 or more, it shows a rounded
   percentage and a whole-second arrival window. The estimate describes past
   transits; it is not a guarantee that a person will take that route or arrive
   in that time.
4. **Prediction data.** Live tracks and appearance data remain in memory only,
   for at most 10 minutes. They are not added to the saved map. The prediction
   layer has automated-test and synthetic-picture coverage; it has not yet
   been tried on real cameras.
5. **Accuracy gate.** The S2 gate is intended to use 120 held-out seeds. The
   current implementation runs only the first 20, so it does not yet meet that
   requirement. The 70% minimum is scored against the whole-second window shown
   by the app. The 90% maximum is scored against the unrounded p10-p90 window.
   The shown window's coverage is printed but is not judged by the upper limit.
6. **Walls and release.** Hand-drawn walls are not part of the current work;
   reconsider them after S7. Do not release a 2D Map version until S2 has been
   tried on real cameras.

## Consequences

- An owner-set field of view or reach remains in effect after a map rebuild.
- The user can replace an owner value, but cannot return it to an automatic
  estimate from the Map.
- Prediction can be hidden from the Map toolbar without stopping tracking or
  learning.
- The current upper-window result is not enforced: the unrounded window covers
  88.8% of arrivals, with a 91.8% bootstrap bound. The shown-window coverage is
  printed separately.
- S2 and S4 still need the planned real-camera session with the owner.

## Owner answers

- **2026-12-24 to 2026-12-27:** use the automatic value first, with **Confirm**
  or **Change**; enable tracking and appearance only for fresh installs;
  retain whole-second windows and say “at least 8 in 10 arrive within
  12-25 s”; score the lower window floor on the shown window and the upper
  ceiling on the unrounded window.
- **2026-12-26:** do not add hand-drawn walls now; reconsider after S7.
- **2026-12-26 to 2026-12-27:** do not release the 2D Map versions before S2
  has been tried on real cameras.
