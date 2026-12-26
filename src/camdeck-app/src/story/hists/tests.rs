//! Bounds and ageing of the per-camera histogram store. Synthetic tracks and pixels only.

use std::time::{Duration, Instant};

use camdeck_sitemap::{Class, Det, Hist, RETENTION, TrackId, Tracker};

use super::{MAX_HISTS, TrackHists};

fn hist() -> Hist {
    let data = vec![128u8; 16 * 16 * 4];
    Hist::from_bgra(&data, 16, 16, 64, [0.0, 0.0, 1.0, 1.0]).expect("grey box has a histogram")
}

/// `n` distinct track ids, taken from fresh trackers fed separate synthetic boxes.
fn ids(n: usize) -> Vec<TrackId> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let dets: Vec<Det> = (0..8u8)
            .map(|i| {
                let x = 0.05 + 0.11 * f32::from(i);
                Det {
                    rect: [x, 0.3, x + 0.06, 0.6],
                    class: Class::Person,
                    score: 0.9,
                }
            })
            .collect();
        let mut tr = Tracker::new();
        tr.update(&dets, Instant::now());
        out.extend(tr.assignments().iter().map(|&(_, id)| id));
    }
    out.truncate(n);
    out
}

#[test]
fn held_histograms_are_bounded_and_the_oldest_goes_first() {
    let t0 = Instant::now();
    let ids = ids(MAX_HISTS + 1);
    let mut s = TrackHists::default();
    for (i, id) in ids.iter().enumerate() {
        let at = t0 + Duration::from_millis(u64::try_from(i).unwrap_or(u64::MAX));
        s.insert(*id, hist(), at);
    }
    assert_eq!(s.len(), MAX_HISTS);
    assert!(s.get(&ids[0]).is_none(), "the oldest made room");
    assert!(s.get(&ids[MAX_HISTS]).is_some());
}

#[test]
fn histograms_expire_at_the_retention_boundary() {
    let t0 = Instant::now();
    let ids = ids(2);
    let mut s = TrackHists::default();
    s.insert(ids[0], hist(), t0);
    s.insert(ids[1], hist(), t0 + Duration::from_secs(1));
    s.expire(t0 + RETENTION);
    assert!(s.get(&ids[0]).is_none());
    assert!(s.get(&ids[1]).is_some(), "the second histogram is newer");
    s.expire(t0 + RETENTION + Duration::from_secs(1));
    assert_eq!(s.len(), 0);
}

#[test]
fn next_expiry_is_bounded_and_hits_the_exact_boundary() {
    let t0 = Instant::now();
    let id = ids(1)[0];
    let mut s = TrackHists::default();
    s.insert(id, hist(), t0);

    let delay = s
        .next_expiry(t0 + RETENTION - Duration::from_secs(1))
        .expect("one histogram is retained");
    assert!(delay > Duration::from_millis(1) && delay <= Duration::from_secs(1));
    assert_eq!(delay, Duration::from_secs(1));
    assert_eq!(s.next_expiry(t0 + RETENTION), None);
}

#[test]
fn only_live_tracks_keep_their_histogram() {
    let t = Instant::now();
    let ids = ids(3);
    let mut s = TrackHists::default();
    for id in &ids {
        s.insert(*id, hist(), t);
    }
    s.retain_live(|id| *id == ids[1]);
    assert_eq!(s.len(), 1);
    assert!(s.remove(&ids[1]).is_some());
    assert!(s.remove(&ids[1]).is_none());
}
