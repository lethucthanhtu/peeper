//! G gates of camera placement and blind spots (M2D-28, M2D-30): the oracle variant of
//! `--synthetic` (true-walker point pairs and true hand-offs) on each held-out yard, pooled over
//! cameras and true blind spots.

use super::gate::{Class, Gate, Goal, Measure, Sample, Stat};
use super::seeds;
use crate::evidence::{self, Matching};
use crate::scenario::{Config, DEFAULT_SPACING_S, Scenario};
use crate::{calibrate, pose, story_run};

/// Fewest pooled cameras for an error gate (5a).
const MIN_CAMERAS: usize = 100;
/// Fewest pooled outcomes for a rate (5a).
const MIN_OUTCOMES: usize = 200;

/// Placement errors and blind-spot hits pooled over the held-out yards.
#[derive(Debug, Default)]
pub struct Pooled {
    /// Position error of each placed camera, metres.
    pub pos_m: Vec<f64>,
    /// Heading error of each placed camera, degrees.
    pub yaw_deg: Vec<f64>,
    /// Cameras that should have been placed and were not.
    pub unplaced: usize,
    /// 1 for each true blind spot with an estimated one within reach, else 0.
    pub blind_hits: Vec<f64>,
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
        self.unplaced += e.total - e.placed;
        self.pos_m.extend(e.pos_m);
        self.yaw_deg.extend(e.yaw_deg);
        let b = pose::blind_spots(&scenario.yard, &cams, &placements);
        self.blind_hits
            .extend((0..b.truth).map(|i| f64::from(u8::from(i < b.hits))));
    }
}

/// The XY, heading and blind-spot top-1 rows.
pub fn gates(p: &Pooled) -> Vec<(Gate, Measure)> {
    let error = |name, values: &[f64], stat, limit, baseline: &str| {
        (
            Gate {
                abstain_cap: Some(0.20),
                min_n: MIN_CAMERAS,
                baseline: baseline.into(),
                ..Gate::new(Class::G, name, stat, Goal::AtMost(limit), "S7")
            },
            Measure::Sample(Sample::of(values.to_vec(), p.unplaced)),
        )
    };
    let xy = "7.57 m mean, oracle row";
    let heading = "29.4 deg mean, oracle row";
    vec![
        error(
            "camera XY error, median (m)",
            &p.pos_m,
            Stat::Median,
            1.5,
            xy,
        ),
        error("camera XY error, p90 (m)", &p.pos_m, Stat::P90, 3.0, xy),
        error(
            "heading error, median (deg)",
            &p.yaw_deg,
            Stat::Median,
            10.0,
            heading,
        ),
        error(
            "heading error, p90 (deg)",
            &p.yaw_deg,
            Stat::P90,
            20.0,
            heading,
        ),
        (
            Gate {
                min_n: MIN_OUTCOMES,
                baseline: "36.7% oracle row".into(),
                ..Gate::new(
                    Class::G,
                    "blind-spot top-1 hit rate",
                    Stat::Mean,
                    Goal::AtLeast(0.60),
                    "S6",
                )
            },
            Measure::Sample(Sample::of(p.blind_hits.clone(), 0)),
        ),
    ]
}
