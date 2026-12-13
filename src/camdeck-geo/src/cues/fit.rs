//! Wall lines from anchors, ground-mask boundaries and corners.
//!
//! Lines are seeded from every ground-mask boundary and every pair of anchors, scored by the
//! cues that fall on them in one contiguous run, and accepted greedily, best first, while their
//! support passes the wall rule: two or more tracks, or two independent kinds of cue. A corner
//! near an end of an accepted wall becomes that end.

use super::anchor::{Anchor, AnchorBy};
use super::height::HeightObs;
use super::vec2::{Line, V2, dist, sub};
use super::{CueSet, Support};

/// An anchor this close to a line (or within two of its sigmas) lies on it.
const LINE_TOL_M: f32 = 0.4;
/// A ground-mask boundary lies on a line when both its ends are this close ...
const EDGE_OFFSET_M: f32 = 0.6;
/// ... and it runs within this angle of it.
const EDGE_ANGLE_RAD: f32 = 10.0 * core::f32::consts::PI / 180.0;
/// A corner this close to a line (or within two of its sigmas) lies on it.
const CORNER_TOL_M: f32 = 0.75;
/// A corner this close to a wall end becomes the end.
const CORNER_SNAP_M: f32 = 1.0;
/// Cues further apart than this along a line belong to different walls.
const MAX_GAP_M: f32 = 3.0;
/// Walls shorter than this are dropped: clutter, not structure.
const MIN_WALL_M: f32 = 1.0;
/// Anchors kept for the search, the best placed first (smallest sigma).
///
/// Every pair of anchors seeds a line and every line scans every cue, so one round costs about
/// `n^3` and rounds repeat once per wall. Beyond a couple of hundred anchors the extra ones are
/// almost all clutter, while a real wall needs only a handful of well-placed ones, so the input
/// is capped here rather than the cost left unbounded: 128 anchors is about 8,000 seeds and
/// about a million cue checks per round.
const MAX_ANCHORS: usize = 128;
/// Ground-mask boundaries kept for the search, smallest sigma first (each seeds one line).
const MAX_GROUND_EDGES: usize = 128;
/// Corners kept for the search, smallest sigma first (they only join lines, never seed them).
const MAX_CORNERS: usize = 128;

/// A wall found by [`walls`].
#[derive(Clone, Debug, PartialEq)]
pub(super) struct WallFit {
    pub ends: [V2; 2],
    pub uncertainty_m: f32,
    pub score: f32,
    pub support: Support,
    pub cameras: Vec<u32>,
    pub heights: Vec<HeightObs>,
}

/// The cues that fall on one candidate line, as indices.
#[derive(Clone, Debug, Default)]
struct Members {
    anchors: Vec<usize>,
    edges: Vec<usize>,
    corners: Vec<usize>,
}

/// Cues already given to a wall.
struct Used {
    anchors: Vec<bool>,
    edges: Vec<bool>,
    corners: Vec<bool>,
}

/// Every wall the cues support, best first.
pub(super) fn walls(cues: &CueSet, anchors: &[Anchor]) -> Vec<WallFit> {
    let mut used = Used {
        anchors: dropped(anchors.len(), MAX_ANCHORS, |i| anchors[i].sigma_m),
        edges: dropped(cues.ground_edges.len(), MAX_GROUND_EDGES, |i| {
            cues.ground_edges[i].sigma_m
        }),
        corners: dropped(cues.corners.len(), MAX_CORNERS, |i| cues.corners[i].sigma_m),
    };
    let mut out = Vec::new();
    while let Some(m) = best_candidate(cues, anchors, &used) {
        if let Some(wall) = build(cues, anchors, &m) {
            out.push(wall);
        }
        m.anchors.iter().for_each(|&i| used.anchors[i] = true);
        m.edges.iter().for_each(|&i| used.edges[i] = true);
        m.corners.iter().for_each(|&i| used.corners[i] = true);
    }
    out
}

/// For `n` cues, `true` for all but the `cap` with the smallest sigma (a NaN sigma ranks last),
/// so the search treats the rest as already used.
fn dropped(n: usize, cap: usize, sigma: impl Fn(usize) -> f32) -> Vec<bool> {
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| sigma(a).total_cmp(&sigma(b)));
    let mut out = vec![false; n];
    order.into_iter().skip(cap).for_each(|i| out[i] = true);
    out
}

fn seeds(cues: &CueSet, anchors: &[Anchor], used: &Used) -> Vec<Line> {
    let mut lines: Vec<Line> = cues
        .ground_edges
        .iter()
        .zip(&used.edges)
        .filter(|&(_, &u)| !u)
        .filter_map(|(e, _)| Line::through(e.ends[0], e.ends[1]))
        .collect();
    let free: Vec<&Anchor> = anchors
        .iter()
        .zip(&used.anchors)
        .filter(|&(_, &u)| !u)
        .map(|(a, _)| a)
        .collect();
    for (i, a) in free.iter().enumerate() {
        for b in &free[i + 1..] {
            if dist(a.at, b.at) >= 0.5 {
                lines.extend(Line::through(a.at, b.at));
            }
        }
    }
    lines
}

/// The best-scoring candidate that passes the wall rule.
fn best_candidate(cues: &CueSet, anchors: &[Anchor], used: &Used) -> Option<Members> {
    seeds(cues, anchors, used)
        .into_iter()
        .filter_map(|line| {
            let m = members(cues, anchors, used, &line);
            let s = support(anchors, &m);
            let passes = s.tracks >= 2 || s.kinds() >= 2;
            passes.then(|| (score(&s), m))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, m)| m)
}

/// Which cue a run item is, by index into its list.
#[derive(Clone, Copy)]
enum Member {
    Anchor(usize),
    Edge(usize),
    Corner(usize),
}

/// A cue's extent `lo..=hi` along a line and its weight in a run.
#[derive(Clone, Copy)]
struct Item {
    lo: f32,
    hi: f32,
    weight: f32,
    member: Member,
}

impl Item {
    fn at(s: f32, weight: f32, member: Member) -> Self {
        Item {
            lo: s,
            hi: s,
            weight,
            member,
        }
    }
}

/// Free cues on `line`, kept to the best contiguous run.
fn members(cues: &CueSet, anchors: &[Anchor], used: &Used, line: &Line) -> Members {
    let mut items: Vec<Item> = Vec::new();
    for (i, a) in anchors.iter().enumerate() {
        if !used.anchors[i] && line.offset(a.at) <= LINE_TOL_M.max(2.0 * a.sigma_m) {
            let s = line.along(a.at);
            items.push(Item::at(s, 1.0, Member::Anchor(i)));
        }
    }
    for (i, e) in cues.ground_edges.iter().enumerate() {
        let on = e.ends.iter().all(|&p| line.offset(p) <= EDGE_OFFSET_M)
            && line.angle_to(sub(e.ends[1], e.ends[0])) <= EDGE_ANGLE_RAD;
        if !used.edges[i] && on {
            let (a, b) = (line.along(e.ends[0]), line.along(e.ends[1]));
            items.push(Item {
                lo: a.min(b),
                hi: a.max(b),
                weight: 1.5,
                member: Member::Edge(i),
            });
        }
    }
    for (i, c) in cues.corners.iter().enumerate() {
        if !used.corners[i] && line.offset(c.at) <= CORNER_TOL_M.max(2.0 * c.sigma_m) {
            let s = line.along(c.at);
            items.push(Item::at(s, 2.0, Member::Corner(i)));
        }
    }
    items.sort_by(|a, b| a.lo.total_cmp(&b.lo));
    let mut runs: Vec<Vec<Item>> = Vec::new();
    let mut reach = f32::MIN;
    for it in items {
        match runs.last_mut() {
            Some(run) if it.lo <= reach + MAX_GAP_M => run.push(it),
            _ => runs.push(vec![it]),
        }
        reach = reach.max(it.hi);
    }
    let best = runs.into_iter().max_by(|a, b| {
        let w = |r: &Vec<Item>| r.iter().map(|i| i.weight).sum::<f32>();
        w(a).total_cmp(&w(b))
    });
    let mut m = Members::default();
    for it in best.unwrap_or_default() {
        match it.member {
            Member::Anchor(i) => m.anchors.push(i),
            Member::Edge(i) => m.edges.push(i),
            Member::Corner(i) => m.corners.push(i),
        }
    }
    m
}

fn support(anchors: &[Anchor], m: &Members) -> Support {
    let mut tracks: Vec<(u32, u32)> = m
        .anchors
        .iter()
        .map(|&i| (anchors[i].camera, anchors[i].track))
        .collect();
    tracks.sort_unstable();
    tracks.dedup();
    let crossings = m
        .anchors
        .iter()
        .filter(|&&i| matches!(anchors[i].by, AnchorBy::Crossing(_)))
        .count();
    Support {
        tracks: tracks.len() as u32,
        ground_edges: m.edges.len() as u32,
        corners: m.corners.len() as u32,
        crossings: crossings as u32,
        top_edges: 0,
        panorama: 0,
    }
}

fn score(s: &Support) -> f32 {
    s.tracks as f32
        + 1.5 * s.ground_edges as f32
        + 2.0 * s.corners as f32
        + 0.5 * s.crossings as f32
}

/// Refits the line, finds its extent and snaps ends to corners; `None` for a too-short wall.
fn build(cues: &CueSet, anchors: &[Anchor], m: &Members) -> Option<WallFit> {
    let mut pts: Vec<(V2, f32)> = Vec::new();
    for &i in &m.anchors {
        let s = anchors[i].sigma_m.max(0.05);
        pts.push((anchors[i].at, 1.0 / (s * s)));
    }
    for &i in &m.edges {
        let e = &cues.ground_edges[i];
        let s = e.sigma_m.max(0.02);
        pts.extend(e.ends.iter().map(|&p| (p, 2.0 / (s * s))));
    }
    for &i in &m.corners {
        let s = cues.corners[i].sigma_m.max(0.02);
        pts.push((cues.corners[i].at, 2.0 / (s * s)));
    }
    let line = Line::fit(&pts)?;
    let along: Vec<f32> = pts.iter().map(|(p, _)| line.along(*p)).collect();
    let mut lo = along.iter().copied().fold(f32::MAX, f32::min);
    let mut hi = along.iter().copied().fold(f32::MIN, f32::max);
    for &i in &m.corners {
        let s = line.along(cues.corners[i].at);
        if (s - lo).abs() <= CORNER_SNAP_M || s < lo {
            lo = s;
        } else if (s - hi).abs() <= CORNER_SNAP_M || s > hi {
            hi = s;
        }
    }
    if hi - lo < MIN_WALL_M {
        return None;
    }
    let s = support(anchors, m);
    let mut cameras: Vec<u32> = m.anchors.iter().map(|&i| anchors[i].camera).collect();
    cameras.extend(m.edges.iter().map(|&i| cues.ground_edges[i].camera));
    cameras.extend(m.corners.iter().map(|&i| cues.corners[i].camera));
    cameras.sort_unstable();
    cameras.dedup();
    Some(WallFit {
        ends: [line.at(lo), line.at(hi)],
        uncertainty_m: uncertainty(&line, &pts),
        score: score(&s),
        support: s,
        cameras,
        heights: m
            .anchors
            .iter()
            .filter_map(|&i| anchors[i].height)
            .collect(),
    })
}

/// Weighted RMS offset of the fitted points, with a floor from their own sigmas.
fn uncertainty(line: &Line, pts: &[(V2, f32)]) -> f32 {
    let w: f32 = pts.iter().map(|(_, w)| w).sum();
    let rms = (pts
        .iter()
        .map(|(p, pw)| pw * line.offset(*p).powi(2))
        .sum::<f32>()
        / w)
        .sqrt();
    let floor = (1.0 / w).sqrt();
    rms.hypot(floor).max(0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// SplitMix64 as a uniform value in `[lo, hi)`; the crate takes no `rand`.
    struct Noise(u64);

    impl Noise {
        fn range(&mut self, lo: f32, hi: f32) -> f32 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            lo + (hi - lo) * ((z >> 40) as f32 / (1u64 << 24) as f32)
        }
    }

    fn anchor(track: u32, at: V2, sigma_m: f32) -> Anchor {
        Anchor {
            camera: track % 3,
            track,
            at,
            sigma_m,
            by: AnchorBy::Crossing(9),
            height: None,
        }
    }

    #[test]
    fn thousands_of_noisy_anchors_finish_quickly_and_keep_the_real_wall() {
        let mut noise = Noise(7);
        let mut anchors: Vec<Anchor> = (0..4000)
            .map(|i| {
                let at = [noise.range(-20.0, 20.0), noise.range(-20.0, 20.0)];
                anchor(i, at, noise.range(0.3, 0.5))
            })
            .collect();
        // A real wall along y = 5, x in [-2, 7], seen by ten tracks that are placed well.
        anchors.extend((0..10).map(|k| anchor(90_000 + k, [-2.0 + k as f32, 5.0], 0.05)));
        let cues = CueSet::default();
        let start = Instant::now();
        let found = walls(&cues, &anchors);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(20), "took {took:?}");
        let real = found.iter().any(|w| {
            let (lo, hi) = (
                w.ends[0][0].min(w.ends[1][0]),
                w.ends[0][0].max(w.ends[1][0]),
            );
            w.ends.iter().all(|p| (p[1] - 5.0).abs() < 0.5) && lo <= -1.0 && hi >= 6.0
        });
        assert!(real, "{found:?}");
    }
}
