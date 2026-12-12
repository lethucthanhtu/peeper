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
    for d in &mut drafts {
        add_top_edges(d, cues, cameras);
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

/// Heights from top edges whose line of sight hits the outline: `h + d tan(e)`.
fn add_top_edges(d: &mut Draft, cues: &CueSet, cameras: &[CameraFinding]) {
    for te in &cues.top_edges {
        let (Some(cam), Some(cam_h)) = (
            cues.cameras.iter().find(|c| c.id == te.camera),
            height_of(cameras, te.camera),
        ) else {
            continue;
        };
        let far = add(
            cam.xy,
            [te.bearing_rad.sin() * 1000.0, te.bearing_rad.cos() * 1000.0],
        );
        let hit = segments(d)
            .iter()
            .filter_map(|&(p, q)| {
                let (t, u) = crossing(cam.xy, far, p, q)?;
                ((0.0..=1.0).contains(&u) && t > 0.0).then_some(t * 1000.0)
            })
            .min_by(f32::total_cmp);
        let Some(range) = hit else { continue };
        let tan = te.elevation_rad.tan();
        let sec2 = 1.0 + tan * tan;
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
