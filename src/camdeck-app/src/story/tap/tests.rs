//! The tap's per-frame cap. Synthetic frame and boxes only.

use super::on::MAX_DETS;
use super::{Feed, feed};
use crate::detect::{Bgra, Class, Detection, NormRect};

const SIDE: usize = 32;

/// A grey frame; appearance is off by default, so pixels are not read.
fn feed_of(dets: &[Detection]) -> Feed {
    let data = vec![128u8; SIDE * SIDE * 4];
    let frame = Bgra {
        width: SIDE,
        height: SIDE,
        stride: SIDE * 4,
        data: &data,
    };
    feed(&frame, dets)
}

fn det(class: Class, score: f32) -> Detection {
    Detection {
        rect: NormRect::new(0.1, 0.1, 0.3, 0.6),
        class,
        score,
    }
}

#[test]
fn a_crowded_frame_keeps_only_the_best_boxes() {
    let total = MAX_DETS * 3;
    let dets: Vec<Detection> = (0..total)
        .map(|i| det(Class::Person, 0.3 + 0.6 * i as f32 / total as f32))
        .collect();
    let seen = feed_of(&dets).seen;
    assert_eq!(seen.len(), MAX_DETS);
    let worst_kept = seen.iter().map(|s| s.det.score).fold(f32::MAX, f32::min);
    let best_dropped = 0.3 + 0.6 * (total - MAX_DETS - 1) as f32 / total as f32;
    assert!(worst_kept > best_dropped, "the highest scores survive");
}

#[test]
fn motion_boxes_do_not_use_up_the_cap() {
    let mut dets: Vec<Detection> = (0..MAX_DETS * 2).map(|_| det(Class::Motion, 1.0)).collect();
    dets.extend((0..3).map(|_| det(Class::Person, 0.4)));
    assert_eq!(feed_of(&dets).seen.len(), 3);
}

#[test]
fn a_quiet_frame_keeps_every_box() {
    let dets = [det(Class::Person, 0.9), det(Class::Vehicle, 0.5)];
    assert_eq!(feed_of(&dets).seen.len(), 2);
}

#[test]
fn nan_scores_rank_last() {
    let mut dets: Vec<Detection> = (0..MAX_DETS).map(|_| det(Class::Person, 0.5)).collect();
    dets.push(det(Class::Person, f32::NAN));
    let seen = feed_of(&dets).seen;
    assert_eq!(seen.len(), MAX_DETS);
    assert!(seen.iter().all(|s| s.det.score == 0.5));
}
