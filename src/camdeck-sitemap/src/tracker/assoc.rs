//! Greedy minimum-cost matching between tracks and detections.

use super::Det;
use super::track::{Track, foot};

/// Match the candidate tracks to the candidate detections.
///
/// `predict` gives the position a track is expected at and `gate` the largest accepted
/// distance, both in units of the track's size. Only detections of the track's class match.
/// Greedy lowest-cost-first is enough for the handful of objects in a camera view.
/// Returns `(track index, detection index)` pairs.
pub(super) fn associate(
    tracks: &[Track],
    track_idx: &[usize],
    dets: &[Det],
    det_idx: &[usize],
    predict: impl Fn(&Track) -> [f32; 2],
    gate: impl Fn(&Track) -> f32,
) -> Vec<(usize, usize)> {
    let mut costs: Vec<(f32, usize, usize)> = Vec::new();
    for &ti in track_idx {
        let tr = &tracks[ti];
        let (p, g) = (predict(tr), gate(tr));
        for &di in det_idx {
            let d = &dets[di];
            if d.class != tr.class {
                continue;
            }
            let f = foot(d.rect);
            let cost = (f[0] - p[0]).hypot(f[1] - p[1]) / tr.scale();
            if cost <= g {
                costs.push((cost, ti, di));
            }
        }
    }
    costs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut used_t, mut used_d) = (Vec::new(), Vec::new());
    let mut out = Vec::new();
    for (_, ti, di) in costs {
        if !used_t.contains(&ti) && !used_d.contains(&di) {
            used_t.push(ti);
            used_d.push(di);
            out.push((ti, di));
        }
    }
    out
}
