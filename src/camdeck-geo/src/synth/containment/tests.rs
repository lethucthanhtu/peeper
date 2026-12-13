//! Reproducibility, labels, p_in and decision rules of the footprint-containment fixture.

use super::*;
use crate::synth::{CameraMountTruth, yard3d};

fn all_cases(replicates: usize) -> Vec<ContainmentCase> {
    (0..20)
        .flat_map(|seed| containment_cases(seed, replicates))
        .collect()
}

fn centroid(points: &[[f32; 2]]) -> [f32; 2] {
    let n = points.len() as f32;
    [
        points.iter().map(|p| p[0]).sum::<f32>() / n,
        points.iter().map(|p| p[1]).sum::<f32>() / n,
    ]
}

fn case_at(position: [f32; 2], sigma_m: f32, footprints: Vec<Vec<[f32; 2]>>) -> ContainmentCase {
    ContainmentCase {
        seed: 3,
        camera: 0,
        replicate: 0,
        kind: CaseKind::Clean,
        label: CaseLabel::Inside,
        truth: position,
        position,
        sigma_m,
        defaulted: false,
        footprints,
    }
}

fn building(seed: u64) -> Vec<[f32; 2]> {
    yard3d(seed)
        .structures
        .into_iter()
        .find(|s| s.building)
        .unwrap()
        .points
}

#[test]
fn same_seed_gives_identical_cases_and_p_in() {
    let a = containment_cases(7, 5);
    let b = containment_cases(7, 5);
    assert_eq!(a, b);
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(p_in(x).to_bits(), p_in(y).to_bits());
    }
}

#[test]
fn different_seeds_differ() {
    assert_ne!(containment_cases(1, 5), containment_cases(2, 5));
}

#[test]
fn every_kind_is_present_over_seeds() {
    let cases = all_cases(10);
    for kind in CaseKind::HARD.into_iter().chain([CaseKind::Clean]) {
        assert!(
            cases.iter().any(|c| c.kind == kind),
            "no case of kind {}",
            kind.name()
        );
    }
}

#[test]
fn output_is_ordered_by_camera_replicate_kind() {
    let cases = containment_cases(4, 3);
    let key = |c: &ContainmentCase| (c.camera, c.replicate);
    assert!(cases.windows(2).all(|w| key(&w[0]) <= key(&w[1])));
    assert!(
        cases
            .iter()
            .all(|c| c.seed == 4 && c.replicate < 3 && c.sigma_m > 0.0)
    );
}

#[test]
fn labels_follow_the_mount_not_the_perturbation() {
    for seed in 0..20 {
        let y = yard3d(seed);
        for c in containment_cases(seed, 4) {
            let mount = y.cameras[c.camera].mount;
            match (c.kind, mount) {
                (CaseKind::OnWall, _) => assert_eq!(c.label, CaseLabel::OnWall),
                (_, CameraMountTruth::Indoor) => assert_eq!(c.label, CaseLabel::Inside),
                (_, CameraMountTruth::Outdoor) => assert_eq!(c.label, CaseLabel::Outside),
                (_, other) => panic!("unlabelled mount {other:?} must be skipped"),
            }
        }
    }
}

#[test]
fn both_labels_occur_and_kinds_keep_their_inputs() {
    let cases = all_cases(3);
    assert!(cases.iter().any(|c| c.label == CaseLabel::Inside));
    assert!(cases.iter().any(|c| c.label == CaseLabel::Outside));
    for c in &cases {
        match c.kind {
            CaseKind::NoFootprint | CaseKind::NoWallCue => assert!(c.footprints.is_empty()),
            _ => assert!(!c.footprints.is_empty()),
        }
        assert_eq!(c.defaulted, c.kind == CaseKind::Unlinked);
        if c.kind == CaseKind::Unlinked {
            assert_eq!(c.sigma_m, 6.0);
        }
        if c.kind == CaseKind::Clean {
            assert!([0.3, 1.0, 3.0].contains(&c.sigma_m));
        }
    }
}

#[test]
fn wrong_footprint_moves_the_building() {
    let truth = building(5);
    let cases = containment_cases(5, 6);
    let wrong: Vec<_> = cases
        .iter()
        .filter(|c| c.kind == CaseKind::WrongFootprint)
        .collect();
    assert!(!wrong.is_empty());
    for c in wrong {
        let shift = centroid(&c.footprints[0]);
        let base = centroid(&truth);
        assert!((shift[0] - base[0]).abs() >= 2.0 - 1e-3);
        assert!((shift[0] - base[0]).abs() <= 5.0 + 1e-3);
        assert!((shift[1] - base[1]).abs() <= 3.0 + 1e-3);
    }
}

#[test]
fn on_wall_truth_lies_on_the_outline() {
    let truth = building(6);
    let cases = containment_cases(6, 6);
    let on_wall: Vec<_> = cases
        .iter()
        .filter(|c| c.kind == CaseKind::OnWall)
        .collect();
    assert!(!on_wall.is_empty());
    for c in on_wall {
        let near = (0..truth.len()).any(|i| {
            let (a, b) = (truth[i], truth[(i + 1) % truth.len()]);
            let t = (((c.truth[0] - a[0]) * (b[0] - a[0]) + (c.truth[1] - a[1]) * (b[1] - a[1]))
                / ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)))
            .clamp(0.0, 1.0);
            let q = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
            (q[0] - c.truth[0]).hypot(q[1] - c.truth[1]) < 1e-2
        });
        assert!(near);
    }
}

#[test]
fn p_in_is_one_at_a_centroid_and_zero_far_away() {
    let b = building(8);
    let inside = case_at(centroid(&b), 0.3, vec![b.clone()]);
    assert!(p_in(&inside) >= 0.99);
    let far = case_at([500.0, 500.0], 0.3, vec![b]);
    assert_eq!(p_in(&far), 0.0);
}

#[test]
fn p_in_without_a_footprint_is_zero() {
    assert_eq!(p_in(&case_at([0.0, 0.0], 1.0, Vec::new())), 0.0);
}

#[test]
fn p_in_is_graded_on_the_edge() {
    let square = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    let p = p_in(&case_at([10.0, 5.0], 1.0, vec![square]));
    assert!((0.4..0.6).contains(&p), "p = {p}");
}

#[test]
fn decide_uses_the_accept_line() {
    assert_eq!(decide(0.8), Decision::Inside);
    assert_eq!(decide(1.0), Decision::Inside);
    assert_eq!(decide(0.2), Decision::Outside);
    assert_eq!(decide(0.0), Decision::Outside);
    assert_eq!(decide(0.5), Decision::Undecided);
}

#[test]
fn right_scores_each_label() {
    let mut c = case_at([0.0, 0.0], 1.0, Vec::new());
    c.label = CaseLabel::Inside;
    assert_eq!(c.right(Decision::Inside), Some(true));
    assert_eq!(c.right(Decision::Outside), Some(false));
    assert_eq!(c.right(Decision::Undecided), None);
    c.label = CaseLabel::Outside;
    assert_eq!(c.right(Decision::Outside), Some(true));
    assert_eq!(c.right(Decision::Inside), Some(false));
    assert_eq!(c.right(Decision::Undecided), None);
    c.label = CaseLabel::OnWall;
    assert_eq!(c.right(Decision::Outside), Some(true));
    assert_eq!(c.right(Decision::Undecided), Some(true));
    assert_eq!(c.right(Decision::Inside), Some(false));
}

#[test]
fn kind_names_are_stable() {
    assert_eq!(CaseKind::Clean.name(), "clean");
    assert_eq!(CaseKind::NoFootprint.name(), "no footprint");
    assert_eq!(CaseKind::WrongFootprint.name(), "wrong footprint");
    assert_eq!(CaseKind::OnWall.name(), "on a wall");
    assert_eq!(CaseKind::Unlinked.name(), "unlinked");
    assert_eq!(CaseKind::NoWallCue.name(), "no wall cue");
    assert_eq!(CaseKind::HARD.len(), 5);
    assert!(!CaseKind::HARD.contains(&CaseKind::Clean));
}
