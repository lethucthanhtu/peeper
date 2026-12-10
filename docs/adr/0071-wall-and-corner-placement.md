# ADR-0071: Placing cameras mounted on a wall or in a corner

- Status: Proposed 2026-12-10
- Date: 2026-12-10
- Builds on: ADR-0064 (spatial map), ADR-0067 (placement cues and the weighted solve),
  ADR-0068 (owner-set camera headings)

## Context

The owner asked for cameras mounted right against a wall or in a corner to land in the right
place on the site map. Such a camera has no ground behind it, so a placement that puts it on the
far side of its wall, or draws its view cone through the wall, is plainly wrong to anyone who
knows the site.

Before changing the solve we measured it. `map_eval --synthetic 1 --seeds 5 --mount` adds one
camera to each synthetic yard, at the far end of the route behind a blind gap of 4 to 8 m with an
unseen bend of 20 to 55 degrees, looking back along the route, mounted five ways:

- flat on a wall, looking straight out;
- on a wall, looking along it (the wall fills one side of the picture);
- in an inside corner (90 degrees of open ground);
- on an outside corner (270 degrees of open ground);
- on a pole, with a fence and a gate cutting the yard between it and the camera before it.

Walkers reach it only through hand-offs, so this is the hardest case for ADR-0067: the solve has
no shared ground and the heading is a guess.

### Baseline (5 seeds, mean; before this ADR)

"Local" is the mounted camera's pose seen from the camera before it, which removes the errors of
the chain up to that camera.

| Mounting | Variant | Position error (m) | Yaw error (°) | Local position (m) | Local yaw (°) | Wrong side | Cone through wall |
|---|---|---|---|---|---|---|---|
| flat on a wall | no hint | 54.97 | 43.51 | 15.63 | 34.31 | 0.2 | 0 % |
| flat on a wall | owner headings | 16.67 | 0.00 | 15.63 | 0.00 | 0.0 | 0 % |
| along a wall | no hint | 64.52 | 56.60 | 28.95 | 52.94 | 0.0 | 0 % |
| along a wall | owner headings | 28.86 | 0.00 | 14.82 | 0.00 | 0.6 | 50.5 % |
| inside corner | no hint | 54.97 | 43.51 | 15.63 | 34.31 | 1.0 | 55.5 % |
| inside corner | owner headings | 16.67 | 0.00 | 15.63 | 0.00 | 1.0 | 26.2 % |
| outside corner | no hint | 54.97 | 43.51 | 15.63 | 34.31 | 0.0 | 0 % |
| outside corner | owner headings | 16.67 | 0.00 | 15.63 | 0.00 | 0.0 | 0 % |
| pole behind a fence | no hint | 54.97 | 43.51 | 15.63 | 34.31 | 0.0 | 0.2 % |
| pole behind a fence | owner headings | 16.67 | 0.00 | 15.63 | 0.00 | 0.0 | 3.4 % |

The walls only hide ground, so the evidence and the solve are the same for every mounting but
"along a wall"; only the wrong-side and cone scores differ.

The key finding: **an exact owner heading leaves the local position error unchanged (15.6 m).**
`pinned` replaced the yaw of the link but kept its translation, which the hand-off computed by
turning the entry point about the wrong heading. The error is about `2 r sin(Δyaw / 2)` for an
entry point `r` metres from the camera, so a 34° guess at 25 m costs about 15 m.

<!-- Decision and results follow below. -->
