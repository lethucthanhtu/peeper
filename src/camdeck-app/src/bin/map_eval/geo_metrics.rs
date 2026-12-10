//! Metrics of calibration, overlap detection, camera placement and blind spots against the truth.

use camdeck_geo::PinholeCamera;
use camdeck_geo::solve::{Placement, WeightedEvidence, solve_weighted};
use camdeck_geo::synth::Yard;

use crate::calibrate::CamCalib;

use crate::cues::{cue, true_count};
use crate::evidence::{Handoff, Matching, PointPairs, shared_points, transit_evidence};
use crate::owner_answers::{self, Evidence};
use crate::pose;
use crate::report::{SeedReport, mean, ratio};
use crate::scenario::Scenario;
use crate::story_run::Run;

const CALIB: &str = "calibration (true lens known; synthetic poles and people)";

/// Adds the calibration rows.
pub fn push_calibration(report: &mut SeedReport, calibs: &[CamCalib]) {
    let col = |f: fn(&CamCalib) -> Option<f64>| {
        let v: Vec<f64> = calibs.iter().filter_map(f).collect();
        mean(&v)
    };
    report.push(CALIB, "tilt error", "deg", col(|c| c.tilt_deg));
    report.push(CALIB, "roll error", "deg", col(|c| c.roll_deg));
    report.push(CALIB, "height error", "%", col(|c| c.height_pct));
    report.push(CALIB, "ground scale error", "%", col(|c| c.scale_pct));
    let done = calibs.iter().filter(|c| c.camera.is_some()).count();
    report.push(CALIB, "cameras calibrated", "%", pct(done, calibs.len()));
}

/// Everything the overlap, placement and blind-spot rows need.
pub struct PoseInput<'a> {
    /// The seed of the yard (drives the noise of the owner's answers).
    pub seed: u64,
    /// The yard with its truth.
    pub yard: &'a Yard,
    /// The scenario's detections.
    pub scenario: &'a Scenario,
    /// The engine run.
    pub run: &'a Run,
    /// Estimated cameras.
    pub cams: &'a [Option<PinholeCamera>],
    /// The hand-offs the engine linked.
    pub engine: &'a [Handoff],
    /// The true hand-offs.
    pub oracle: &'a [Handoff],
    /// The engine run with appearance on.
    pub looked: &'a Run,
    /// The hand-offs that run linked.
    pub looked_engine: &'a [Handoff],
}

/// One way of building the evidence.
struct Variant {
    overlap_group: &'static str,
    pose_group: &'static str,
    /// Pair points by true walker (otherwise: the one person each camera sees at a time).
    oracle_points: bool,
    /// Gate the overlaps by the inlier share (otherwise take what `solve_poses` accepts).
    gated: bool,
}

const VARIANTS: [Variant; 3] = [
    Variant {
        overlap_group: "overlap, single-person heuristic, no gate (solve_poses as is)",
        pose_group: "placement, no gate, engine hand-offs",
        oracle_points: false,
        gated: false,
    },
    Variant {
        overlap_group: "overlap, single-person heuristic, inlier-share gate",
        pose_group: "placement, gate, engine hand-offs",
        oracle_points: false,
        gated: true,
    },
    Variant {
        overlap_group: "overlap, true-walker point pairs, inlier-share gate",
        pose_group: "placement, true-walker pairs and true hand-offs",
        oracle_points: true,
        gated: true,
    },
];

/// Adds the overlap, placement and blind-spot rows of every variant.
pub fn push_pose(report: &mut SeedReport, input: &PoseInput) {
    for v in &VARIANTS {
        let matching = if v.oracle_points {
            Matching::Truth
        } else {
            Matching::Lone
        };
        let shared = shared_points(input.scenario, input.cams, matching).points;
        let overlaps = pose::overlaps(&shared);
        let used = if v.gated {
            &overlaps.gated
        } else {
            &overlaps.raw
        };
        overlap_rows(report, v.overlap_group, used, &input.yard.truth.overlaps);
        let handoffs = if v.oracle_points {
            input.oracle
        } else {
            input.engine
        };
        let placements = placed(input, &shared, used, handoffs);
        pose_rows(report, v.pose_group, input, &placements);
        if v.oracle_points {
            let transits = transit_evidence(input.run, handoffs, input.cams);
            let evidence = pose::trusted(pose::evidence(&shared, used, transits));
            owner_answers::push_rows(report, input, &evidence, Evidence::TruePairs);
        }
    }
    for c in &CUED {
        push_cued(report, input, c);
    }
}

/// One way of building the evidence with the P0c cues and the weighted solve.
struct CuedVariant {
    handoff_group: &'static str,
    pose_group: &'static str,
    /// The owner's appearance setting.
    appearance: bool,
}

const CUED: [CuedVariant; 2] = [
    CuedVariant {
        handoff_group: "hand-offs, appearance off, motion cue",
        pose_group: "placement, appearance off: lone pairs, motion cue, weighted solve",
        appearance: false,
    },
    CuedVariant {
        handoff_group: "hand-offs, appearance on, look and motion cues",
        pose_group: "placement, appearance on: look pairs, look and motion cues, weighted solve",
        appearance: true,
    },
];

fn push_cued(report: &mut SeedReport, input: &PoseInput, v: &CuedVariant) {
    let (run, engine) = if v.appearance {
        (input.looked, input.looked_engine)
    } else {
        (input.run, input.engine)
    };
    let (kept, evidence) = cued_evidence(input.scenario, input.cams, run, engine, v.appearance);
    handoff_rows(report, v.handoff_group, engine, &kept, input.oracle);
    let placements = solve_weighted(input.cams.len(), &evidence);
    pose_rows(report, v.pose_group, input, &placements);
    let kind = if v.appearance {
        Evidence::AppearanceOn
    } else {
        Evidence::AppearanceOff
    };
    owner_answers::push_rows(report, input, &evidence, kind);
}

/// The P0c evidence of a run: shared points paired by look (appearance on) or lone person,
/// gated overlaps, and the cued hand-off offsets. Returns the hand-offs the cues kept too.
pub(crate) fn cued_evidence(
    scenario: &Scenario,
    cams: &[Option<PinholeCamera>],
    run: &Run,
    engine: &[Handoff],
    appearance: bool,
) -> (Vec<Handoff>, Vec<WeightedEvidence>) {
    let matching = if appearance {
        Matching::Look
    } else {
        Matching::Lone
    };
    let shared = shared_points(scenario, cams, matching);
    let overlaps = pose::overlaps(&shared.points);
    let cued = cue(run, engine, cams, appearance);
    let evidence = pose::weighted_evidence(&shared, &overlaps, cued.offsets);
    (cued.handoffs, evidence)
}

/// Recall and precision of the engine's hand-offs before and after the cues.
fn handoff_rows(
    report: &mut SeedReport,
    group: &'static str,
    engine: &[Handoff],
    kept: &[Handoff],
    truth: &[Handoff],
) {
    let (hit, kept_hit) = (true_count(engine, truth), true_count(kept, truth));
    report.push(group, "engine hand-off recall", "%", pct(hit, truth.len()));
    report.push(
        group,
        "engine hand-off precision",
        "%",
        pct(hit, engine.len()),
    );
    report.push(
        group,
        "hand-off recall after cues",
        "%",
        pct(kept_hit, truth.len()),
    );
    report.push(
        group,
        "hand-off precision after cues",
        "%",
        pct(kept_hit, kept.len()),
    );
}

fn placed(
    input: &PoseInput,
    shared: &PointPairs,
    used: &[(usize, usize)],
    handoffs: &[Handoff],
) -> Vec<Option<Placement>> {
    let transits = transit_evidence(input.run, handoffs, input.cams);
    pose::place(input.cams.len(), shared, used, transits)
}

fn overlap_rows(
    report: &mut SeedReport,
    group: &'static str,
    found: &[(usize, usize)],
    truth: &[(usize, usize)],
) {
    let hit = found.iter().filter(|p| truth.contains(p)).count();
    report.push(group, "overlap precision", "%", pct(hit, found.len()));
    report.push(group, "overlap recall", "%", pct(hit, truth.len()));
}

fn pose_rows(
    report: &mut SeedReport,
    group: &'static str,
    input: &PoseInput,
    placements: &[Option<Placement>],
) {
    let e = pose::errors(input.yard, placements);
    report.push(group, "cameras placed", "%", pct(e.placed, e.total));
    report.push(group, "camera position error", "m", mean(&e.pos_m));
    report.push(group, "camera yaw error", "deg", mean(&e.yaw_deg));
    let b = pose::blind_spots(input.yard, input.cams, placements);
    report.push(
        group,
        "blind-spot top-1 hit rate",
        "%",
        pct(b.hits, b.truth),
    );
    report.push(
        group,
        "blind spots found (true: see yard)",
        "count",
        Some(b.found as f64),
    );
}

pub(crate) fn pct(a: usize, b: usize) -> Option<f64> {
    ratio(a, b).map(|r| r * 100.0)
}
