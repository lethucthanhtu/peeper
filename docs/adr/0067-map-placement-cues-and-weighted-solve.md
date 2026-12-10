# ADR-0067: Map placement cues and the weighted solve (P0c)

- Status: Proposed 2026-12-09 (owner-approved P0c work)
- Date: 2026-12-09
- Builds on: ADR-0064 (spatial map and blind-spot tracking)
- Research: [map depth model](../research/map-depth-model.md)

## Context

P0b places cameras from people both cameras see at the same moment, and from hand-offs: someone
leaves one camera and shows up in the next. On the map_eval synthetic yard (5 seeds), cameras
are 7.6 m off on average and 30° off in heading. Only 37 % of blind spots are found first. The
brief set these targets: position ≤ 3 m, yaw ≤ 10° and blind-spot top-1 ≥ 60 %, using code only.

Pairing was the first suspect. P0b pairs two sightings only when each camera saw exactly one
person. It averages all hand-offs between two cameras into one exit point and one heading, and
then trusts every link the same.

## Decision

1. **Look cue (`camdeck_sitemap::pairing::pair_seen`, `same_person`).** When the owner's
   appearance setting (U6) is on, people seen at the same moment are paired by colour histogram.
   A pair needs mutual best match, similarity ≥ 0.6 and a lead of ≥ 0.15 over the runner-up both
   ways. A hand-off whose two looks differ is dropped. When the setting is off, or a look is
   missing, only the old rule applies: one person in each camera at the same moment, at
   confidence 0.5, on time, direction and class only. Histograms are taken only when the setting is on
   and stay in memory only. They are wiped when the first draft is ready, so they never wait for
   the owner's answer; a re-solve after the answer pairs crowds without looks. Their holder
   (`sitemap::Look`) has no `Serialize`, and its `Debug` prints `Look(..)` only, because the app
   state around it derives `Debug`. They are never logged or saved.
2. **Motion cue (`transit_hypothesis`, `consensus`, `agreed_offset`).** Each hand-off gives
   where the second camera stands and how it is turned, assuming the person walked on at the
   mean of their two speeds. A hand-off is impossible, and dropped, when time runs backwards,
   someone stood still, or the speed changed more than 1.6×. Per camera pair, only the largest
   group that agrees within 20° and 2 m (+0.5 m per metre walked unseen) is kept. That group
   needs at least 3 hand-offs. Its mean becomes a new `PairEvidence::Offset`, with the variance
   of that mean (floors 1 m and 0.1 rad per hand-off). The offset replaces the averaged transit.
3. **Weighted, outlier-proof solve (`camdeck_geo::solve::solve_weighted`).** Each piece of
   evidence carries a confidence. Its uncertainty is divided by the confidence, and evidence at
   confidence 0 is dropped. When several links place one camera, `fuse` works in two steps.
   First it takes as the seed the candidate most others agree with: chi² 9.21 on position with a
   1 m floor, and yaw within 3σ with a 0.1 rad floor. It counts agreeing links first, and
   information only breaks ties, so one tight but wrong pairing cannot outvote several looser
   ones (a RANSAC-style choice). Then it averages the agreeing links by information. Confidence
   is the pairing confidence for shared points, and the share of hand-offs that agreed for
   offsets.
4. **map_eval** gives each synthetic walker a clothing colour, with a light drift of up to ±12
   per camera. It reports hand-off recall and precision before and after the cues, and a
   placement row for appearance off and on.

## Results (map_eval, synthetic, 5 seeds)

| | position | yaw | blind-spot top-1 |
|---|---|---|---|
| True pairs and true hand-offs (the brief's baseline) | 7.57 m | 29.4° | 36.7 % |
| P0b engine hand-offs, no overlap gate / gate | 30.6 / 127.3 m | 90.3 / 138.5° | 0 % |
| Appearance on: look and motion cues, weighted solve | 8.06 m | 37.2° | 30.0 % |
| Appearance off: motion cue, weighted solve | 115.8 m | 83.9° | 6.7 % |

The cues lift hand-off precision from 72 % to 97 % at about the same recall (33 %). Calibration
is unchanged.

**The position and yaw targets are not met, and pairing cannot meet them.** Even true pairs with
true hand-offs stop at 7.6 m and 29°. In this yard each camera stands at a corner of the route
and faces the next leg, and the route bends 20–55° at every corner where cameras do not overlap.
People turn where no camera sees them. A hand-off therefore fixes where the next camera stands
(the offsets' shifts are within about 2 m) but not which way it faces. Every hand-off agrees on
a turn of about 0°, so the yaw error equals the bend, and it carries into the position of every
camera further down the chain. The same applies to any real site where a path turns out of
sight.

Appearance off stays poor, as P0b's engine rows were. Without looks, the busiest camera pairs get confident
hand-offs that agree with each other but are wrong: walkers going the other way, and hand-offs
that skip a camera. One wrong offset early in the chain then carries into every later camera.

## Consequences

- The solver keeps one evidence list. Shared points and offsets are weighed the same way, and
  callers state their trust instead of the solver guessing it.
- `PairEvidence::Offset` lets any future cue that measures a pose directly feed the solver, for
  example an owner-entered heading or a shared landmark.
- The heading across a blind gap needs a source that sees the turn. The editor already lets the
  owner set a camera's heading. A later lane could ask for it ("Which way does Yard face?") when
  a camera is placed only by hand-offs. A depth model would not help here; see the research note.

## Alternatives considered

- **Huber-weighted least squares over all links.** It needs an iterative pose-graph solver, but
  the spanning-tree solve with fusion at each camera is enough for 3–8 cameras. The fusion step
  also drops wrong links outright instead of only down-weighting them.
- **A path model that lets the walker turn somewhere in the gap.** In the synthetic yard,
  walkers keep their offset from the centre line and jump at corners, so the gap time does not
  depend on that offset. The model would fit the yard's quirk, not real walking, so it was not
  built.
- **Moving the route's corners into view in the synthetic yard.** That would hit the target by
  changing the test, so it was rejected.
- **Dropping a camera pair whose offsets both ways round do not undo each other.** Tried with
  appearance off: position went from 115.8 m to 145.3 m, because dropping both directions left
  those cameras on worse links. It was removed.

## Implementation notes (2026-12-10)

- An offset link now has a pivot, the point its yaw turns about when the owner pins the heading
  (ADR-0071). Before, `heading::pinned` replaced the yaw but kept a translation computed with the
  guessed yaw, so an exact heading left a camera behind a blind gap about 15 m off. Hand-off and
  motion links pivot halfway back along the unseen walk; shared-ground links pivot at the camera.
  Fusion averages the pivots with the same weights as the translations.
- With the owner's exact headings, appearance off went from 100.9 m to 14.2 m and true hand-offs
  from 2.63 m to 2.54 m; appearance on lost 0.16 m (2.22 m to 2.38 m). Full tables are in
  ADR-0071.
