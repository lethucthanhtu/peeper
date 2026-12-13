# ADR-0075: Cameras outside an area on the sketch map

- Status: Superseded 2026-12-13 by ADR-0078 for the Map screen (accepted 2026-12-11)
- Date: 2026-12-11
- Amends: ADR-0060 (camera areas and the 2D area sketch)
- Builds on: ADR-0060 (camera areas and the 2D area sketch), ADR-0070 (one map screen)

## Context

The owner reported on 2026-12-11 that the Map wraps every camera in one area frame. That is wrong
for a camera mounted outside the house wall: it belongs to the area, but it stands outside it.
ADR-0060 clamped every drag and every arrow key to the inside of the camera's area, so an outdoor
camera could not be placed where it really is.

## Decision

1. **Placement is derived, never stored.** A camera is `Inside` its area, `OnWall` or `Outside`.
   The class comes from its position and the area rectangle
   (`src/camdeck-config/src/map_placement.rs`). Config has no new field.
2. **Snap.** A pointer drop within 16 world units of the wall (the map is 1000 x 650) snaps onto
   the wall. 16 is the margin every saved point keeps from the canvas edge, so a wall flush with
   the canvas edge stays a wall after a reload. Every older inside position is at least 18 units
   from the wall, so it stays inside. A drop inside the area keeps the old clamp below the title
   header, so positions saved inside an area behave exactly as before.
3. **Clamp to the canvas.** Drags and saved points clamp to the map canvas, not to the area.
   Auto-placement of cameras with no saved position is unchanged: inside the area, below the
   header.
4. **Membership on drop.** A drop outside every area keeps the current membership. A drop inside
   an area or on its wall joins that area. A camera with no area that is dropped in empty space
   stays unassigned. Drag-to-unassign is gone; the area editor and **Manage areas** unassign.
5. **Arrow keys do not snap.** Arrow steps (25 units, `Shift` 10, `Ctrl` 75) use a new
   `Msg::NudgeCameraOnMap`, so a step crosses the wall. A step never stops in the margin below
   the title header or along the walls: leaving the inside it lands on the wall it heads for,
   and entering it lands in the usable inside.
6. **Moving and resizing an area.** Moving an area translates its cameras, as before. Resizing
   keeps inside cameras inside, wall cameras on the same wall, and outdoor cameras where they
   are. A point on two areas' walls joins the camera's current area, else the nearest wall.
7. **Drawing and words.** An outdoor camera is drawn outside the frame with a thin dashed leader
   line to the nearest wall point of its area. Its AccessKit name, tooltip, the footer drop hint
   and the status say "outside <area>" or "on the wall of <area>" (Vietnamese "ngoài <area>" and
   "trên tường <area>").
8. **Scope.** The built Site map tab (ADR-0073) is not changed. The "wall" here is an area's
   sketch frame, not the 3D wall cues of ADR-0071.

## Consequences

- Dragging a camera out of every area no longer unassigns it. This reverses ADR-0060: the
  owner unassigns through the area editor or **Manage areas**.
- One new message, `Msg::NudgeCameraOnMap`, for keyboard moves. The pointer message
  `Msg::MoveCameraOnMap` keeps the snap.
- The new strings live in their own module, `src/camdeck-app/src/i18n/map/wall.rs`. The big
  per-language tables may not grow because of the file-size ratchet.
- Saved positions and area membership need no migration. A camera saved inside its area is still
  `Inside`.
- A camera outside an area is not a camera in no area: it keeps its area for the area list, the
  suggestions and Manage areas.

## Alternatives considered

- **Store a placement flag per camera.** Rejected: a derived class is simpler and can never
  disagree with the position.
- **Snap keyboard moves to the wall.** Rejected: an arrow step that lands near the wall would stick
  to it, and the camera could never cross it with the keys.
- **Keep drag-to-unassign for drops outside every area.** Rejected: it cannot be told apart from
  placing an outdoor camera.

## Superseded 2026-12-13 by ADR-0078

[ADR-0078](0078-2d-map-automatic-calibration.md) retires the area sketch, and with it the sketch walls and snapping of this ADR, from the Map screen. The derived class (`Inside`, `OnWall`, `Outside`) is still read from the saved sketch fields, as a weak inside/outside prior only. The text above is kept as the record.
