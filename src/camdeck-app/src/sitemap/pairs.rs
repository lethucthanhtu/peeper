//! Pairwise evidence for the solve from what two cameras saw at the same moment (spec 9.3).
//!
//! All cameras take still `n` at the same time. The people two cameras show in still `n` are
//! paired by [`pair_seen`] (ADR-0067): by their looks when the owner left appearance on, else only
//! when each camera shows exactly one person. A paired person is one point in two frames: their
//! feet, projected onto each camera's ground. A few such points that agree on one shift and turn
//! make a link; the solver (`camdeck_geo::solve`) does the agreeing and drops the rest. Cameras
//! that do not overlap give points that do not agree, so they get no link.
//!
//! The solver alone believes a pair when only 3 of its points agree, however many there are, and
//! a single-person guess pairs strangers often (the evaluation tool measures 18 % correct links
//! that way). So a pair is also required to agree on at least half of its points, which brings
//! the links to 100 % correct there. The link carries the mean confidence of its pairings times
//! that agreeing share, so a firm link outweighs a weak one when they disagree.
//!
//! Transit evidence needs the live stories, which do not exist at build time, so it is not used
//! here.

use camdeck_geo::solve::{PairEvidence, Placement, WeightedEvidence, solve_poses};
use camdeck_geo::{Method, PinholeCamera, Source};
use camdeck_sitemap::Hist;
use camdeck_sitemap::pairing::pair_seen;

use super::analysis::{CameraAnalysis, Sighting};

/// Fewest paired people before the pair of cameras is offered to the solver.
const MIN_PAIRS: usize = 3;
/// Least distance, in metres, between the two farthest points of each frame. A person who
/// stood still gives points that fix the shift but not the turn.
const MIN_SPREAD_M: f32 = 1.0;

/// A shared point pair is an inlier when the placement maps it this close to its partner, metres.
const INLIER_M: f32 = 1.0;
/// Share of the points that must be inliers for a pair of cameras to be believed.
pub const MIN_INLIER_SHARE: f32 = 0.5;

/// A paired person: the foot on each camera's ground and how far the pairing is trusted.
type Matched = ([f32; 2], [f32; 2], f32);

/// Shared-point evidence for every pair of `cams` (indices into `cams`, first below second) that
/// has enough of it. `appearance` is the owner's setting: when off, looks are ignored.
pub fn pair_evidence(cams: &[&CameraAnalysis], appearance: bool) -> Vec<WeightedEvidence> {
    let pinholes: Vec<Option<PinholeCamera>> = cams.iter().map(|c| c.pinhole()).collect();
    let mut out = Vec::new();
    for a in 0..cams.len() {
        for b in a + 1..cams.len() {
            let (Some(pa), Some(pb)) = (&pinholes[a], &pinholes[b]) else {
                continue;
            };
            let matched = matched(cams[a], cams[b], (pa, pb), appearance);
            let pairs: Vec<([f32; 2], [f32; 2])> = matched.iter().map(|m| (m.0, m.1)).collect();
            if pairs.len() < MIN_PAIRS
                || spread(&pairs, 0) < MIN_SPREAD_M
                || spread(&pairs, 1) < MIN_SPREAD_M
            {
                continue;
            }
            let share = agree_share(&pairs);
            if share < MIN_INLIER_SHARE {
                continue;
            }
            let mean = matched.iter().map(|m| m.2).sum::<f32>() / matched.len() as f32;
            out.push(WeightedEvidence {
                a,
                b,
                evidence: PairEvidence::SharedPoints(pairs),
                confidence: (mean * share).clamp(f32::EPSILON, 1.0),
            });
        }
    }
    out
}

/// Share of `pairs` the solver's own placement of a second camera maps onto their partners; zero
/// when it does not place the camera from them.
fn agree_share(pairs: &[([f32; 2], [f32; 2])]) -> f32 {
    let evidence = [(0, 1, PairEvidence::SharedPoints(pairs.to_vec()))];
    let Some(Some(p)) = solve_poses(2, &evidence).get(1).copied() else {
        return 0.0;
    };
    if p.position.source == Source::Auto(Method::SharedFeatures) {
        inlier_share(pairs, &p)
    } else {
        0.0
    }
}

/// Share of `pairs` whose second point, placed by `p`, lands within [`INLIER_M`] of the first.
pub fn inlier_share(pairs: &[([f32; 2], [f32; 2])], p: &Placement) -> f32 {
    let (s, c) = p.yaw.sin_cos();
    let inliers = pairs
        .iter()
        .filter(|(a, b)| {
            let x = c * b[0] + s * b[1] + p.position.value[0];
            let y = -s * b[0] + c * b[1] + p.position.value[1];
            (x - a[0]).hypot(y - a[1]) <= INLIER_M
        })
        .count();
    inliers as f32 / pairs.len().max(1) as f32
}

/// The people both cameras saw in the same still, paired by [`pair_seen`], as ground points.
/// A pairing whose foot is above either camera's horizon is dropped.
fn matched(
    a: &CameraAnalysis,
    b: &CameraAnalysis,
    (pa, pb): (&PinholeCamera, &PinholeCamera),
    appearance: bool,
) -> Vec<Matched> {
    let mut out = Vec::new();
    for still in stills(a) {
        let (sa, sb) = (in_still(a, still), in_still(b, still));
        if sa.is_empty() || sb.is_empty() {
            continue;
        }
        let (la, lb) = (looks(&sa), looks(&sb));
        for p in pair_seen(&la, &lb, appearance) {
            if let (Some(ga), Some(gb)) = (
                pa.image_to_ground(sa[p.a].foot),
                pb.image_to_ground(sb[p.b].foot),
            ) {
                out.push((ga, gb, p.confidence));
            }
        }
    }
    out
}

/// The distinct still numbers `cam` has sightings in, ascending.
fn stills(cam: &CameraAnalysis) -> Vec<u8> {
    let mut v: Vec<u8> = cam.seen.iter().map(|s| s.still).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The sightings of `cam` in still number `still`.
fn in_still(cam: &CameraAnalysis, still: u8) -> Vec<&Sighting> {
    cam.seen.iter().filter(|s| s.still == still).collect()
}

/// The look of each sighting, `None` where none was taken.
fn looks<'a>(seen: &[&'a Sighting]) -> Vec<Option<&'a Hist>> {
    seen.iter()
        .map(|s| s.look.as_ref().map(|l| l.hist()))
        .collect()
}

/// Largest distance between two points of frame `side` (0 for the first camera's, 1 for the
/// second's).
fn spread(pairs: &[([f32; 2], [f32; 2])], side: usize) -> f32 {
    let at = |p: &([f32; 2], [f32; 2])| if side == 0 { p.0 } else { p.1 };
    let mut far = 0.0_f32;
    for (i, p) in pairs.iter().enumerate() {
        for q in &pairs[i + 1..] {
            let (p, q) = (at(p), at(q));
            far = far.max((p[0] - q[0]).hypot(p[1] - q[1]));
        }
    }
    far
}

#[cfg(test)]
mod tests;
