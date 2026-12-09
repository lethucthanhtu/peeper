//! Tests for the synthetic yard.

use std::collections::{BTreeMap, BTreeSet};

use super::walkers::LIGHT_DRIFT;
use super::{SynthDetection, WALK_SPEED_MPS, ground_frame, walk, yard};

/// Cell key of a cell centre (cells are 1 m, so centres are whole numbers plus one half).
fn key(c: [f32; 2]) -> (i32, i32) {
    ((c[0] * 2.0).round() as i32, (c[1] * 2.0).round() as i32)
}

/// Detections of one camera and one walker, in time order.
fn track(dets: &[SynthDetection], cam: usize, id: u32) -> Vec<f32> {
    dets.iter()
        .filter(|d| d.cam == cam && d.track_truth == id)
        .map(|d| d.t_s)
        .collect()
}

#[test]
fn yard_is_deterministic_for_seed() {
    assert_eq!(yard(7), yard(7));
    assert_ne!(yard(7), yard(8));
    for seed in 0..24 {
        let y = yard(seed);
        assert!((3..=5).contains(&y.cameras.len()), "seed {seed}");
        assert!(!y.obstacles.is_empty());
        let (first, pos, yaw) = &y.cameras[0];
        assert_eq!((*pos, *yaw), ([0.0, 0.0], 0.0));
        assert!(first.validate().is_ok());
        assert!(y.cameras.iter().all(|(c, _, _)| c.validate().is_ok()));
    }
    assert_eq!(
        walk(&yard(3), 4, 2.0, 120.0, 9),
        walk(&yard(3), 4, 2.0, 120.0, 9)
    );
    assert_ne!(
        walk(&yard(3), 4, 2.0, 120.0, 9),
        walk(&yard(3), 4, 2.0, 120.0, 10)
    );
}

#[test]
fn walkers_emit_at_requested_fps() {
    let y = yard(11);
    let mut counts = Vec::new();
    for fps in [1.0_f32, 5.0] {
        let dets = walk(&y, 1, fps, 400.0, 5);
        assert!(!dets.is_empty());
        counts.push(dets.len() as f32);
        let step = 1.0 / fps;
        let mut gaps = 0;
        let mut exact = 0;
        for cam in 0..y.cameras.len() {
            let times = track(&dets, cam, 0);
            for t in &times {
                let frames = t * fps;
                assert!(
                    (frames - frames.round()).abs() < 1e-3,
                    "t {t} off the {fps} fps grid"
                );
            }
            for w in times.windows(2) {
                assert!(w[1] > w[0]);
                let n = (w[1] - w[0]) / step;
                assert!(
                    (n - n.round()).abs() < 1e-2,
                    "gap {} not a whole frame",
                    w[1] - w[0]
                );
                gaps += 1;
                exact += usize::from((n - 1.0).abs() < 1e-2);
            }
        }
        assert!(
            exact as f32 >= 0.85 * gaps as f32,
            "{exact} of {gaps} gaps are one frame"
        );
    }
    let ratio = counts[1] / counts[0];
    assert!(
        (4.0..=6.0).contains(&ratio),
        "5 fps / 1 fps detections = {ratio}"
    );
}

#[test]
fn truth_has_transit_times_and_blind_spot_crossings() {
    for seed in 0..24 {
        let y = yard(seed);
        let t = &y.truth;
        assert!(!t.blind_spots.is_empty(), "seed {seed}: no blind spot");
        let visible: BTreeSet<_> = t.visible_cells.iter().map(|c| key(*c)).collect();
        assert!(!visible.is_empty());
        for spot in &t.blind_spots {
            assert!(spot.to_s > spot.from_s);
            assert!(
                !spot.cells.is_empty(),
                "seed {seed}: blind spot without cells"
            );
            assert!(spot.cells.iter().all(|c| !visible.contains(&key(*c))));
            let expect = (spot.to_s - spot.from_s) / WALK_SPEED_MPS;
            assert!((spot.crossing_s - expect).abs() < 1e-3);
            // Some transit crosses exactly this gap in the same time.
            let hit = t.transits.iter().any(|x| {
                (x.exit_s - spot.from_s).abs() < 1e-3 && (x.seconds - spot.crossing_s).abs() < 1e-3
            });
            assert!(hit, "seed {seed}: no transit for the blind spot");
        }
        assert!(
            t.transits
                .iter()
                .all(|x| x.seconds >= 0.0 && x.from != x.to),
            "seed {seed}: {:?} cams {}",
            t.transits,
            y.cameras.len()
        );
        assert!(t.transits.iter().any(|x| x.seconds > 2.0));
        assert!(
            t.overlaps.contains(&(0, 1)),
            "seed {seed}: cameras 0 and 1 do not overlap"
        );
        assert!(
            !t.shadow_cells.is_empty(),
            "seed {seed}: obstacle casts no shadow"
        );
    }
}

#[test]
fn detections_match_the_truth_transit_times() {
    let y = yard(5);
    let dets = walk(&y, 1, 5.0, 400.0, 2);
    // One walker: the longest time between sightings in two different cameras is a blind gap.
    let mut ordered: Vec<&SynthDetection> = dets.iter().collect();
    ordered.sort_by(|a, b| a.t_s.total_cmp(&b.t_s));
    let gaps: Vec<f32> = ordered
        .windows(2)
        .filter(|w| w[0].cam != w[1].cam)
        .map(|w| w[1].t_s - w[0].t_s)
        .collect();
    assert!(!gaps.is_empty());
    for g in gaps {
        let near = y.truth.transits.iter().any(|x| (g - x.seconds).abs() < 4.0);
        assert!(near, "handoff gap {g} s matches no truth transit");
    }
}

#[test]
fn detections_are_boxes_inside_the_image() {
    let y = yard(2);
    let dets = walk(&y, 6, 2.0, 200.0, 1);
    assert!(dets.len() > 50);
    let mut ids = BTreeMap::new();
    for d in &dets {
        let (cam, _, _) = y.cameras[d.cam];
        let [x, yy, w, h] = d.rect;
        assert!(w > 1.0 && h > 1.0);
        assert!(
            x >= 0.0 && yy >= 0.0 && x + w <= 2.0 * cam.cx + 0.01 && yy + h <= 2.0 * cam.cy + 0.01
        );
        *ids.entry(d.track_truth).or_insert(0) += 1;
    }
    assert!(ids.len() >= 4, "walkers seen: {}", ids.len());
}

#[test]
fn ground_frame_has_poles_and_standing_people() {
    let y = yard(4);
    for cam in 0..y.cameras.len() {
        let f = ground_frame(&y, cam);
        assert_eq!(f, ground_frame(&y, cam));
        assert!(
            f.lines.len() >= 5 && f.people.len() >= 10,
            "cam {cam}: {} {} {:?}",
            f.lines.len(),
            f.people.len(),
            y.cameras[cam]
        );
        for (a, b) in &f.lines {
            assert!(a[1] > b[1], "a pole's base is below its top in the image");
        }
        for (foot, head) in &f.people {
            assert!(foot[1] > head[1]);
        }
    }
    assert!(ground_frame(&y, y.cameras.len()).lines.is_empty());
}

#[test]
fn every_walker_wears_one_colour_in_every_camera() {
    let y = yard(2);
    let dets = walk(&y, 6, 2.0, 200.0, 1);
    let mut first: BTreeMap<u32, [u8; 3]> = BTreeMap::new();
    for d in &dets {
        let c = *first.entry(d.track_truth).or_insert(d.colour);
        // Light differs between cameras, but only a little.
        let drift = (0..3)
            .map(|i| c[i].abs_diff(d.colour[i]))
            .max()
            .unwrap_or(0);
        assert!(
            drift <= 2 * LIGHT_DRIFT,
            "walker {} drifts {drift}",
            d.track_truth
        );
    }
    let distinct: BTreeSet<[u8; 3]> = first.values().copied().collect();
    assert_eq!(distinct.len(), first.len(), "walkers share a colour");
}
