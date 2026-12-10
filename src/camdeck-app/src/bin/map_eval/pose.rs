//! Camera placement from the evidence, its error, and the blind spots of the resulting map.

use std::collections::BTreeMap;

use camdeck_app::sitemap::{MIN_INLIER_SHARE, inlier_share};
use camdeck_geo::grid::{BlindSpot as GridSpot, OccupancyGrid};
use camdeck_geo::solve::{PairEvidence, Placement, WeightedEvidence, solve_poses};
use camdeck_geo::synth::{SEE_RANGE_M, Yard};
use camdeck_geo::{Method, PinholeCamera, Source};

use crate::evidence::{PointPairs, Shared};

/// A blind spot is found when an estimated one lies this close to the middle of the true gap.
const BLIND_HIT_M: f32 = 4.0;
/// Margin around the cameras the occupancy grid covers, metres.
const GRID_MARGIN_M: f32 = SEE_RANGE_M + 2.0;

/// Which camera pairs the shared points make overlap.
#[derive(Debug, Default)]
pub struct Overlaps {
    /// Pairs `solve_poses` accepted with shared features.
    pub raw: Vec<(usize, usize)>,
    /// Those whose placement also maps at least half of the point pairs together.
    pub gated: Vec<(usize, usize)>,
    /// Per raw pair, the share of its point pairs the placement maps together.
    pub share: BTreeMap<(usize, usize), f32>,
}

/// Runs the two-camera solve on every pair of shared points.
pub fn overlaps(shared: &PointPairs) -> Overlaps {
    let mut out = Overlaps::default();
    for (&(a, b), pairs) in shared {
        let ev = [(0, 1, PairEvidence::SharedPoints(pairs.clone()))];
        let Some(Some(p)) = solve_poses(2, &ev).get(1).copied() else {
            continue;
        };
        if p.position.source != Source::Auto(Method::SharedFeatures) {
            continue;
        }
        out.raw.push((a, b));
        let share = inlier_share(pairs, &p);
        out.share.insert((a, b), share);
        if share >= MIN_INLIER_SHARE {
            out.gated.push((a, b));
        }
    }
    out
}

/// The evidence for the cameras: the shared points of the pairs in `overlapping` and the transits.
pub fn evidence(
    shared: &PointPairs,
    overlapping: &[(usize, usize)],
    transits: Vec<(usize, usize, PairEvidence)>,
) -> Vec<(usize, usize, PairEvidence)> {
    let mut evidence = transits;
    for pair in overlapping {
        if let Some(pairs) = shared.get(pair) {
            evidence.push((pair.0, pair.1, PairEvidence::SharedPoints(pairs.clone())));
        }
    }
    evidence
}

/// Places the cameras from the shared points of the pairs in `overlapping` and the transits.
pub fn place(
    cams: usize,
    shared: &PointPairs,
    overlapping: &[(usize, usize)],
    transits: Vec<(usize, usize, PairEvidence)>,
) -> Vec<Option<Placement>> {
    solve_poses(cams, &evidence(shared, overlapping, transits))
}

/// Weighted evidence from the shared points of the gated pairs, trusted as the app does (mean
/// pairing confidence times the agreeing share), plus the given evidence.
pub fn weighted_evidence(
    shared: &Shared,
    overlaps: &Overlaps,
    mut evidence: Vec<WeightedEvidence>,
) -> Vec<WeightedEvidence> {
    for &(a, b) in &overlaps.gated {
        if let Some(pairs) = shared.points.get(&(a, b)) {
            let pairing = shared.confidence.get(&(a, b)).copied().unwrap_or(0.0);
            let share = overlaps.share.get(&(a, b)).copied().unwrap_or(0.0);
            evidence.push(WeightedEvidence {
                a,
                b,
                evidence: PairEvidence::SharedPoints(pairs.clone()),
                confidence: pairing * share,
            });
        }
    }
    evidence
}

/// Every piece of `evidence` fully trusted, as `solve_poses` takes it.
pub fn trusted(evidence: Vec<(usize, usize, PairEvidence)>) -> Vec<WeightedEvidence> {
    evidence
        .into_iter()
        .map(|(a, b, evidence)| WeightedEvidence {
            a,
            b,
            evidence,
            confidence: 1.0,
        })
        .collect()
}

/// How far the placed cameras (all but camera 0) are from the truth.
#[derive(Debug, Default)]
pub struct PoseErrors {
    /// Cameras that could be placed.
    pub placed: usize,
    /// Cameras that should be placed.
    pub total: usize,
    /// Position error of each placed camera, metres.
    pub pos_m: Vec<f64>,
    /// Heading error of each placed camera, degrees.
    pub yaw_deg: Vec<f64>,
}

/// Compares `placements` with the yard (camera 0 is the origin, heading 0).
pub fn errors(yard: &Yard, placements: &[Option<Placement>]) -> PoseErrors {
    let mut out = PoseErrors {
        total: yard.cameras.len().saturating_sub(1),
        ..PoseErrors::default()
    };
    for (i, p) in placements.iter().enumerate().skip(1) {
        let Some(p) = p else { continue };
        let (_, pos, yaw) = yard.cameras[i];
        out.placed += 1;
        out.pos_m.push(f64::from(
            (p.position.value[0] - pos[0]).hypot(p.position.value[1] - pos[1]),
        ));
        out.yaw_deg
            .push(f64::from(wrap(p.yaw - yaw).abs().to_degrees()));
    }
    out
}

pub(crate) fn wrap(a: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let r = a.rem_euclid(tau);
    if r > std::f32::consts::PI { r - tau } else { r }
}

/// Blind spots of the map built from the estimated cameras and placements.
#[derive(Debug, Default)]
pub struct BlindResult {
    /// True blind spots with an estimated one within reach.
    pub hits: usize,
    /// True blind spots.
    pub truth: usize,
    /// Blind spots the estimated map has.
    pub found: usize,
}

/// Paints each placed camera's view cone on a grid and compares its blind spots with the truth
/// (the gaps of the route between two cameras).
pub fn blind_spots(
    yard: &Yard,
    cams: &[Option<PinholeCamera>],
    placements: &[Option<Placement>],
) -> BlindResult {
    let spots = estimated_spots(cams, placements);
    let mut out = BlindResult {
        truth: yard.truth.blind_spots.len(),
        found: spots.len(),
        hits: 0,
    };
    for t in &yard.truth.blind_spots {
        let mid = [
            (t.from_pos[0] + t.to_pos[0]) / 2.0,
            (t.from_pos[1] + t.to_pos[1]) / 2.0,
        ];
        let nearest = spots
            .iter()
            .map(|s| (s.centroid_m[0] - mid[0]).hypot(s.centroid_m[1] - mid[1]))
            .min_by(f32::total_cmp);
        out.hits += usize::from(nearest.is_some_and(|d| d <= BLIND_HIT_M));
    }
    out
}

fn estimated_spots(
    cams: &[Option<PinholeCamera>],
    placements: &[Option<Placement>],
) -> Vec<GridSpot> {
    let placed: Vec<(usize, &PinholeCamera, &Placement)> = cams
        .iter()
        .zip(placements)
        .enumerate()
        .filter_map(|(i, (c, p))| Some((i, c.as_ref()?, p.as_ref()?)))
        .collect();
    if placed.is_empty() {
        return Vec::new();
    }
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (_, _, p) in &placed {
        for k in 0..2 {
            lo[k] = lo[k].min(p.position.value[k] - GRID_MARGIN_M);
            hi[k] = hi[k].max(p.position.value[k] + GRID_MARGIN_M);
        }
    }
    let mut grid = OccupancyGrid::covering(lo, hi);
    for (i, cam, p) in placed {
        let (near, far) = reach(cam);
        let (s, c) = p.yaw.sin_cos();
        let apex = [
            p.position.value[0] + s * near,
            p.position.value[1] + c * near,
        ];
        let half_fov = (cam.cx / cam.f_px).atan();
        grid.mark_cone(i as u8, apex, p.yaw, half_fov, far - near);
    }
    grid.blind_spots()
}

/// Nearest and farthest ground distance the camera sees along its axis, metres.
pub(crate) fn reach(cam: &PinholeCamera) -> (f32, f32) {
    let ahead = |px| cam.image_to_ground(px).map(|g: [f32; 2]| g[1]);
    let near = ahead([cam.cx, 2.0 * cam.cy - 1.0]).unwrap_or(0.0).max(0.0);
    let far = ahead([cam.cx, 0.0]).unwrap_or(SEE_RANGE_M).min(SEE_RANGE_M);
    (near, far.max(near + 1.0))
}
