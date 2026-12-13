//! One accuracy gate of ADR-0078 section 5c and how the section 5a pass rule judges it.

use super::bootstrap::{self, Side};
use super::stats;

/// How a gate is measured (ADR-0078 section 5a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Geometry-only synthetic yards; no pixels.
    G,
    /// The deterministic image fixture.
    I,
}

/// The statistic a gate is judged on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat {
    /// Mean of the values; for 0/1 values, a rate.
    Mean,
    /// Median of the values.
    Median,
    /// 90th percentile of the values.
    P90,
    /// Expected calibration error of 0/1 outcomes against their confidences.
    Ece,
    /// Largest shortfall of a reliability band below its promise.
    WorstBand,
}

/// What the statistic must reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// A rate: its lower bound must reach the value.
    AtLeast(f64),
    /// An error: its upper bound must stay at or under the value.
    AtMost(f64),
}

/// One gate row of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    /// Metric name.
    pub name: &'static str,
    /// G or I.
    pub class: Class,
    /// The statistic the goal applies to.
    pub stat: Stat,
    /// The target.
    pub goal: Goal,
    /// Largest share of abstentions, checked on its upper bound; `None` for no cap.
    pub abstain_cap: Option<f64>,
    /// Fewest pooled values (cameras or decided cases) the 5a rule accepts.
    pub min_n: usize,
    /// The slice that owns the gate, such as `S6`.
    pub slice: &'static str,
    /// Whether a miss fails the run; an unenforced miss prints BELOW and exits zero.
    pub enforced: bool,
    /// The baseline shown next to the result.
    pub baseline: String,
}

impl Gate {
    /// An unenforced gate with no abstention cap, no minimum and no baseline.
    pub fn new(
        class: Class,
        name: &'static str,
        stat: Stat,
        goal: Goal,
        slice: &'static str,
    ) -> Self {
        Self {
            name,
            class,
            stat,
            goal,
            abstain_cap: None,
            min_n: 0,
            slice,
            enforced: false,
            baseline: String::new(),
        }
    }
}

/// What a gate measured.
#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    /// The metric does not exist yet.
    NotBuilt,
    /// Pooled values.
    Sample(Sample),
}

/// The id of the cluster of camera or item `index` of yard `seed`. The replicates of one
/// camera share their truth, so the bootstrap resamples them together.
pub fn cluster_id(seed: u64, index: usize) -> u64 {
    (seed << 32) | (index as u64 & 0xFFFF_FFFF)
}

/// One case the method was asked about, and whether it abstained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    /// Cluster of the case.
    pub cluster: u64,
    /// Whether the method gave no value.
    pub abstained: bool,
}

/// Pooled values of a gate and its abstentions, each with the cluster it belongs to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// One value per camera or decided case; 0/1 for a rate.
    pub values: Vec<f64>,
    /// Cluster of each value (one per camera of a yard); the bootstrap resamples clusters.
    pub clusters: Vec<u64>,
    /// Confidence of each value, for [`Stat::Ece`] and [`Stat::WorstBand`]; empty otherwise.
    pub confidence: Vec<f64>,
    /// Every case the abstention share is taken over, in the clusters of the values.
    pub asks: Vec<Ask>,
}

impl Sample {
    /// A sample of `values` where the `abstained` other cases gave no value. There is no camera
    /// grouping here: each value and each abstention is its own cluster. For tests; the
    /// producers know their cameras.
    #[cfg(test)]
    pub fn of(values: Vec<f64>, abstained: usize) -> Self {
        let n = values.len();
        let mut sample = Self::default();
        for (i, v) in values.into_iter().enumerate() {
            sample.add(i as u64, v, false);
        }
        for i in 0..abstained {
            sample.abstain((n + i) as u64);
        }
        sample
    }

    /// Adds a case of `cluster` with `value`; `abstained` marks it in the abstention share too.
    pub fn add(&mut self, cluster: u64, value: f64, abstained: bool) {
        self.values.push(value);
        self.clusters.push(cluster);
        self.asks.push(Ask { cluster, abstained });
    }

    /// Adds a case of `cluster` the method abstained on: no value.
    pub fn abstain(&mut self, cluster: u64) {
        self.asks.push(Ask {
            cluster,
            abstained: true,
        });
    }

    /// Cases the method abstained on.
    pub fn abstained(&self) -> usize {
        self.asks.iter().filter(|a| a.abstained).count()
    }
}

/// The verdict of one gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The bound and the abstention cap pass with enough values.
    Pass,
    /// An enforced gate missed, or an enforced gate is not built: the run fails.
    Fail,
    /// An unenforced gate missed; the named slice owns it.
    Below(&'static str),
    /// The metric does not exist yet; never a pass.
    NotBuilt,
}

/// The numbers of a measured gate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    /// Pooled values.
    pub n: usize,
    /// Mean of the values.
    pub mean: f64,
    /// Median of the values.
    pub median: f64,
    /// 90th percentile of the values.
    pub p90: f64,
    /// The gate's statistic.
    pub value: f64,
    /// Its one-sided 95% bound; `None` for no values.
    pub bound: Option<f64>,
    /// Share of abstentions, when any case was asked.
    pub abstention: Option<f64>,
}

/// A judged gate.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The gate.
    pub gate: Gate,
    /// Its numbers; `None` when not built.
    pub summary: Option<Summary>,
    /// The verdict.
    pub verdict: Verdict,
}

/// Judges `gate` on `measure` by the 5a rule.
pub fn judge(gate: Gate, measure: &Measure) -> Row {
    let Measure::Sample(sample) = measure else {
        let verdict = if gate.enforced {
            Verdict::Fail
        } else {
            Verdict::NotBuilt
        };
        return Row {
            gate,
            summary: None,
            verdict,
        };
    };
    let summary = summarise(&gate, sample);
    let verdict = if passes(&gate, sample, &summary) {
        Verdict::Pass
    } else if gate.enforced {
        Verdict::Fail
    } else {
        Verdict::Below(gate.slice)
    };
    Row {
        gate,
        summary: Some(summary),
        verdict,
    }
}

fn passes(gate: &Gate, sample: &Sample, summary: &Summary) -> bool {
    let goal = match (gate.goal, summary.bound) {
        (Goal::AtLeast(t), Some(b)) => b >= t,
        (Goal::AtMost(t), Some(b)) => b <= t,
        (_, None) => false,
    };
    let cap = gate
        .abstain_cap
        .is_none_or(|cap| abstention_bound(sample).is_some_and(|b| b <= cap));
    summary.n >= gate.min_n && goal && cap
}

/// Upper bound of the abstention share, resampling the clusters of the asked cases.
fn abstention_bound(sample: &Sample) -> Option<f64> {
    let flags: Vec<f64> = sample
        .asks
        .iter()
        .map(|a| f64::from(u8::from(a.abstained)))
        .collect();
    let ids: Vec<u64> = sample.asks.iter().map(|a| a.cluster).collect();
    bootstrap::bound(&bootstrap::groups(&ids), Side::Upper, |idx| {
        stats::mean(&flags, idx)
    })
}

fn summarise(gate: &Gate, sample: &Sample) -> Summary {
    let all: Vec<usize> = (0..sample.values.len()).collect();
    let (v, c) = (&sample.values, &sample.confidence);
    let stat = |idx: &[usize]| match gate.stat {
        Stat::Mean => stats::mean(v, idx),
        Stat::Median => stats::quantile(v, idx, 0.5),
        Stat::P90 => stats::quantile(v, idx, 0.9),
        Stat::Ece => stats::ece(v, c, idx),
        Stat::WorstBand => stats::worst_band(v, c, idx),
    };
    let clusters = bootstrap::groups(&sample.clusters);
    let bound = match gate.goal {
        Goal::AtLeast(_) => bootstrap::bound(&clusters, Side::Lower, stat),
        Goal::AtMost(_) => bootstrap::bound(&clusters, Side::Upper, stat),
    };
    Summary {
        n: all.len(),
        mean: stats::mean(v, &all),
        median: stats::quantile(v, &all, 0.5),
        p90: stats::quantile(v, &all, 0.9),
        value: stat(&all),
        bound,
        abstention: (!sample.asks.is_empty())
            .then(|| sample.abstained() as f64 / sample.asks.len() as f64),
    }
}
