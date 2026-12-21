use super::*;

const A: ZoneId = ZoneId(1);
const B: ZoneId = ZoneId(2);
const C: ZoneId = ZoneId(3);

fn ready(m: &TransitModel, a: ZoneId, b: ZoneId) -> ((f32, f32), f32, f32) {
    match m.state(a, b) {
        PairState::Ready {
            window_s,
            overdue_after_s,
            share,
        } => (window_s, overdue_after_s, share),
        other => panic!("expected Ready, got {other:?}"),
    }
}

/// 1..=100 s, one transit each: p10 about 10, p90 about 90, p95 about 95.
fn uniform() -> TransitModel {
    let mut m = TransitModel::new();
    for s in 1..=100 {
        m.exit(A);
        m.learn(A, B, s as f32 - 0.5);
    }
    m
}

#[test]
fn learning_until_n() {
    let mut m = TransitModel::new();
    for _ in 0..19 {
        m.exit(A);
        m.learn(A, B, 10.0);
    }
    assert_eq!(m.state(A, B), PairState::Learning { k: 19, n: 20 });
    assert_eq!(m.learning_progress(A), 19);
    m.exit(A);
    m.learn(A, B, 10.0);
    assert!(matches!(m.state(A, B), PairState::Ready { .. }));
    assert_eq!(m.learning_progress(A), LEARN_N);
    assert_eq!(m.state(B, A), PairState::Learning { k: 0, n: 20 });
}

#[test]
fn window_is_p10_p90() {
    let ((lo, hi), _, _) = ready(&uniform(), A, B);
    assert!((lo - 10.0).abs() <= 1.0, "p10 {lo}");
    assert!((hi - 90.0).abs() <= 1.0, "p90 {hi}");
}

#[test]
fn overdue_after_p95_plus_margin() {
    let (_, overdue, _) = ready(&uniform(), A, B);
    assert!((overdue - 100.0).abs() <= 1.0, "overdue {overdue}");
}

#[test]
fn share_is_split_between_destinations() {
    let mut m = TransitModel::new();
    for i in 0..80 {
        m.exit(A);
        m.learn(A, if i % 4 == 0 { C } else { B }, 12.0);
    }
    let (_, _, sb) = ready(&m, A, B);
    let (_, _, sc) = ready(&m, A, C);
    assert!(
        (sb - 0.75).abs() < 0.01 && (sc - 0.25).abs() < 0.01,
        "{sb} {sc}"
    );
    let routes = m.routes_from(A);
    assert_eq!(routes.len(), 2);
}

#[test]
fn share_counts_exits_that_never_arrived() {
    let mut m = TransitModel::new();
    for i in 0..40 {
        m.exit(A);
        if i % 2 == 0 {
            m.learn(A, B, 12.0);
        }
    }
    let (_, _, share) = ready(&m, A, B);
    assert!((share - 0.5).abs() < 0.01, "{share}");
}

#[test]
fn survival_falls_with_time() {
    let m = uniform();
    assert!((m.survival(A, B, 0.0) - 1.0).abs() < 1e-6);
    assert!((m.survival(A, B, 50.0) - 0.5).abs() < 0.02);
    assert!(m.survival(A, B, 250.0) < 1e-6);
    assert_eq!(m.survival(B, A, 10.0), 1.0);
}

#[test]
fn transits_beyond_the_last_bin_are_ignored() {
    let mut m = TransitModel::new();
    m.learn(A, B, 301.0);
    m.learn(A, B, f32::NAN);
    m.learn(A, B, -1.0);
    assert_eq!(m.state(A, B), PairState::Learning { k: 0, n: LEARN_N });
}

#[test]
fn histogram_has_no_time_of_day() {
    let m = uniform();
    let stats = m.stats();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].count, 100);
    assert_eq!(stats[0].bins.iter().sum::<u32>(), 100);
    let json = serde_json::to_value(&stats).unwrap();
    let mut keys = Vec::new();
    collect_keys(&json, &mut keys);
    assert!(!keys.is_empty());
    for k in &keys {
        for bad in ["time", "at", "stamp", "hour"] {
            assert!(!k.contains(bad), "key {k} contains {bad}");
        }
    }
}

fn collect_keys(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, v) in m {
                out.push(k.clone());
                collect_keys(v, out);
            }
        }
        serde_json::Value::Array(a) => a.iter().for_each(|v| collect_keys(v, out)),
        _ => {}
    }
}

#[test]
fn forget_drops_every_pair_and_exit_of_gone_zones() {
    let mut m = uniform();
    let c = ZoneId(9);
    m.learn(c, A, 5.0);
    m.learn(B, c, 5.0);
    m.exit(c);
    m.forget(&[A, c]);
    assert_eq!(m.state(A, B), PairState::Learning { k: 0, n: LEARN_N });
    assert!(m.routes_from(A).is_empty() && m.routes_from(c).is_empty());
    assert!(m.routes_from(B).is_empty(), "B to c went with c");
    assert!(m.stats().is_empty());
    assert!(!m.exits.contains_key(&A) && !m.exits.contains_key(&c));
}

#[test]
fn exit_counts_are_bounded() {
    let mut m = TransitModel::new();
    for z in 0..(MAX_EXITS as u32 + 10) {
        m.exit(ZoneId(z));
    }
    assert_eq!(m.exits.len(), MAX_EXITS);
}

fn trained() -> TransitModel {
    let mut m = TransitModel::new();
    for s in 0..30 {
        m.exit(A);
        m.learn(A, B, 5.0 + (s % 5) as f32);
    }
    m.exit(A);
    m.exit(C);
    m
}

#[test]
fn restore_gives_back_the_same_stats_and_exit_counts() {
    let m = trained();
    let mut r = TransitModel::new();
    r.restore(&m.stats(), m.exit_counts());
    assert_eq!(r.stats(), m.stats());
    assert_eq!(r.exit_counts(), m.exit_counts());
    assert_eq!(r.exit_counts(), vec![(A, 31), (C, 1)]);
    assert_eq!(r.state(A, B), m.state(A, B));
    assert_eq!(r.survival(A, B, 7.0), m.survival(A, B, 7.0));
}

#[test]
fn restore_replaces_what_the_model_knew() {
    let mut r = trained();
    r.restore(&[], []);
    assert!(r.stats().is_empty());
    assert!(r.exit_counts().is_empty());
}

#[test]
fn restore_recomputes_counts_and_skips_what_does_not_fit() {
    let stats = [
        TransitStats {
            a: A,
            b: B,
            bins: vec![0, 2, 3],
            count: 999,
        },
        TransitStats {
            a: A,
            b: C,
            bins: vec![1; BINS + 1],
            count: 1,
        },
        TransitStats {
            a: B,
            b: C,
            bins: Vec::new(),
            count: 0,
        },
    ];
    let mut r = TransitModel::new();
    r.restore(&stats, [(A, 0), (B, 4)]);
    let got = r.stats();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].count, &got[0].bins[..]), (5, &[0, 2, 3][..]));
    assert_eq!(
        r.exit_counts(),
        vec![(B, 4)],
        "a zero exit count is not kept"
    );
}

#[test]
fn restore_is_bounded() {
    let stats: Vec<TransitStats> = (0..MAX_PAIRS as u32 + 20)
        .map(|i| TransitStats {
            a: ZoneId(i),
            b: ZoneId(i + 1),
            bins: vec![1],
            count: 1,
        })
        .collect();
    let exits = (0..MAX_EXITS as u32 + 20).map(|i| (ZoneId(i), 1));
    let mut r = TransitModel::new();
    r.restore(&stats, exits);
    assert_eq!(r.stats().len(), MAX_PAIRS);
    assert_eq!(r.exit_counts().len(), MAX_EXITS);
}
