//! G gates of inside/outside (M2D-29): the footprint-containment cue of ADR-0078 section 5e on
//! the clean and hard cases of the held-out yards, its calibration (section 5b), and today's
//! mount guess re-measured on the same cases as the baseline.

use camdeck_geo::synth::{CaseKind, CaseLabel, ContainmentCase, containment_cases, decide, p_in};

use super::gate::{Class, Gate, Goal, Measure, Sample, Stat, cluster_id};
use super::{product, seeds};

/// Replicates per held-out camera and kind.
const REPLICATES: usize = 5;
/// Fewest decided cases for a rate or a calibration check (5a, 5b).
const MIN_DECIDED: usize = 200;

/// The containment cases of the held-out seeds: the clean set, the hard set, and the cases on a
/// wall, which 5e scores in their own row rather than in the right-among-decided rate.
pub struct Cases {
    /// Clean cases.
    pub clean: Vec<ContainmentCase>,
    /// Cases of the hard kinds whose label is inside or outside.
    pub hard: Vec<ContainmentCase>,
    /// Cases whose true position lies on a building outline.
    pub on_wall: Vec<ContainmentCase>,
}

impl Cases {
    /// Every case of the held-out seeds.
    pub fn held_out() -> Self {
        let (on_wall, rest): (Vec<_>, Vec<_>) = seeds::HELD_OUT
            .flat_map(|seed| containment_cases(seed, REPLICATES))
            .partition(|c| c.label == CaseLabel::OnWall);
        let (clean, hard) = rest.into_iter().partition(|c| c.kind == CaseKind::Clean);
        Self {
            clean,
            hard,
            on_wall,
        }
    }
}

/// The cluster of `case`: its camera of its yard. The replicates, and the hard kinds, of one
/// camera share its truth, so the bootstrap resamples them together; so does the abstention bound,
/// as the cue abstains per camera and replicate on the same truth.
pub fn cluster(case: &ContainmentCase) -> u64 {
    cluster_id(case.seed, case.camera)
}

/// One case set and its gate names and targets.
struct Set<'a> {
    cases: &'a [ContainmentCase],
    rate: &'static str,
    ece: &'static str,
    worst: &'static str,
    target: f64,
    cap: f64,
    /// Whether a miss fails the run: only the sets that pass at S0 (the ratchet).
    enforced: bool,
}

/// The inside/outside rows: right among decided and calibration, clean and hard.
pub fn gates(cases: &Cases) -> Vec<(Gate, Measure)> {
    let sets = [
        Set {
            cases: &cases.clean,
            rate: "inside/outside clean, right among decided",
            ece: "inside/outside clean, ECE",
            worst: "inside/outside clean, worst band shortfall",
            target: 0.95,
            cap: 0.20,
            enforced: true,
        },
        Set {
            cases: &cases.hard,
            rate: "inside/outside hard, right among decided",
            ece: "inside/outside hard, ECE",
            worst: "inside/outside hard, worst band shortfall",
            target: 0.90,
            cap: 0.40,
            enforced: false,
        },
    ];
    let mut out = Vec::new();
    for set in sets {
        let (rate, cal) = cue(set.cases);
        let gate = |name, stat, goal| Gate {
            min_n: MIN_DECIDED,
            enforced: set.enforced,
            baseline: "none".into(),
            ..Gate::new(Class::G, name, stat, goal, "S6")
        };
        out.push((
            Gate {
                abstain_cap: Some(set.cap),
                baseline: product_baseline(set.cases),
                ..gate(set.rate, Stat::Mean, Goal::AtLeast(set.target))
            },
            Measure::Sample(rate),
        ));
        out.push((
            gate(set.ece, Stat::Ece, Goal::AtMost(0.05)),
            Measure::Sample(cal.clone()),
        ));
        out.push((
            gate(set.worst, Stat::WorstBand, Goal::AtMost(0.10)),
            Measure::Sample(cal),
        ));
    }
    out.push(on_wall(&cases.on_wall));
    out
}

/// The on-a-wall row of 5e: right is any answer but inside, an abstention included. The ADR
/// gives this row no target of its own, so it borrows the hard set's 90%.
fn on_wall(cases: &[ContainmentCase]) -> (Gate, Measure) {
    let mut sample = Sample::default();
    for case in cases {
        if let Some(right) = case.right(decide(p_in(case))) {
            sample.add(cluster(case), f64::from(u8::from(right)), false);
        }
    }
    let gate = Gate {
        min_n: MIN_DECIDED,
        baseline: product_baseline(cases),
        ..Gate::new(
            Class::G,
            "inside/outside on a wall, not called inside",
            Stat::Mean,
            Goal::AtLeast(0.90),
            "S6",
        )
    };
    (gate, Measure::Sample(sample))
}

/// The containment cue on `cases`: right among decided (with the undecided as abstentions), and
/// the same outcomes with the cue's confidence for the calibration rows.
fn cue(cases: &[ContainmentCase]) -> (Sample, Sample) {
    let mut rate = Sample::default();
    for case in cases {
        let p = p_in(case);
        match case.right(decide(p)) {
            Some(right) => {
                rate.add(cluster(case), f64::from(u8::from(right)), false);
                rate.confidence.push(f64::from(p.max(1.0 - p)));
            }
            None => rate.abstain(cluster(case)),
        }
    }
    // The calibration rows have no abstention share, so they carry no asks.
    let cal = Sample {
        values: rate.values.clone(),
        clusters: rate.clusters.clone(),
        confidence: std::mem::take(&mut rate.confidence),
        asks: Vec::new(),
    };
    (rate, cal)
}

/// Today's mount guess on `cases`, scored as the cue is: "guess R% at D% decided".
fn product_baseline(cases: &[ContainmentCase]) -> String {
    let (right, decided) = cases
        .iter()
        .filter_map(|c| c.right(product::decide(c, None)))
        .fold((0usize, 0usize), |(r, n), ok| (r + usize::from(ok), n + 1));
    format!(
        "guess {:.1}% at {:.0}% decided",
        pct(right, decided),
        pct(decided, cases.len())
    )
}

/// `a / b` in percent; 0 for no `b`.
pub fn pct(a: usize, b: usize) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 * 100.0 / b as f64
    }
}
