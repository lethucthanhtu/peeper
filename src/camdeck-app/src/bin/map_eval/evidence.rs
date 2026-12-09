//! Pairwise evidence for `solve_poses` built from what the cameras saw: transit times between
//! cameras and ground points two cameras saw at the same moment.

use std::collections::BTreeMap;

use camdeck_geo::PinholeCamera;
use camdeck_geo::solve::PairEvidence;

use crate::scenario::Scenario;
use crate::story_run::{Run, TrackRec, foot};

/// Observations at each end of a track used for its exit and entry point and heading.
const END_OBS: usize = 6;
/// Least displacement over those observations for the heading to count, metres.
const MIN_HEADING_M: f32 = 0.3;
/// Fewest hand-offs between two cameras to make transit evidence.
const MIN_TRANSITS: usize = 3;
/// Least gap between leaving one camera and showing up in the next to be a transit, seconds.
const MIN_TRANSIT_S: f32 = 0.5;
/// Most point pairs handed to the solver per camera pair.
const MAX_PAIRS: usize = 300;

/// Ground points of two cameras seen at the same moment, per camera pair `(a, b)` with `a < b`.
pub type PointPairs = BTreeMap<(usize, usize), Vec<([f32; 2], [f32; 2])>>;

/// A person who left one track and showed up in another camera.
#[derive(Clone, Copy, Debug)]
pub struct Handoff {
    /// Index of the track that ended.
    pub from: usize,
    /// Index of the track that started.
    pub to: usize,
    /// Last sighting in `from` to first sighting in `to`, seconds (negative when they overlap).
    pub seconds: f32,
}

/// The true hand-offs: for every walker, each pair of consecutive tracks in different cameras.
pub fn oracle_handoffs(run: &Run) -> Vec<Handoff> {
    let mut by_walker: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, t) in run.confirmed() {
        if let Some(w) = t.walker() {
            by_walker.entry(w).or_default().push(i);
        }
    }
    let mut out = Vec::new();
    for tracks in by_walker.values_mut() {
        tracks.sort_by(|&a, &b| run.tracks[a].first_t.total_cmp(&run.tracks[b].first_t));
        for pair in tracks.windows(2) {
            let (a, b) = (&run.tracks[pair[0]], &run.tracks[pair[1]]);
            if a.cam != b.cam {
                out.push(handoff(run, pair[0], pair[1]));
            }
        }
    }
    out
}

/// The hand-offs the engine linked.
pub fn engine_handoffs(run: &Run) -> Vec<Handoff> {
    run.links
        .iter()
        .map(|l| handoff(run, run.stories[l.story].track, l.to_track))
        .collect()
}

fn handoff(run: &Run, from: usize, to: usize) -> Handoff {
    Handoff {
        from,
        to,
        seconds: run.tracks[to].first_t - run.tracks[from].last_t,
    }
}

/// Transit evidence per ordered camera pair with at least three hand-offs: median exit and entry
/// points, mean headings and the transit times.
pub fn transit_evidence(
    run: &Run,
    handoffs: &[Handoff],
    cams: &[Option<PinholeCamera>],
) -> Vec<(usize, usize, PairEvidence)> {
    let mut groups: BTreeMap<(usize, usize), Vec<&Handoff>> = BTreeMap::new();
    for h in handoffs.iter().filter(|h| h.seconds >= MIN_TRANSIT_S) {
        groups
            .entry((run.tracks[h.from].cam, run.tracks[h.to].cam))
            .or_default()
            .push(h);
    }
    let mut out = Vec::new();
    for ((a, b), hs) in groups {
        if hs.len() < MIN_TRANSITS {
            continue;
        }
        let exits: Vec<Vec<[f32; 2]>> = hs
            .iter()
            .map(|h| end_points(&run.tracks[h.from], cams[a].as_ref(), false))
            .collect();
        let entries: Vec<Vec<[f32; 2]>> = hs
            .iter()
            .map(|h| end_points(&run.tracks[h.to], cams[b].as_ref(), true))
            .collect();
        let (Some(exit_a), Some(entry_b)) = (median_point(&exits), median_point(&entries)) else {
            continue;
        };
        let (Some(dir_a), Some(dir_b)) = (mean_heading(&exits), mean_heading(&entries)) else {
            continue;
        };
        let seconds = hs.iter().map(|h| h.seconds).collect();
        out.push((
            a,
            b,
            PairEvidence::Transit {
                exit_a,
                dir_a,
                entry_b,
                dir_b,
                seconds,
            },
        ));
    }
    out
}

/// Ground points (in the camera's own frame) of the first or last observations of a track.
fn end_points(t: &TrackRec, cam: Option<&PinholeCamera>, start: bool) -> Vec<[f32; 2]> {
    let Some(cam) = cam else { return Vec::new() };
    let obs: Vec<&(f32, [f32; 2])> = if start {
        t.obs.iter().take(END_OBS).collect()
    } else {
        let skip = t.obs.len().saturating_sub(END_OBS);
        t.obs.iter().skip(skip).collect()
    };
    obs.iter()
        .filter_map(|(_, px)| cam.image_to_ground(*px))
        .collect()
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

fn median_point(groups: &[Vec<[f32; 2]>]) -> Option<[f32; 2]> {
    let all: Vec<[f32; 2]> = groups.iter().flatten().copied().collect();
    Some([
        median(all.iter().map(|p| p[0]).collect())?,
        median(all.iter().map(|p| p[1]).collect())?,
    ])
}

/// Circular mean of the headings (0 = +y, clockwise) of the groups that moved far enough.
fn mean_heading(groups: &[Vec<[f32; 2]>]) -> Option<f32> {
    let (mut s, mut c, mut n) = (0.0_f32, 0.0_f32, 0);
    for g in groups {
        let (Some(a), Some(b)) = (g.first(), g.last()) else {
            continue;
        };
        let d = [b[0] - a[0], b[1] - a[1]];
        if d[0].hypot(d[1]) >= MIN_HEADING_M {
            let h = d[0].atan2(d[1]);
            s += h.sin();
            c += h.cos();
            n += 1;
        }
    }
    (n > 0).then(|| s.atan2(c))
}

/// Ground points two cameras saw in the same frame. With `oracle` the pair is the same walker in
/// both cameras; otherwise it is the one person each camera sees when both see exactly one,
/// which is all a real system could assume.
pub fn shared_points(
    scenario: &Scenario,
    cams: &[Option<PinholeCamera>],
    oracle: bool,
) -> PointPairs {
    let mut out = PointPairs::new();
    for f in 0..scenario.frames() {
        let frame = scenario.frame(f);
        for a in 0..cams.len() {
            for b in a + 1..cams.len() {
                let (Some(ca), Some(cb)) = (&cams[a], &cams[b]) else {
                    continue;
                };
                let in_a: Vec<_> = frame.iter().filter(|d| d.cam == a).collect();
                let in_b: Vec<_> = frame.iter().filter(|d| d.cam == b).collect();
                for (da, db) in matches(&in_a, &in_b, oracle) {
                    if let (Some(pa), Some(pb)) =
                        (ca.image_to_ground(foot(da)), cb.image_to_ground(foot(db)))
                    {
                        out.entry((a, b)).or_default().push((pa, pb));
                    }
                }
            }
        }
    }
    for pairs in out.values_mut() {
        thin(pairs, MAX_PAIRS);
    }
    out
}

type Det<'a> = &'a camdeck_geo::synth::SynthDetection;

fn matches<'a>(in_a: &[Det<'a>], in_b: &[Det<'a>], oracle: bool) -> Vec<(Det<'a>, Det<'a>)> {
    if oracle {
        return in_a
            .iter()
            .flat_map(|a| {
                in_b.iter()
                    .filter(|b| b.track_truth == a.track_truth)
                    .map(|b| (*a, *b))
            })
            .collect();
    }
    match (in_a, in_b) {
        ([a], [b]) => vec![(*a, *b)],
        _ => Vec::new(),
    }
}

/// Keeps `max` evenly spread items.
fn thin<T: Copy>(items: &mut Vec<T>, max: usize) {
    if items.len() > max {
        let all = std::mem::take(items);
        *items = (0..max).map(|i| all[i * all.len() / max]).collect();
    }
}
