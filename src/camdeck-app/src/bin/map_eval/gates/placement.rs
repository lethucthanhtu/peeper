//! G gates of camera placement and blind spots (M2D-28, M2D-30): the oracle variant of
//! `--synthetic` (true-walker point pairs and true hand-offs) on each held-out yard, pooled over
//! cameras and true blind spots.

use super::gate::{Class, Gate, Goal, Measure, Sample, Stat, cluster_id};
use super::seeds;
use crate::evidence::{self, Matching};
use crate::scenario::{Config, DEFAULT_SPACING_S, Scenario};
use crate::{calibrate, pose, report, story_run};

/// Fewest pooled cameras for an error gate (5a).
const MIN_CAMERAS: usize = 100;
/// Fewest pooled outcomes for a rate (5a).
const MIN_OUTCOMES: usize = 200;

/// One placed camera: its yard camera as a cluster, and its errors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The camera of its yard (one value per camera, so each is its own cluster).
    pub cluster: u64,
    /// Position error, metres.
    pub pos_m: f64,
    /// Heading error, degrees.
    pub yaw_deg: f64,
}

/// The oracle row of ADR-0078 section 5: per yard the mean over its cameras (the share of its
/// blind spots hit), then the list over the yards, one entry per yard that had a sample. Its mean
/// is what `--synthetic` prints as the row's mean, here on the held-out seeds.
#[derive(Debug, Default)]
pub struct OracleRow {
    /// Mean position error of each yard, metres.
    pub pos_m: Vec<f64>,
    /// Mean heading error of each yard, degrees.
    pub yaw_deg: Vec<f64>,
    /// Blind-spot top-1 hit rate of each yard with a blind spot, percent.
    pub blind_pct: Vec<f64>,
}

/// Placement errors and blind-spot hits pooled over the held-out yards.
#[derive(Debug, Default)]
pub struct Pooled {
    /// Every placed camera.
    pub placed: Vec<Placed>,
    /// Cameras that should have been placed and were not.
    pub unplaced: Vec<u64>,
    /// 1 for each true blind spot with an estimated one within reach, else 0, with the blind
    /// spot of its yard as the cluster.
    pub blind_hits: Vec<(u64, f64)>,
    /// The oracle row of the same run, for the baseline column.
    pub oracle: OracleRow,
}

impl Pooled {
    /// Runs every held-out yard.
    pub fn held_out() -> Self {
        let config = Config::new(crate::DEFAULT_WALKERS, DEFAULT_SPACING_S);
        let mut out = Self::default();
        for seed in seeds::HELD_OUT {
            out.add(&Scenario::new(seed, &config));
        }
        out
    }

    /// Adds one yard, placed as the oracle row of `--synthetic` places it.
    fn add(&mut self, scenario: &Scenario) {
        let seed = scenario.yard.seed;
        let cams: Vec<_> = calibrate::calibrate(&scenario.yard)
            .iter()
            .map(|c| c.camera)
            .collect();
        let run = story_run::run(scenario, false);
        let oracle = evidence::oracle_handoffs(&run);
        let shared = evidence::shared_points(scenario, &cams, Matching::Truth).points;
        let gated = pose::overlaps(&shared).gated;
        let transits = evidence::transit_evidence(&run, &oracle, &cams);
        let placements = pose::place(cams.len(), &shared, &gated, transits);
        let e = pose::errors(&scenario.yard, &placements);
        let (placed, unplaced): (Vec<_>, Vec<_>) = placements
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, p)| (cluster_id(seed, i), p.is_some()))
            .partition(|&(_, is_placed)| is_placed);
        self.unplaced.extend(unplaced.into_iter().map(|(c, _)| c));
        // `pose::errors` lists one error per placed camera, in camera order.
        debug_assert_eq!(placed.len(), e.pos_m.len());
        for ((cluster, _), (pos_m, yaw_deg)) in
            placed.into_iter().zip(e.pos_m.iter().zip(&e.yaw_deg))
        {
            self.placed.push(Placed {
                cluster,
                pos_m: *pos_m,
                yaw_deg: *yaw_deg,
            });
        }
        self.oracle.pos_m.extend(report::mean(&e.pos_m));
        self.oracle.yaw_deg.extend(report::mean(&e.yaw_deg));
        let b = pose::blind_spots(&scenario.yard, &cams, &placements);
        self.blind_hits
            .extend((0..b.truth).map(|i| (cluster_id(seed, i), f64::from(u8::from(i < b.hits)))));
        self.oracle
            .blind_pct
            .extend(report::ratio(b.hits, b.truth).map(|r| r * 100.0));
    }

    /// The placed cameras' `pick`ed error as a sample: each camera is one cluster (a camera has
    /// one placement, so it has no replicates), and an unplaced camera is an abstention.
    fn errors(&self, pick: fn(&Placed) -> f64) -> Sample {
        let mut sample = Sample::default();
        for p in &self.placed {
            sample.add(p.cluster, pick(p), false);
        }
        for &cluster in &self.unplaced {
            sample.abstain(cluster);
        }
        sample
    }
}

/// `"<mean of the yard means> <unit>, oracle row"`, or a note when no yard had a sample.
fn oracle_baseline(per_yard: &[f64], precision: usize, unit: &str) -> String {
    match report::mean(per_yard) {
        Some(m) => format!("{m:.precision$}{unit} mean of seed means, oracle row"),
        None => "no oracle row".to_owned(),
    }
}

/// The XY, heading and blind-spot top-1 rows. Their baselines are the oracle row of the same
/// run (the gates place the yards as that row does), so they move with the data.
pub fn gates(p: &Pooled) -> Vec<(Gate, Measure)> {
    let error = |name, pick: fn(&Placed) -> f64, stat, limit, baseline: &str| {
        (
            Gate {
                abstain_cap: Some(0.20),
                min_n: MIN_CAMERAS,
                baseline: baseline.into(),
                ..Gate::new(Class::G, name, stat, Goal::AtMost(limit), "S7")
            },
            Measure::Sample(p.errors(pick)),
        )
    };
    let xy = oracle_baseline(&p.oracle.pos_m, 2, " m");
    let heading = oracle_baseline(&p.oracle.yaw_deg, 1, " deg");
    let mut blind = Sample::default();
    for &(cluster, hit) in &p.blind_hits {
        blind.add(cluster, hit, false);
    }
    vec![
        error(
            "camera XY error, median (m)",
            |c| c.pos_m,
            Stat::Median,
            1.5,
            &xy,
        ),
        error("camera XY error, p90 (m)", |c| c.pos_m, Stat::P90, 3.0, &xy),
        error(
            "heading error, median (deg)",
            |c| c.yaw_deg,
            Stat::Median,
            10.0,
            &heading,
        ),
        error(
            "heading error, p90 (deg)",
            |c| c.yaw_deg,
            Stat::P90,
            20.0,
            &heading,
        ),
        (
            Gate {
                min_n: MIN_OUTCOMES,
                baseline: oracle_baseline(&p.oracle.blind_pct, 1, "%"),
                ..Gate::new(
                    Class::G,
                    "blind-spot top-1 hit rate",
                    Stat::Mean,
                    Goal::AtLeast(0.60),
                    "S6",
                )
            },
            Measure::Sample(blind),
        ),
    ]
}
