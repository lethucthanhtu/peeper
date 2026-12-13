//! Tests of the gate rule, the bootstrap and the exit code of `map_eval --gates`.

use super::bootstrap::{Side, bound, groups, singletons};
use super::gate::{Class, Gate, Goal, Measure, Sample, Stat, Verdict, cluster_id, judge};
use super::stats::{BAND_MIN, bands, ece, mean, quantile, worst_band};
use super::{exit, failed, judge_all, pending, table};
use std::process::ExitCode;

/// A rate gate at least 0.9 on 200 values.
fn rate_gate(enforced: bool) -> Gate {
    Gate {
        min_n: 200,
        enforced,
        ..Gate::new(Class::G, "rate", Stat::Mean, Goal::AtLeast(0.9), "S6")
    }
}

/// `right` ones then zeros, `n` values in all.
fn rate(right: usize, n: usize) -> Measure {
    let values = (0..n).map(|i| f64::from(u8::from(i < right))).collect();
    Measure::Sample(Sample::of(values, 0))
}

#[test]
fn a_seeded_enforced_failing_gate_exits_non_zero() {
    let rows = judge_all(vec![(rate_gate(true), rate(150, 200))]);
    assert_eq!(rows[0].verdict, Verdict::Fail);
    assert!(failed(&rows));
    assert_eq!(exit(&rows), ExitCode::FAILURE);
}

#[test]
fn a_passing_gate_exits_zero() {
    let rows = judge_all(vec![(rate_gate(true), rate(200, 200))]);
    assert_eq!(rows[0].verdict, Verdict::Pass);
    assert_eq!(exit(&rows), ExitCode::SUCCESS);
}

#[test]
fn an_unenforced_miss_is_below_its_slice_and_exits_zero() {
    let rows = judge_all(vec![(rate_gate(false), rate(150, 200))]);
    assert_eq!(rows[0].verdict, Verdict::Below("S6"));
    assert_eq!(table::verdict(&rows[0]), "BELOW (S6)");
    assert_eq!(exit(&rows), ExitCode::SUCCESS);
}

#[test]
fn not_built_never_passes() {
    let unenforced = judge(rate_gate(false), &Measure::NotBuilt);
    assert_eq!(unenforced.verdict, Verdict::NotBuilt);
    assert_eq!(table::verdict(&unenforced), "NOT BUILT (S6)");
    assert_eq!(
        judge(rate_gate(true), &Measure::NotBuilt).verdict,
        Verdict::Fail
    );
    for row in judge_all(pending::gates()) {
        assert_ne!(row.verdict, Verdict::Pass, "{}", row.gate.name);
    }
}

#[test]
fn too_few_values_never_pass() {
    assert_eq!(
        judge(rate_gate(true), &rate(199, 199)).verdict,
        Verdict::Fail
    );
}

#[test]
fn the_abstention_cap_must_pass_too() {
    let gate = Gate {
        abstain_cap: Some(0.2),
        ..rate_gate(true)
    };
    let values = vec![1.0; 200];
    let row = judge(gate, &Measure::Sample(Sample::of(values, 100)));
    assert_eq!(row.verdict, Verdict::Fail);
    assert_eq!(row.summary.and_then(|s| s.abstention), Some(100.0 / 300.0));
}

#[test]
fn an_error_gate_uses_the_upper_bound() {
    let gate = Gate {
        min_n: 100,
        enforced: true,
        ..Gate::new(Class::G, "xy", Stat::Median, Goal::AtMost(1.5), "S7")
    };
    let small: Vec<f64> = (0..100).map(|i| f64::from(i % 10) * 0.1).collect();
    let row = judge(gate.clone(), &Measure::Sample(Sample::of(small, 0)));
    assert_eq!(row.verdict, Verdict::Pass);
    let large: Vec<f64> = (0..100).map(|i| 2.0 + f64::from(i % 10) * 0.1).collect();
    assert_eq!(
        judge(gate, &Measure::Sample(Sample::of(large, 0))).verdict,
        Verdict::Fail
    );
}

#[test]
fn the_bootstrap_bound_is_deterministic_and_brackets_the_mean() {
    let values: Vec<f64> = (0..300).map(|i| f64::from(u8::from(i % 7 != 0))).collect();
    let stat = |idx: &[usize]| mean(&values, idx);
    let all: Vec<usize> = (0..values.len()).collect();
    let each = singletons(values.len());
    let lower = bound(&each, Side::Lower, stat);
    let upper = bound(&each, Side::Upper, stat);
    assert_eq!(lower, bound(&each, Side::Lower, stat));
    assert_eq!(upper, bound(&each, Side::Upper, stat));
    let (Some(lo), Some(hi)) = (lower, upper) else {
        panic!("no bound on 300 values");
    };
    assert!(lo < stat(&all) && stat(&all) < hi, "{lo} {hi}");
    assert_eq!(bound(&[], Side::Lower, stat), None);
}

#[test]
fn quantile_is_nearest_rank() {
    let values = [5.0, 1.0, 4.0, 2.0, 3.0];
    let all = [0, 1, 2, 3, 4];
    assert_eq!(quantile(&values, &all, 0.5), 3.0);
    assert_eq!(quantile(&values, &all, 0.9), 5.0);
    assert_eq!(quantile(&values, &[], 0.5), 0.0);
}

#[test]
fn calibrated_bands_have_no_error_and_overconfident_ones_do() {
    // 100 outcomes at 0.95 confidence, 95 right: one band that keeps its promise.
    let conf = vec![0.95; 100];
    let right: Vec<f64> = (0..100).map(|i| f64::from(u8::from(i < 95))).collect();
    let all: Vec<usize> = (0..100).collect();
    assert!(ece(&right, &conf, &all) < 1e-9);
    assert!(worst_band(&right, &conf, &all) < 1e-9);
    let wrong: Vec<f64> = (0..100).map(|i| f64::from(u8::from(i < 75))).collect();
    assert!((worst_band(&wrong, &conf, &all) - 0.20).abs() < 1e-9);
}

#[test]
fn small_bands_are_merged() {
    let conf: Vec<f64> = (0..40).map(|i| if i < 10 { 0.55 } else { 0.85 }).collect();
    let right = vec![1.0; 40];
    let all: Vec<usize> = (0..40).collect();
    let b = bands(&right, &conf, &all);
    assert_eq!(b.len(), 1);
    assert!(b[0].n >= BAND_MIN);
}

#[test]
fn on_wall_cases_are_scored_in_their_own_row() {
    use camdeck_geo::synth::CaseLabel;
    let cases = super::inside_out::Cases::held_out();
    assert!(!cases.on_wall.is_empty());
    assert!(cases.on_wall.iter().all(|c| c.label == CaseLabel::OnWall));
    let in_rates = cases.clean.iter().chain(&cases.hard);
    assert!(in_rates.into_iter().all(|c| c.label != CaseLabel::OnWall));
    let rows = super::inside_out::gates(&cases);
    assert_eq!(rows.len(), 7);
    assert!(!rows[6].0.enforced);
}

/// 40 cameras with 5 replicates each; a camera's replicates all carry its one value, as the
/// replicates of a real camera share their truth. Half the cameras are right.
fn replicated() -> (Vec<f64>, Vec<u64>) {
    let values = (0..40u64)
        .flat_map(|c| std::iter::repeat_n(f64::from(u8::from(c % 2 == 0)), 5))
        .collect();
    let clusters = (0..40u64).flat_map(|c| std::iter::repeat_n(c, 5)).collect();
    (values, clusters)
}

#[test]
fn groups_collect_indices_by_cluster_id_in_id_order() {
    let g = groups(&[7, 3, 7, 3, 9]);
    assert_eq!(g, vec![vec![1, 3], vec![0, 2], vec![4]]);
    assert_eq!(singletons(3), vec![vec![0], vec![1], vec![2]]);
}

#[test]
fn correlated_replicates_give_a_wider_bound_by_camera_than_by_case() {
    let (values, clusters) = replicated();
    let stat = |idx: &[usize]| mean(&values, idx);
    let by_case = bound(&singletons(values.len()), Side::Lower, stat);
    let by_camera = bound(&groups(&clusters), Side::Lower, stat);
    let (Some(case), Some(camera)) = (by_case, by_camera) else {
        panic!("no bound on 200 values");
    };
    assert!(camera < case - 0.03, "camera {camera} case {case}");
    assert_eq!(by_camera, bound(&groups(&clusters), Side::Lower, stat));
}

#[test]
fn a_clustered_sample_is_judged_on_its_cluster_bound() {
    let (values, clusters) = replicated();
    let gate = Gate {
        min_n: 200,
        enforced: true,
        ..Gate::new(Class::G, "rate", Stat::Mean, Goal::AtLeast(0.41), "S6")
    };
    let mut clustered = Sample::default();
    for (v, c) in values.iter().zip(&clusters) {
        clustered.add(*c, *v, false);
    }
    let by_case = Sample::of(values, 0);
    // The mean is 0.5 either way; only the cluster bound falls under 0.41.
    assert_eq!(
        judge(gate.clone(), &Measure::Sample(by_case)).verdict,
        Verdict::Pass
    );
    assert_eq!(
        judge(gate, &Measure::Sample(clustered)).verdict,
        Verdict::Fail
    );
}

#[test]
fn the_abstention_bound_resamples_cameras_too() {
    let gate = Gate {
        abstain_cap: Some(0.58),
        enforced: true,
        ..Gate::new(Class::G, "rate", Stat::Mean, Goal::AtLeast(0.9), "S6")
    };
    let sample = |clustered: bool| {
        let mut s = Sample::default();
        for i in 0..200u64 {
            let camera = if clustered { i / 5 } else { i };
            // Whole cameras abstain: half of the 40 cameras, every replicate.
            if (i / 5) % 2 == 0 {
                s.abstain(camera);
            } else {
                s.add(camera, 1.0, false);
            }
        }
        s
    };
    let verdict = |s| judge(gate.clone(), &Measure::Sample(s)).verdict;
    assert_eq!(verdict(sample(false)), Verdict::Pass);
    assert_eq!(verdict(sample(true)), Verdict::Fail);
}

#[test]
fn a_cluster_id_names_one_camera_of_one_seed() {
    assert_eq!(cluster_id(10_000, 3), cluster_id(10_000, 3));
    assert_ne!(cluster_id(10_000, 3), cluster_id(10_000, 4));
    assert_ne!(cluster_id(10_000, 3), cluster_id(10_001, 3));
}

#[test]
fn held_out_replicates_share_a_cluster() {
    let cases = super::inside_out::Cases::held_out();
    let rows = super::inside_out::gates(&cases);
    let Measure::Sample(rate) = &rows[0].1 else {
        panic!("the clean rate row has no sample");
    };
    assert_eq!(rate.clusters.len(), rate.values.len());
    let cameras: std::collections::BTreeSet<_> = rate.clusters.iter().collect();
    assert!(cameras.len() * 2 < rate.values.len(), "{}", cameras.len());
}

/// A pooled placement result whose oracle row is `pos` metres, `yaw` degrees and `blind` percent.
fn pooled(pos: f64, yaw: f64, blind: f64) -> super::placement::Pooled {
    super::placement::Pooled {
        oracle: super::placement::OracleRow {
            pos_m: vec![pos],
            yaw_deg: vec![yaw],
            blind_pct: vec![blind],
        },
        ..Default::default()
    }
}

fn baselines(p: &super::placement::Pooled) -> Vec<String> {
    super::placement::gates(p)
        .into_iter()
        .map(|(g, _)| g.baseline)
        .collect()
}

#[test]
fn the_placement_baselines_are_computed_from_the_run() {
    let first = baselines(&pooled(2.0, 10.0, 50.0));
    assert!(first[0].contains("2.00 m"), "{first:?}");
    assert!(first[2].contains("10.0 deg"), "{first:?}");
    assert!(first[4].contains("50.0%"), "{first:?}");
    let second = baselines(&pooled(4.0, 12.0, 20.0));
    assert!(second[0].contains("4.00 m"), "{second:?}");
    assert!(second[2].contains("12.0 deg"), "{second:?}");
    assert!(second[4].contains("20.0%"), "{second:?}");
    // No seed produced an oracle row: say so instead of printing a stale number.
    let empty = baselines(&super::placement::Pooled::default());
    assert!(
        empty.iter().all(|b| b.contains("no oracle row")),
        "{empty:?}"
    );
}
