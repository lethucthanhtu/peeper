//! Tests of the gate rule, the bootstrap and the exit code of `map_eval --gates`.

use super::bootstrap::{Side, bound};
use super::gate::{Class, Gate, Goal, Measure, Sample, Stat, Verdict, judge};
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
    let lower = bound(values.len(), Side::Lower, stat);
    let upper = bound(values.len(), Side::Upper, stat);
    assert_eq!(lower, bound(values.len(), Side::Lower, stat));
    assert_eq!(upper, bound(values.len(), Side::Upper, stat));
    let (Some(lo), Some(hi)) = (lower, upper) else {
        panic!("no bound on 300 values");
    };
    assert!(lo < stat(&all) && stat(&all) < hi, "{lo} {hi}");
    assert_eq!(bound(0, Side::Lower, stat), None);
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
