# ADR-0071: Placing cameras mounted on a wall or in a corner

- Status: Accepted 2026-12-10 (owner accepted the 2.4 m and 0.4 wrong-side results, no "Mounted on" hint, and the +0.16 m appearance-on cost; the 3D wall detection in ADR-0073 is the next step)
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

## Decision

1. **Turn a camera about the unseen bend, not about itself.** An offset link now carries a
   pivot: the point its yaw turns about when the owner sets the heading (`PairEvidence::Offset`
   `pivot`, `Link::pivot`). `heading::pinned` rotates the link's translation about that pivot, so
   the camera swings to where the walk really reached it. The pivot is the likely bend of the
   unseen walk:
   - a hand-off link (transit) pivots halfway back along the unseen walk from where the walker
     entered the second camera's view;
   - a motion hypothesis in the sitemap (`Hypothesis::bend`) pivots the same way, and a pair's
     agreed offset pivots at the mean of its kept bends;
   - a shared-ground link pivots at the camera itself (`[0, 0]`): its translation is measured,
     not guessed, so the heading must not move it.
   Fusion takes the weighted mean of the pivots, like the translation.
2. **No "Mounted on" hint.** The one-tap hint (pole, wall, inside corner, outside corner) was
   built as a measurement in map_eval and gave nothing; see below. It is not in the solve, the
   site file or the UI.
3. **No image cue and no snap to a wall.** The map has no wall lines to snap to: the grid holds
   only what cameras see, and nothing in a still picture says which way a wall runs without a
   depth or segmentation model, which ADR-0067's research note already ruled out.

## Results (map_eval, synthetic, 5 seeds, mean)

### Mounted cameras, owner sets the guessed headings (exact)

| Mounting | Position (m) before → after | Local position (m) before → after | Wrong side before → after | Cone through wall before → after |
|---|---|---|---|---|
| flat on a wall | 16.67 → 3.33 | 15.63 → 2.41 | 0.0 → 0.4 | 0 % → 0 % |
| along a wall | 28.86 → 16.99 | 14.82 → 2.64 | 0.6 → 0.4 | 50.5 % → 18.1 % |
| inside corner | 16.67 → 3.33 | 15.63 → 2.41 | 1.0 → 0.4 | 26.2 % → 0.2 % |
| outside corner | 16.67 → 3.33 | 15.63 → 2.41 | 0.0 → 0.4 | 0 % → 0 % |
| pole behind a fence | 16.67 → 3.33 | 15.63 → 2.41 | 0.0 → 0.0 | 3.4 % → 3.9 % |

Every camera of the mounted yards: 4.80 m → 1.86 m. Yaw stays exact (0°) once the owner answers.
Without the owner's answer nothing changes: the pivot only acts when a heading is pinned.

The "wrong side" count is over every placed camera, not only the mounted one: 0.4 means two of
the five seeds put one camera across a wall, and on the flat-wall and outside-corner yards that
camera was on the right side before only because it was 15 m off.

### Main report (`map_eval --synthetic 1 --seeds 5`), owner sets the guessed headings

| Group | Exact heading (m) before → after | Noisy heading (m) before → after |
|---|---|---|
| true hand-offs | 2.63 → 2.54 | 2.87 → 2.75 |
| appearance off | 100.93 → 14.17 | 101.07 → 15.69 |
| appearance on | 2.22 → 2.38 | 2.89 → 2.89 |

With appearance off, the right blind spot is now first in 6.7 % of runs (exact) and 16.7 % (noisy),
up from 0 %. Appearance on with an exact heading lost 0.16 m: a fused camera's shared-ground link
pivots at the camera while its hand-off link pivots at the bend, so the mean pivot is a little
off for both. Two other choices were tried as one-off experiments and were worse for appearance
on. Both were temporary code changes, run with `map_eval --synthetic 1 --seeds 5` (seeds 1 to 5)
and read from the appearance-on group with exact owner headings, and then removed. They are
**not reproducible from the checked-in map_eval**:

- Shared-ground links pivoting at the centroid of the ground points both cameras see (in the
  child frame), instead of at the camera: 3.65 m.
- Motion hypotheses and agreed offsets in the sitemap pivoting at the camera (`[0, 0]`), while
  hand-off links still pivot halfway back along the unseen walk: 11.06 m.

So this mix was kept.

### Targets

- **Within 1.5 m:** not met. The camera seen from the camera before it is now 2.4 m off (best
  seed 1.2 m, worst 4.9 m), down from 15.6 m. What is left is the bend itself: the solve does not
  know where in the gap the walker turned, and halfway is a guess.
- **Within 10° yaw:** met once the owner answers the heading question (0°). Without the answer it
  stays at 34° (43° for the whole chain), as before.
- **Zero wrong-side:** not met: 0.4 cameras per yard (two of five seeds put one camera across
  a wall).
- **No regression:** met but for appearance on with an exact heading, 2.22 m → 2.38 m.

### What the "Mounted on" hint would gain

The hint was measured two ways in a one-off experiment before it was dropped. Two temporary rows
were added to `map_eval --synthetic 1 --seeds 5 --mount` (seeds 1 to 5, all five mountings, with
and without the owner's headings). Each mounting was given the hint an owner would tap: pole for
the fence yard, wall for both wall yards, and the matching corner. The rows and the hint type
were then removed, so these results are **not reproducible from the checked-in map_eval**:

- **Clamp the heading to the open side.** The row checked whether the bearing from the placed
  mounted camera to the placed camera before it lay outside the hint's open sector around the
  solved heading (360° for a pole, 180° for a wall, 90° for an inside corner, 270° for an outside
  corner). It never did, in any run. A hand-off along a walk always puts the previous camera
  ahead of the next one, so the clamp never fires.
- **Cut the drawn cone at the hint's wall stubs.** The row put the hint's wall segments behind
  the placed camera and dropped the cone samples they hide. The cone score was the same as
  without the cut in every run, because the stubs lie behind the camera and the cone points away
  from them.

Both would need the camera's real position and heading first, which only the heading answer
gives. Asking a second question for no measured gain broke ADR-0068's one-question rule, so the
hint was not built.

## Consequences

- An owner's heading answer now moves a camera to the right place, not only turns it. For a
  camera on a wall or in a corner that the walkers reach through a blind gap, this is the
  difference between 15 m and 2.4 m off.
- Every offset link must state a pivot. New cues that measure a pose directly use `[0, 0]`; cues
  that guess a walk through unseen ground use the guessed bend.
- `map_eval --mount` stays, so a later cue that sees walls (a depth model, an owner-drawn wall)
  can be measured against the same yards.
