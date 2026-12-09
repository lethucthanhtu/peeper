//! Pairwise evidence for `solve_poses` built from what the cameras saw: transit times between
//! cameras and ground points two cameras saw at the same moment.

use std::collections::BTreeMap;

use camdeck_geo::PinholeCamera;
use camdeck_geo::solve::PairEvidence;
use camdeck_sitemap::Hist;
use camdeck_sitemap::pairing::{Motion, pair_seen};

use crate::scenario::Scenario;
use crate::story_run::{Run, TrackRec, foot, look};

/// Observations at each end of a track used for its exit and entry point and heading.
const END_OBS: usize = 6;
/// Least displacement over those observations for the heading to count, metres.
const MIN_HEADING_M: f32 = 0.3;
/// Fewest hand-offs between two cameras to make transit evidence.
const MIN_TRANSITS: usize = 3;
/// Least gap between leaving one camera and showing up in the next to be a transit, seconds.
pub const MIN_TRANSIT_S: f32 = 0.5;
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

/// Ground position and velocity (in the camera's own frame) at the start or the end of a track.
pub fn end_motion(t: &TrackRec, cam: Option<&PinholeCamera>, start: bool) -> Option<Motion> {
    let cam = cam?;
    let skip = if start {
        0
    } else {
        t.obs.len().saturating_sub(END_OBS)
    };
    let seen: Vec<(f32, [f32; 2])> = t
        .obs
        .iter()
        .skip(skip)
        .take(END_OBS)
        .filter_map(|(s, px)| Some((*s, cam.image_to_ground(*px)?)))
        .collect();
    let (&(t0, p0), &(t1, p1)) = (seen.first()?, seen.last()?);
    let dt = t1 - t0;
    (dt > 0.0).then(|| Motion {
        foot: if start { p0 } else { p1 },
        velocity: [(p1[0] - p0[0]) / dt, (p1[1] - p0[1]) / dt],
    })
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

/// How sightings of two cameras at the same moment are paired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matching {
    /// The one person each camera sees when both see exactly one: all a real system could
    /// assume with appearance off.
    Lone,
    /// By colour histogram (`camdeck_sitemap::pairing::pair_seen` with appearance on).
    Look,
    /// The same true walker in both cameras.
    Truth,
}

/// Ground points two cameras saw at the same moment, and how far each camera pair's are trusted.
#[derive(Debug, Default)]
pub struct Shared {
    /// The point pairs per camera pair.
    pub points: PointPairs,
    /// Mean pairing confidence per camera pair, `0 < c <= 1`.
    pub confidence: BTreeMap<(usize, usize), f32>,
}

/// Ground points two cameras saw in the same frame, paired by `matching`.
pub fn shared_points(
    scenario: &Scenario,
    cams: &[Option<PinholeCamera>],
    matching: Matching,
) -> Shared {
    let mut out = Shared::default();
    let mut sums: BTreeMap<(usize, usize), (f32, usize)> = BTreeMap::new();
    for f in 0..scenario.frames() {
        let frame = scenario.frame(f);
        for a in 0..cams.len() {
            for b in a + 1..cams.len() {
                let (Some(ca), Some(cb)) = (&cams[a], &cams[b]) else {
                    continue;
                };
                let in_a: Vec<_> = frame.iter().filter(|d| d.cam == a).collect();
                let in_b: Vec<_> = frame.iter().filter(|d| d.cam == b).collect();
                for (da, db, c) in matches(&in_a, &in_b, matching) {
                    if let (Some(pa), Some(pb)) =
                        (ca.image_to_ground(foot(da)), cb.image_to_ground(foot(db)))
                    {
                        out.points.entry((a, b)).or_default().push((pa, pb));
                        let s = sums.entry((a, b)).or_insert((0.0, 0));
                        *s = (s.0 + c, s.1 + 1);
                    }
                }
            }
        }
    }
    for pairs in out.points.values_mut() {
        thin(pairs, MAX_PAIRS);
    }
    out.confidence = sums
        .into_iter()
        .map(|(k, (sum, n))| (k, sum / n as f32))
        .collect();
    out
}

type Det<'a> = &'a camdeck_geo::synth::SynthDetection;

fn matches<'a>(
    in_a: &[Det<'a>],
    in_b: &[Det<'a>],
    matching: Matching,
) -> Vec<(Det<'a>, Det<'a>, f32)> {
    if matching == Matching::Truth {
        return in_a
            .iter()
            .flat_map(|a| {
                in_b.iter()
                    .filter(|b| b.track_truth == a.track_truth)
                    .map(|b| (*a, *b, 1.0))
            })
            .collect();
    }
    let appearance = matching == Matching::Look;
    let looks = |ds: &[Det]| -> Vec<Option<Hist>> {
        ds.iter()
            .map(|d| if appearance { look(d.colour) } else { None })
            .collect()
    };
    let (la, lb) = (looks(in_a), looks(in_b));
    let ra: Vec<Option<&Hist>> = la.iter().map(Option::as_ref).collect();
    let rb: Vec<Option<&Hist>> = lb.iter().map(Option::as_ref).collect();
    pair_seen(&ra, &rb, appearance)
        .into_iter()
        .map(|p| (in_a[p.a], in_b[p.b], p.confidence))
        .collect()
}

/// Keeps `max` evenly spread items.
fn thin<T: Copy>(items: &mut Vec<T>, max: usize) {
    if items.len() > max {
        let all = std::mem::take(items);
        *items = (0..max).map(|i| all[i * all.len() / max]).collect();
    }
}
