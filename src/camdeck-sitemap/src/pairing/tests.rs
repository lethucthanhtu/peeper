use super::*;
use crate::appearance::Hist;
use camdeck_geo::solve::PairEvidence;

fn solid(r: u8, g: u8, b: u8) -> Hist {
    let px: Vec<u8> = (0..16 * 16).flat_map(|_| [b, g, r, 255]).collect();
    Hist::from_bgra(&px, 16, 16, 64, [0.0, 0.0, 1.0, 1.0]).expect("a 16x16 frame")
}

fn pairs(found: &[Pairing]) -> Vec<(usize, usize)> {
    found.iter().map(|p| (p.a, p.b)).collect()
}

#[test]
fn without_appearance_only_lone_people_pair() {
    let red = solid(200, 20, 20);
    assert_eq!(
        pairs(&pair_seen(&[Some(&red)], &[Some(&red)], false)),
        [(0, 0)]
    );
    assert!(pair_seen(&[None, None], &[None], false).is_empty());
    let lone = pair_seen(&[None], &[None], false);
    assert!((lone[0].confidence - LONE_CONFIDENCE).abs() < 1e-6);
}

#[test]
fn appearance_rejects_two_strangers_who_were_alone() {
    let (red, blue) = (solid(200, 20, 20), solid(20, 20, 200));
    assert!(pair_seen(&[Some(&red)], &[Some(&blue)], true).is_empty());
    let same = pair_seen(&[Some(&red)], &[Some(&red)], true);
    assert_eq!(pairs(&same), [(0, 0)]);
    assert!(same[0].confidence > LONE_CONFIDENCE);
}

#[test]
fn appearance_pairs_people_in_a_crowd() {
    let (red, blue, green) = (solid(200, 20, 20), solid(20, 20, 200), solid(20, 200, 20));
    let found = pair_seen(
        &[Some(&red), Some(&blue), Some(&green)],
        &[Some(&green), Some(&red)],
        true,
    );
    let mut got = pairs(&found);
    got.sort_unstable();
    assert_eq!(got, [(0, 1), (2, 0)]);
}

#[test]
fn two_similar_looks_are_not_paired() {
    let red = solid(200, 20, 20);
    assert!(pair_seen(&[Some(&red), Some(&red)], &[Some(&red)], true).is_empty());
}

#[test]
fn a_missing_look_falls_back_to_the_lone_rule() {
    let red = solid(200, 20, 20);
    assert_eq!(pairs(&pair_seen(&[None], &[Some(&red)], true)), [(0, 0)]);
    assert!(pair_seen(&[None, Some(&red)], &[Some(&red)], true).is_empty());
}

fn going(foot: [f32; 2], velocity: [f32; 2]) -> Motion {
    Motion { foot, velocity }
}

#[test]
fn a_straight_walk_gives_the_turn_and_shift_of_the_second_camera() {
    // Camera b stands 10 m north of a, turned a quarter right: b's +y is a's +x.
    let exit = going([0.0, 4.0], [0.0, 1.3]);
    // After 2 s the walker is at (0, 6.6) in a's frame; seen from b that is (3.4, 0)... heading -x.
    let entry = going([3.4, 0.0], [-1.3, 0.0]);
    let h = transit_hypothesis(&exit, &entry, 2.0).expect("a plausible hand-off");
    let quarter = core::f32::consts::FRAC_PI_2;
    assert!((h.yaw - quarter).abs() < 1e-4, "yaw {}", h.yaw);
    assert!(
        (h.shift[0] - 0.0).abs() < 1e-3 && (h.shift[1] - 10.0).abs() < 1e-3,
        "{:?}",
        h.shift
    );
}

#[test]
fn a_hand_off_at_another_speed_is_impossible() {
    let exit = going([0.0, 4.0], [0.0, 1.3]);
    assert!(transit_hypothesis(&exit, &going([0.0, 0.0], [0.0, 3.5]), 2.0).is_none());
    assert!(transit_hypothesis(&exit, &going([0.0, 0.0], [0.0, 0.05]), 2.0).is_none());
    assert!(transit_hypothesis(&exit, &going([0.0, 0.0], [0.0, 1.2]), -1.0).is_none());
    assert!(transit_hypothesis(&exit, &going([0.0, 0.0], [0.0, 1.2]), 2.0).is_some());
}

#[test]
fn the_largest_agreeing_group_of_hand_offs_wins() {
    let h = |yaw: f32, x: f32, y: f32| Hypothesis {
        yaw,
        shift: [x, y],
        reach: 3.0,
        bend: [1.0, 8.0],
    };
    let all = [
        h(0.50, 10.0, 2.0),
        h(0.55, 10.5, 1.6),
        h(0.48, 9.6, 2.3),
        // Wrong pairings: another turn, or the same turn but far off.
        h(-1.2, 10.0, 2.0),
        h(0.52, 25.0, -8.0),
    ];
    let mut keep = consensus(&all);
    keep.sort_unstable();
    assert_eq!(keep, [0, 1, 2]);
    assert!(consensus(&[]).is_empty());
}

#[test]
fn a_hand_off_between_different_looks_is_not_one_person() {
    let (red, blue) = (solid(200, 20, 20), solid(20, 20, 200));
    assert!(same_person(Some(&red), Some(&red), true));
    assert!(!same_person(Some(&red), Some(&blue), true));
    // Appearance off or a look missing: the look cannot veto the hand-off.
    assert!(same_person(Some(&red), Some(&blue), false));
    assert!(same_person(None, Some(&blue), true));
}

#[test]
fn agreeing_hand_offs_average_into_one_offset_for_the_solver() {
    let h = |yaw: f32, x: f32, y: f32| Hypothesis {
        yaw,
        shift: [x, y],
        reach: 3.0,
        bend: [1.0, 8.0],
    };
    let all = [
        h(0.50, 10.0, 2.0),
        h(0.54, 10.4, 1.6),
        h(0.46, 9.6, 2.4),
        h(-1.2, 0.0, 0.0),
    ];
    let Some(PairEvidence::Offset {
        shift,
        yaw,
        shift_var,
        yaw_var,
        pivot,
    }) = agreed_offset(&all, &[0, 1, 2])
    else {
        panic!("three agreeing hand-offs give an offset");
    };
    assert!(
        (shift[0] - 10.0).abs() < 1e-4 && (shift[1] - 2.0).abs() < 1e-4,
        "{shift:?}"
    );
    assert!((yaw - 0.50).abs() < 1e-4, "{yaw}");
    // The floors bound a near-exact group: three hand-offs never pin a camera to a centimetre.
    assert!(shift_var >= 1.0 / 3.0 - 1e-6, "{shift_var}");
    assert!(yaw_var > 0.0, "{yaw_var}");
    assert_eq!(pivot, [1.0, 8.0], "the mean of the bends");
    assert!(agreed_offset(&all, &[]).is_none());
}
