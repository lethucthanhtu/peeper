use super::super::*;
use super::*;
use crate::solve::tests::{dist, in_frame, pose, seen_by_both};

/// Twelve noise-free ground points both cameras see, around the middle of the two.
fn overlap(a: usize, b: usize, wa: Similarity2, wb: Similarity2) -> WeightedEvidence {
    weighted(a, b, seen_by_both(wa, wb, 12))
}

/// A hand-off: `b`'s pose in `a`'s frame as measured, with `yaw_error` added to the heading.
fn handoff(
    a: usize,
    b: usize,
    wa: Similarity2,
    wb: Similarity2,
    yaw_error: f32,
) -> WeightedEvidence {
    weighted(
        a,
        b,
        PairEvidence::Offset {
            shift: in_frame(wa, [wb.tx, wb.ty]),
            yaw: wb.yaw - wa.yaw + yaw_error,
            shift_var: 1.0,
            yaw_var: 0.25,
            pivot: [0.0, 0.0],
        },
    )
}

fn weighted(a: usize, b: usize, evidence: PairEvidence) -> WeightedEvidence {
    WeightedEvidence {
        a,
        b,
        evidence,
        confidence: 1.0,
    }
}

fn fix(cam: usize, yaw: f32) -> FixedHeading {
    FixedHeading { cam, yaw }
}

#[test]
fn overlap_constrains_the_heading_and_camera_0_is_the_reference() {
    let w = [pose(0.0, 0.0, 0.0), pose(6.0, 2.0, 0.4)];
    let placed = solve_weighted(2, &[overlap(0, 1, w[0], w[1])]);
    assert_eq!(placed[0].map(|p| p.heading), Some(Heading::Reference));
    assert_eq!(placed[1].map(|p| p.heading), Some(Heading::Overlap));
    assert!(placed.iter().flatten().all(|p| !p.heading.needs_owner()));
}

#[test]
fn a_hand_off_alone_leaves_the_heading_a_guess() {
    let w = [pose(0.0, 0.0, 0.0), pose(20.0, 5.0, 1.0)];
    let placed = solve_weighted(2, &[handoff(0, 1, w[0], w[1], 0.0)]);
    let p = placed[1].expect("camera 1 is placed");
    assert_eq!(p.heading, Heading::HandOff);
    assert!(p.heading.needs_owner());
}

#[test]
fn overlap_behind_a_hand_off_is_still_a_guess() {
    let w = [
        pose(0.0, 0.0, 0.0),
        pose(20.0, 0.0, 0.5),
        pose(26.0, 3.0, 0.8),
    ];
    let ev = [handoff(0, 1, w[0], w[1], 0.0), overlap(1, 2, w[1], w[2])];
    let placed = solve_weighted(3, &ev);
    assert_eq!(placed[2].map(|p| p.heading), Some(Heading::HandOff));
}

#[test]
fn overlap_beside_a_hand_off_constrains_the_heading() {
    let w = [pose(0.0, 0.0, 0.0), pose(6.0, 1.0, 0.5)];
    let ev = [handoff(0, 1, w[0], w[1], 0.0), overlap(0, 1, w[0], w[1])];
    let placed = solve_weighted(2, &ev);
    assert_eq!(placed[1].map(|p| p.heading), Some(Heading::Overlap));
}

#[test]
fn an_owner_heading_is_kept_exactly() {
    let w = [pose(0.0, 0.0, 0.0), pose(20.0, 5.0, 1.0)];
    let ev = [handoff(0, 1, w[0], w[1], 0.5)];
    let placed = solve_fixed(2, &ev, &[fix(1, 1.0)]);
    let p = placed[1].expect("camera 1 is placed");
    assert_eq!(p.heading, Heading::Owner);
    assert!((p.yaw - 1.0).abs() < 1e-6, "{p:?}");
    assert_eq!(p.yaw_var, 0.0);
    assert!(dist(p.position.value, [20.0, 5.0]) < 1e-3, "{p:?}");
}

#[test]
fn an_owner_heading_corrects_the_cameras_placed_from_it() {
    let w = [
        pose(0.0, 0.0, 0.0),
        pose(20.0, 0.0, 1.2),
        pose(20.0, 25.0, 0.3),
    ];
    let ev = [
        handoff(0, 1, w[0], w[1], 0.6),
        handoff(1, 2, w[1], w[2], 0.0),
    ];
    let guessed = solve_weighted(3, &ev)[2].expect("camera 2 is placed");
    let fixed = solve_fixed(3, &ev, &[fix(1, 1.2)])[2].expect("camera 2 is placed");
    assert!(
        dist(guessed.position.value, [20.0, 25.0]) > 5.0,
        "{guessed:?}"
    );
    assert!(dist(fixed.position.value, [20.0, 25.0]) < 1e-3, "{fixed:?}");
    assert!((fixed.yaw - 0.3).abs() < 1e-4, "{fixed:?}");
}

#[test]
fn overlap_behind_an_owner_heading_constrains_the_heading() {
    let w = [
        pose(0.0, 0.0, 0.0),
        pose(20.0, 0.0, 0.5),
        pose(26.0, 3.0, 0.8),
    ];
    let ev = [handoff(0, 1, w[0], w[1], 0.3), overlap(1, 2, w[1], w[2])];
    let placed = solve_fixed(3, &ev, &[fix(1, 0.5)]);
    let p = placed[2].expect("camera 2 is placed");
    assert_eq!(p.heading, Heading::Overlap);
    assert!((p.yaw - 0.8).abs() < 1e-3, "{p:?}");
}

#[test]
fn an_owner_heading_wins_over_disagreeing_links() {
    let w = [
        pose(0.0, 0.0, 0.0),
        pose(20.0, 0.0, 0.0),
        pose(10.0, 15.0, 0.9),
    ];
    // Both hand-offs into camera 2 place it at the same spot but disagree on its heading.
    let ev = [
        handoff(0, 1, w[0], w[1], 0.0),
        handoff(0, 2, w[0], w[2], -0.8),
        handoff(1, 2, w[1], w[2], 0.8),
    ];
    let p = solve_fixed(3, &ev, &[fix(2, 0.9)])[2].expect("camera 2 is placed");
    assert!((p.yaw - 0.9).abs() < 1e-6, "{p:?}");
    assert!(dist(p.position.value, [10.0, 15.0]) < 0.5, "{p:?}");
}

#[test]
fn an_owner_heading_on_camera_0_turns_the_whole_map() {
    let w = [pose(0.0, 0.0, 0.0), pose(6.0, 2.0, 0.4)];
    let placed = solve_fixed(2, &[overlap(0, 1, w[0], w[1])], &[fix(0, 0.5)]);
    let p0 = placed[0].expect("camera 0 is placed");
    let p1 = placed[1].expect("camera 1 is placed");
    assert_eq!(p0.heading, Heading::Owner);
    assert!((p0.yaw - 0.5).abs() < 1e-6);
    assert_eq!(p0.position.value, [0.0, 0.0]);
    assert!((p1.yaw - 0.9).abs() < 1e-3, "{p1:?}");
    let turned = rotate([6.0, 2.0], 0.5);
    assert!(dist(p1.position.value, [turned[0] as f32, turned[1] as f32]) < 1e-3);
}

#[test]
fn unusable_owner_headings_are_ignored() {
    let w = [pose(0.0, 0.0, 0.0), pose(20.0, 5.0, 1.0)];
    let ev = [handoff(0, 1, w[0], w[1], 0.0)];
    let plain = solve_weighted(3, &ev);
    let fixed = [fix(1, f32::NAN), fix(2, 0.3), fix(7, 0.3)];
    assert_eq!(solve_fixed(3, &ev, &fixed), plain);
    assert!(plain[2].is_none());
}

#[test]
fn the_last_owner_heading_for_a_camera_counts() {
    let w = [pose(0.0, 0.0, 0.0), pose(20.0, 5.0, 1.0)];
    let ev = [handoff(0, 1, w[0], w[1], 0.0)];
    let p = solve_fixed(2, &ev, &[fix(1, 0.2), fix(1, 0.7)])[1].expect("placed");
    assert!((p.yaw - 0.7).abs() < 1e-6);
}

#[test]
fn an_owner_heading_is_wrapped() {
    let w = [pose(0.0, 0.0, 0.0), pose(20.0, 5.0, 1.0)];
    let ev = [handoff(0, 1, w[0], w[1], 0.0)];
    let tau = std::f32::consts::TAU;
    let p = solve_fixed(2, &ev, &[fix(1, 1.0 + tau)])[1].expect("placed");
    assert!((p.yaw - 1.0).abs() < 1e-5, "{p:?}");
}

/// A hand-off measured where the walkers entered `b`'s view: the entry point `pivot` (in `b`'s
/// frame) is placed right in `a`'s frame, but `b`'s heading is off by `yaw_error`, so `b` itself
/// lands turned about that point.
fn entered_at(
    a: usize,
    b: usize,
    wb: Similarity2,
    pivot: [f32; 2],
    yaw_error: f32,
) -> WeightedEvidence {
    let yaw = wb.yaw + yaw_error;
    let entry = rotate(
        [f64::from(pivot[0]), f64::from(pivot[1])],
        f64::from(wb.yaw),
    );
    let spun = rotate([f64::from(pivot[0]), f64::from(pivot[1])], f64::from(yaw));
    let shift = [
        wb.tx + (entry[0] - spun[0]) as f32,
        wb.ty + (entry[1] - spun[1]) as f32,
    ];
    weighted(
        a,
        b,
        PairEvidence::Offset {
            shift,
            yaw,
            shift_var: 1.0,
            yaw_var: 0.25,
            pivot,
        },
    )
}

#[test]
fn an_owner_heading_turns_a_hand_off_about_where_walkers_entered() {
    let wb = pose(20.0, 5.0, 1.0);
    let ev = [entered_at(0, 1, wb, [2.0, 15.0], 0.6)];
    let guessed = solve_weighted(2, &ev)[1].expect("camera 1 is placed");
    assert!(
        dist(guessed.position.value, [20.0, 5.0]) > 5.0,
        "{guessed:?}"
    );
    let fixed = solve_fixed(2, &ev, &[fix(1, 1.0)])[1].expect("camera 1 is placed");
    assert!(dist(fixed.position.value, [20.0, 5.0]) < 1e-3, "{fixed:?}");
}

#[test]
fn an_owner_heading_turns_the_hand_off_into_a_later_camera_about_its_entry() {
    let w = [
        pose(0.0, 0.0, 0.0),
        pose(20.0, 0.0, 0.0),
        pose(30.0, 20.0, 2.0),
    ];
    let ev = [
        handoff(0, 1, w[0], w[1], 0.0),
        entered_at(1, 2, pose(10.0, 20.0, 2.0), [-3.0, 12.0], -0.5),
    ];
    let fixed = solve_fixed(3, &ev, &[fix(2, 2.0)])[2].expect("camera 2 is placed");
    assert!(dist(fixed.position.value, [30.0, 20.0]) < 1e-3, "{fixed:?}");
}
