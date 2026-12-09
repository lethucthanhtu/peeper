use super::*;
use camdeck_geo::Estimate;
use camdeck_geo::Source;
use camdeck_geo::solve::{Heading, PairEvidence};

fn placed(heading: Heading) -> Option<Placement> {
    Some(Placement {
        position: Estimate {
            value: [0.0, 0.0],
            cov: [[1.0, 0.0], [0.0, 1.0]],
            source: Source::Default,
        },
        yaw: 0.0,
        yaw_var: 0.1,
        heading,
    })
}

fn off_deg(f: &FixedHeading, truth: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let d = (f.yaw - truth).rem_euclid(tau);
    (if d > std::f32::consts::PI { d - tau } else { d })
        .to_degrees()
        .abs()
}

#[test]
fn only_cameras_that_need_the_owner_are_asked() {
    let placements = [
        placed(Heading::Reference),
        placed(Heading::Overlap),
        placed(Heading::HandOff),
        None,
        placed(Heading::HandOff),
        placed(Heading::Owner),
    ];
    let truth = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5];
    let asked = answers(&placements, &truth, Answer::Exact, 1);
    let cams: Vec<usize> = asked.iter().map(|f| f.cam).collect();
    assert_eq!(cams, [2, 4]);
}

#[test]
fn exact_answers_are_the_true_heading() {
    let placements = [placed(Heading::Reference), placed(Heading::HandOff)];
    let asked = answers(&placements, &[0.0, 2.2], Answer::Exact, 9);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].yaw, 2.2);
}

#[test]
fn noisy_answers_are_ten_degrees_off_either_way_and_repeatable() {
    let placements: Vec<_> = std::iter::once(placed(Heading::Reference))
        .chain((0..40).map(|_| placed(Heading::HandOff)))
        .collect();
    let truth: Vec<f32> = (0..41).map(|i| i as f32 * 0.1 - 2.0).collect();
    let a = answers(&placements, &truth, Answer::Noisy, 4);
    assert_eq!(a, answers(&placements, &truth, Answer::Noisy, 4));
    assert_ne!(a, answers(&placements, &truth, Answer::Noisy, 5));
    for f in &a {
        assert!((off_deg(f, truth[f.cam]) - NOISY_ERROR_DEG).abs() < 0.01);
    }
    let left = a.iter().filter(|f| f.yaw < truth[f.cam]).count();
    assert!(left > 5 && left < a.len() - 5, "both signs occur: {left}");
}

#[test]
fn no_flagged_camera_means_no_question() {
    let placements = [placed(Heading::Reference), placed(Heading::Overlap), None];
    assert!(answers(&placements, &[0.0; 3], Answer::Noisy, 1).is_empty());
}

#[test]
fn an_answer_turns_a_hand_off_camera_and_nothing_else() {
    // Camera 1 sees camera 0's ground (shared points) and camera 2 only through a hand-off.
    // Fixing camera 2's heading must keep camera 1 and 2's positions and set 2's heading.
    let evidence = vec![
        WeightedEvidence {
            a: 0,
            b: 1,
            evidence: PairEvidence::Offset {
                shift: [0.0, 10.0],
                yaw: 0.2,
                shift_var: 0.01,
                yaw_var: 0.001,
            },
            confidence: 1.0,
        },
        WeightedEvidence {
            a: 1,
            b: 2,
            evidence: PairEvidence::Transit {
                exit_a: [0.0, 8.0],
                dir_a: 0.0,
                entry_b: [0.0, -4.0],
                dir_b: 0.0,
                seconds: vec![8.0, 9.0, 8.5, 9.5],
            },
            confidence: 1.0,
        },
    ];
    let before = solve_fixed(3, &evidence, &[]);
    assert_eq!(before[2].map(|p| p.heading), Some(Heading::HandOff));
    let fixed = [FixedHeading { cam: 2, yaw: 1.0 }];
    let after = solve_fixed(3, &evidence, &fixed);
    let p = after[2].expect("camera 2 still placed");
    assert_eq!(p.heading, Heading::Owner);
    assert!((p.yaw - 1.0).abs() < 1e-5);
}

#[test]
fn rows_put_the_before_and_after_numbers_side_by_side() {
    let mut report = SeedReport::default();
    let tally = Tally {
        asked: 2,
        before: Score {
            pos_m: Some(8.0),
            yaw_deg: Some(30.0),
            blind_pct: Some(50.0),
        },
        after: Score {
            pos_m: Some(2.0),
            yaw_deg: Some(1.0),
            blind_pct: Some(100.0),
        },
    };
    tally.push(&mut report, "g");
    assert_eq!(report.get("cameras asked"), Some(2.0));
    assert_eq!(report.get("position error before answers"), Some(8.0));
    assert_eq!(report.get("position error after answers"), Some(2.0));
    assert_eq!(report.get("yaw error before answers"), Some(30.0));
    assert_eq!(report.get("yaw error after answers"), Some(1.0));
    assert_eq!(report.get("blind-spot top-1 before answers"), Some(50.0));
    assert_eq!(report.get("blind-spot top-1 after answers"), Some(100.0));
}
