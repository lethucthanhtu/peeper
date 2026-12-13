//! Walls into structures: corners close buildings, top edges measure heights, panorama edges
//! add coverage.

use super::cameras::height_of;
use super::fit::WallFit;
use super::height::{HeightObs, fuse};
use super::vec2::{V2, add, bearing, crossing, dist, sub, unit};
use super::{CameraFinding, CueSet, FoundKind, FoundStructure, Support};

/// Two wall ends this close meet at a corner.
const CORNER_MEET_M: f32 = 1.0;
/// Walls meeting at a corner close a building only when they are this near square ...
const SQUARE_TOL_RAD: f32 = 20.0 * core::f32::consts::PI / 180.0;
/// ... and both are at least this long.
const MIN_FACE_M: f32 = 2.5;
/// A panorama edge this close in bearing to a structure corner covers it.
const PANORAMA_TOL_RAD: f32 = 5.0 * core::f32::consts::PI / 180.0;
/// Confidence grows with support score as `1 - exp(-score / CONFIDENCE_SCALE)`.
const CONFIDENCE_SCALE: f32 = 3.0;

/// A structure before its height is fused.
struct Draft {
    kind: FoundKind,
    points: Vec<V2>,
    uncertainty_m: f32,
    score: f32,
    support: Support,
    cameras: Vec<u32>,
    heights: Vec<HeightObs>,
}

/// Buildings from walls meeting at corners, the rest as walls; then heights and coverage.
pub(super) fn assemble(
    cues: &CueSet,
    cameras: &[CameraFinding],
    walls: Vec<WallFit>,
) -> Vec<FoundStructure> {
    let mut drafts = pair_buildings(walls);
    add_top_edges(&mut drafts, cues, cameras);
    for d in &mut drafts {
        add_panorama(d, cues);
    }
    drafts.into_iter().map(finish).collect()
}

fn pair_buildings(walls: Vec<WallFit>) -> Vec<Draft> {
    let mut taken = vec![false; walls.len()];
    let mut out = Vec::new();
    for i in 0..walls.len() {
        if taken[i] {
            continue;
        }
        let partner = (i + 1..walls.len())
            .filter(|&j| !taken[j])
            .find_map(|j| corner_ring(&walls[i], &walls[j]).map(|ring| (j, ring)));
        match partner {
            Some((j, ring)) => {
                taken[i] = true;
                taken[j] = true;
                out.push(merge(&walls[i], &walls[j], ring));
            }
            None => {
                taken[i] = true;
                out.push(wall_draft(&walls[i]));
            }
        }
    }
    out
}

/// The parallelogram two walls close when they meet near square at a corner.
fn corner_ring(a: &WallFit, b: &WallFit) -> Option<Vec<V2>> {
    let (len_a, len_b) = (dist(a.ends[0], a.ends[1]), dist(b.ends[0], b.ends[1]));
    if len_a < MIN_FACE_M || len_b < MIN_FACE_M {
        return None;
    }
    let (da, db) = (
        unit(sub(a.ends[1], a.ends[0]))?,
        unit(sub(b.ends[1], b.ends[0]))?,
    );
    let off_square = (da[0] * db[0] + da[1] * db[1]).abs().min(1.0).asin();
    if off_square > SQUARE_TOL_RAD {
        return None;
    }
    let (ia, ib) = (0..2)
        .flat_map(|ia| (0..2).map(move |ib| (ia, ib)))
        .min_by(|&(a1, b1), &(a2, b2)| {
            dist(a.ends[a1], b.ends[b1]).total_cmp(&dist(a.ends[a2], b.ends[b2]))
        })?;
    if dist(a.ends[ia], b.ends[ib]) > CORNER_MEET_M {
        return None;
    }
    let (t, _) = crossing(a.ends[0], a.ends[1], b.ends[0], b.ends[1])?;
    let corner = add(
        a.ends[0],
        [
            t * (a.ends[1][0] - a.ends[0][0]),
            t * (a.ends[1][1] - a.ends[0][1]),
        ],
    );
    let (far_a, far_b) = (a.ends[1 - ia], b.ends[1 - ib]);
    let opposite = sub(add(far_a, far_b), corner);
    Some(vec![corner, far_a, opposite, far_b])
}

fn wall_draft(w: &WallFit) -> Draft {
    Draft {
        kind: FoundKind::Wall,
        points: w.ends.to_vec(),
        uncertainty_m: w.uncertainty_m,
        score: w.score,
        support: w.support,
        cameras: w.cameras.clone(),
        heights: w.heights.clone(),
    }
}

fn merge(a: &WallFit, b: &WallFit, ring: Vec<V2>) -> Draft {
    let mut cameras: Vec<u32> = a.cameras.iter().chain(&b.cameras).copied().collect();
    cameras.sort_unstable();
    cameras.dedup();
    let (sa, sb) = (a.support, b.support);
    Draft {
        kind: FoundKind::Building,
        points: ring,
        uncertainty_m: a.uncertainty_m.max(b.uncertainty_m),
        score: a.score + b.score,
        support: Support {
            tracks: sa.tracks + sb.tracks,
            ground_edges: sa.ground_edges + sb.ground_edges,
            corners: sa.corners + sb.corners,
            crossings: sa.crossings + sb.crossings,
            top_edges: 0,
            panorama: 0,
        },
        cameras,
        heights: a.heights.iter().chain(&b.heights).copied().collect(),
    }
}

/// The outline's segments: open for a wall, closed for a building.
fn segments(d: &Draft) -> Vec<(V2, V2)> {
    let n = d.points.len();
    let closed = d.kind == FoundKind::Building;
    let count = if closed { n } else { n.saturating_sub(1) };
    (0..count)
        .map(|i| (d.points[i], d.points[(i + 1) % n]))
        .collect()
}

/// Distance along the ray from `from` to `far` at which it first meets the outline of `d`.
fn first_hit(d: &Draft, from: V2, far: V2, reach: f32) -> Option<f32> {
    segments(d)
        .iter()
        .filter_map(|&(p, q)| {
            let (t, u) = crossing(from, far, p, q)?;
            ((0.0..=1.0).contains(&u) && t > 0.0).then_some(t * reach)
        })
        .min_by(f32::total_cmp)
}

/// Heights from top edges whose line of sight hits an outline: `h + d tan(e)`.
///
/// A sighting measures only the nearest structure its line of sight meets: one behind it on the
/// same bearing is hidden by it, so its top is not what was seen.
fn add_top_edges(drafts: &mut [Draft], cues: &CueSet, cameras: &[CameraFinding]) {
    const REACH_M: f32 = 1000.0;
    for te in &cues.top_edges {
        if !(te.bearing_rad.is_finite() && te.elevation_rad.is_finite() && te.sigma_rad.is_finite())
        {
            continue;
        }
        let (Some(cam), Some(cam_h)) = (
            cues.cameras.iter().find(|c| c.id == te.camera),
            height_of(cameras, te.camera),
        ) else {
            continue;
        };
        let far = add(
            cam.xy,
            [
                te.bearing_rad.sin() * REACH_M,
                te.bearing_rad.cos() * REACH_M,
            ],
        );
        let Some((i, range)) = drafts
            .iter()
            .enumerate()
            .filter_map(|(i, d)| first_hit(d, cam.xy, far, REACH_M).map(|range| (i, range)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        else {
            continue;
        };
        let tan = te.elevation_rad.tan();
        let sec2 = 1.0 + tan * tan;
        let d = &mut drafts[i];
        let sigma = cam_h
            .cov
            .max(0.0)
            .sqrt()
            .hypot(range * sec2 * te.sigma_rad)
            .hypot(tan * d.uncertainty_m)
            .max(0.05);
        d.heights.push(HeightObs::Measured {
            value: cam_h.value + range * tan,
            sigma,
        });
        d.support.top_edges += 1;
        if !d.cameras.contains(&te.camera) {
            d.cameras.push(te.camera);
            d.cameras.sort_unstable();
        }
    }
}

/// Panorama edges at a corner's bearing: coverage only, the outline never moves.
fn add_panorama(d: &mut Draft, cues: &CueSet) {
    for pc in &cues.panorama {
        let Some(cam) = cues.cameras.iter().find(|c| c.id == pc.camera) else {
            continue;
        };
        let covers = d.points.iter().any(|&p| {
            let diff = (bearing(cam.xy, p) - pc.bearing_rad).rem_euclid(core::f32::consts::TAU);
            diff.min(core::f32::consts::TAU - diff) <= PANORAMA_TOL_RAD
        });
        if covers {
            d.support.panorama += 1;
            if !d.cameras.contains(&pc.camera) {
                d.cameras.push(pc.camera);
                d.cameras.sort_unstable();
            }
        }
    }
}

fn finish(d: Draft) -> FoundStructure {
    FoundStructure {
        kind: d.kind,
        points: d.points,
        height: fuse(&d.heights),
        uncertainty_m: d.uncertainty_m,
        confidence: (1.0 - (-d.score / CONFIDENCE_SCALE).exp()).clamp(0.05, 0.99),
        cameras: d.cameras,
        support: d.support,
    }
}

#[cfg(test)]
mod tests {
    use super::super::cameras::resolve;
    use super::super::{CameraCue, TopEdgeCue};
    use super::*;
    use crate::estimate::{Estimate, Method, Source};

    const CAM_H: f32 = 4.0;

    fn cues_with(top_edges: Vec<TopEdgeCue>) -> CueSet {
        CueSet {
            cameras: vec![CameraCue {
                id: 0,
                xy: [0.0, 0.0],
                xy_sigma_m: 0.1,
                height: Some(Estimate {
                    value: CAM_H,
                    cov: 0.01,
                    source: Source::Auto(Method::PersonHeight),
                }),
                view: None,
                people: Vec::new(),
            }],
            top_edges,
            ..CueSet::default()
        }
    }

    /// A wall across the bearing north at distance `y`.
    fn wall_at(y: f32) -> WallFit {
        WallFit {
            ends: [[-3.0, y], [3.0, y]],
            uncertainty_m: 0.05,
            score: 4.0,
            support: Support::default(),
            cameras: vec![0],
            heights: Vec::new(),
        }
    }

    /// The camera sees the top of a structure `height` tall at `y` metres north.
    fn top_edge(y: f32, height: f32) -> TopEdgeCue {
        TopEdgeCue {
            camera: 0,
            bearing_rad: 0.0,
            elevation_rad: ((height - CAM_H) / y).atan(),
            sigma_rad: 0.005,
        }
    }

    fn run(cues: &CueSet, walls: Vec<WallFit>) -> Vec<FoundStructure> {
        assemble(cues, &resolve(&cues.cameras), walls)
    }

    #[test]
    fn top_edge_measures_only_the_nearest_wall_on_its_bearing() {
        // A low wall at 5 m hides nothing of a tall wall at 10 m: both lie on bearing 0. The
        // sighting is the near wall's top edge and must not become the far wall's height.
        let cues = cues_with(vec![top_edge(5.0, 1.0)]);
        let found = run(&cues, vec![wall_at(5.0), wall_at(10.0)]);
        assert_eq!(found.len(), 2);
        let (near, far) = (&found[0], &found[1]);
        let est = near.height.estimate.map_or(f32::NAN, |e| e.value);
        assert!((est - 1.0).abs() < 0.15, "{:?}", near.height);
        assert_eq!(near.support.top_edges, 1);
        assert_eq!(far.support.top_edges, 0);
        assert!(far.height.is_unknown(), "{:?}", far.height);
    }

    #[test]
    fn far_wall_keeps_the_height_its_own_cue_measures() {
        // Far wall alone on the bearing: the same elevation maths gives its true height.
        let cues = cues_with(vec![top_edge(10.0, 3.0)]);
        let found = run(&cues, vec![wall_at(10.0)]);
        let est = found[0].height.estimate.map_or(f32::NAN, |e| e.value);
        assert!((est - 3.0).abs() < 0.2, "{:?}", found[0].height);
    }

    #[test]
    fn nan_elevation_is_not_counted_as_a_top_edge() {
        let mut bad = top_edge(5.0, 1.0);
        bad.elevation_rad = f32::NAN;
        let mut bad_sigma = top_edge(5.0, 1.0);
        bad_sigma.sigma_rad = f32::NAN;
        let cues = cues_with(vec![bad, bad_sigma, top_edge(5.0, 1.0)]);
        let found = run(&cues, vec![wall_at(5.0)]);
        assert_eq!(found[0].support.top_edges, 1);
    }
}
