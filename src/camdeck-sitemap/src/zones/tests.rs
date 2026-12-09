use super::*;
use std::time::{Duration, Instant};

use crate::key::{CameraKey, Class, View};
use crate::tracker::{TrackEvent, TrackId};

fn view(cam: &str, v: View) -> ViewKey {
    ViewKey {
        camera: CameraKey(cam.to_string()),
        view: v,
    }
}

fn ended(at: [f32; 2]) -> TrackEvent {
    TrackEvent::Ended {
        id: TrackId::fresh(),
        at,
        heading: 0.0,
        class: Class::Person,
    }
}

fn started(at: [f32; 2]) -> TrackEvent {
    TrackEvent::Started {
        id: TrackId::fresh(),
        at,
        class: Class::Person,
    }
}

/// Deterministic noise in -0.02..0.02 (a small LCG, no rand dependency).
fn noise(state: &mut u32) -> f32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    ((*state >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.04
}

#[test]
fn zones_cluster_track_ends() {
    let doors = [[0.1, 0.5], [0.9, 0.5], [0.5, 0.95]];
    let v = view("front", View::Home);
    let mut l = ZoneLearner::new();
    let mut s = 7;
    for i in 0..90 {
        let d = doors[i % 3];
        let p = [d[0] + noise(&mut s), d[1] + noise(&mut s)];
        assert!(l.observe(&v, &ended(p), Instant::now()).is_some());
    }
    let zs = l.zones(&v);
    assert_eq!(zs.len(), 3, "{zs:?}");
    assert_eq!(zs.iter().map(|z| z.count).sum::<u32>(), 90);
    for d in doors {
        let near = zs
            .iter()
            .filter(|z| (z.centre[0] - d[0]).hypot(z.centre[1] - d[1]) < 0.03);
        assert_eq!(near.count(), 1, "door {d:?}");
    }
    assert!(zs.iter().all(|z| z.kind == ZoneKind::Exit));
}

#[test]
fn starts_and_ends_at_one_door_make_a_both_zone() {
    let v = view("front", View::Home);
    let mut l = ZoneLearner::new();
    let a = l.observe(&v, &started([0.5, 0.9]), Instant::now()).unwrap();
    let b = l.observe(&v, &ended([0.51, 0.91]), Instant::now()).unwrap();
    assert_eq!(a, b);
    assert_eq!(l.zones(&v)[0].kind, ZoneKind::Both);
}

#[test]
fn zones_keyed_by_view() {
    let home = view("front", View::Home);
    let preset = view("front", View::Preset(1));
    let mut l = ZoneLearner::new();
    let a = l
        .observe(&home, &ended([0.3, 0.3]), Instant::now())
        .unwrap();
    let b = l
        .observe(&preset, &ended([0.3, 0.3]), Instant::now())
        .unwrap();
    assert_ne!(a, b);
    assert_eq!(l.zones(&home).len(), 1);
    assert_eq!(l.zones(&preset).len(), 1);
    assert!(l.zones(&view("back", View::Home)).is_empty());
    assert_eq!(l.view_of(a), Some(&home));
    assert_eq!(l.view_of(b), Some(&preset));
}

#[test]
fn zone_count_per_view_is_bounded() {
    let v = view("front", View::Home);
    let mut l = ZoneLearner::new();
    for i in 0..40 {
        let p = [(i % 7) as f32 * 0.15, (i / 7) as f32 * 0.17];
        assert!(l.observe(&v, &ended(p), Instant::now()).is_some());
    }
    assert!(l.zones(&v).len() <= MAX_ZONES_PER_VIEW);
}

#[test]
fn non_finite_point_is_ignored() {
    let v = view("front", View::Home);
    let mut l = ZoneLearner::new();
    assert_eq!(l.observe(&v, &ended([f32::NAN, 0.5]), Instant::now()), None);
    assert!(l.zones(&v).is_empty());
}

fn cam_view(i: usize) -> ViewKey {
    view(&format!("c{i}"), View::Home)
}

#[test]
fn views_are_bounded_and_the_least_recent_is_evicted() {
    let mut l = ZoneLearner::new();
    let t0 = Instant::now();
    let first = l.observe(&cam_view(0), &ended([0.5, 0.5]), t0).unwrap();
    for i in 1..=MAX_VIEWS {
        let t = t0 + Duration::from_secs(i as u64);
        assert!(l.observe(&cam_view(i), &ended([0.5, 0.5]), t).is_some());
    }
    assert!(l.zones(&cam_view(0)).is_empty(), "the oldest view is gone");
    assert_eq!(l.view_of(first), None);
    assert!(!l.zones(&cam_view(MAX_VIEWS)).is_empty());
    assert_eq!(l.take_forgotten(), vec![first]);
    assert!(l.take_forgotten().is_empty(), "drained once");
}

#[test]
fn views_that_stop_reporting_are_evicted() {
    let mut l = ZoneLearner::new();
    let t0 = Instant::now();
    let quiet = l.observe(&cam_view(0), &ended([0.5, 0.5]), t0).unwrap();
    let later = t0 + STALE_VIEW;
    let busy = l.observe(&cam_view(1), &ended([0.5, 0.5]), later).unwrap();
    l.evict_stale(later);
    assert!(
        !l.zones(&cam_view(0)).is_empty(),
        "exactly STALE_VIEW idle is kept"
    );
    l.evict_stale(later + Duration::from_secs(1));
    assert!(l.zones(&cam_view(0)).is_empty());
    assert_eq!(l.view_of(quiet), None);
    assert_eq!(l.view_of(busy), Some(&cam_view(1)));
    assert_eq!(l.take_forgotten(), vec![quiet]);
}

#[test]
fn observing_keeps_a_view_fresh() {
    let mut l = ZoneLearner::new();
    let t0 = Instant::now();
    l.observe(&cam_view(0), &ended([0.5, 0.5]), t0);
    let t1 = t0 + STALE_VIEW;
    l.observe(&cam_view(0), &started([0.5, 0.5]), t1);
    l.evict_stale(t1 + Duration::from_secs(1));
    assert!(!l.zones(&cam_view(0)).is_empty());
}
