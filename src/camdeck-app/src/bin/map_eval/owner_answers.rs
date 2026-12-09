//! The owner answers the heading question (ADR-0068): every camera whose heading the solve could
//! only guess ([`camdeck_geo::solve::Heading::needs_owner`]) is asked once, the answers go into the solve as hard
//! constraints, and the placement is scored before and after. The answer is the camera's true
//! heading, either exact or off by [`NOISY_ERROR_DEG`] one way or the other (a person pointing
//! at the map is not exact).

use camdeck_geo::solve::{FixedHeading, Placement, WeightedEvidence, solve_fixed};

use crate::geo_metrics::PoseInput;
use crate::noise::Noise;
use crate::pose;
use crate::report::{SeedReport, mean};

/// How far a noisy answer is from the true heading, degrees.
pub const NOISY_ERROR_DEG: f32 = 10.0;

/// How the owner answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The true heading.
    Exact,
    /// The true heading plus or minus [`NOISY_ERROR_DEG`], the sign drawn per camera.
    Noisy,
}

/// Which evidence the placements were built from; picks the report section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// True-walker point pairs and true hand-offs.
    TruePairs,
    /// Lone pairs and motion cues, appearance off.
    AppearanceOff,
    /// Look pairs and look and motion cues, appearance on.
    AppearanceOn,
}

impl Evidence {
    fn group(self, answer: Answer) -> &'static str {
        match (self, answer) {
            (Self::TruePairs, Answer::Exact) => {
                "owner answers, exact heading: true-walker pairs and true hand-offs"
            }
            (Self::TruePairs, Answer::Noisy) => {
                "owner answers, heading off by 10 deg: true-walker pairs and true hand-offs"
            }
            (Self::AppearanceOff, Answer::Exact) => {
                "owner answers, exact heading: appearance off, weighted solve"
            }
            (Self::AppearanceOff, Answer::Noisy) => {
                "owner answers, heading off by 10 deg: appearance off, weighted solve"
            }
            (Self::AppearanceOn, Answer::Exact) => {
                "owner answers, exact heading: appearance on, weighted solve"
            }
            (Self::AppearanceOn, Answer::Noisy) => {
                "owner answers, heading off by 10 deg: appearance on, weighted solve"
            }
        }
    }
}

/// The owner's answers for the cameras in `placements` that need one. `truth_yaws[i]` is camera
/// `i`'s true heading in radians; `seed` makes the noisy signs repeatable.
pub fn answers(
    placements: &[Option<Placement>],
    truth_yaws: &[f32],
    answer: Answer,
    seed: u64,
) -> Vec<FixedHeading> {
    let mut noise = Noise::new(seed);
    let mut out = Vec::new();
    for (cam, p) in placements.iter().enumerate() {
        let (Some(p), Some(&truth)) = (p, truth_yaws.get(cam)) else {
            continue;
        };
        if !p.heading.needs_owner() {
            continue;
        }
        let off = match answer {
            Answer::Exact => 0.0,
            Answer::Noisy => {
                let sign = if noise.range(0.0, 1.0) < 0.5 {
                    -1.0
                } else {
                    1.0
                };
                sign * NOISY_ERROR_DEG.to_radians()
            }
        };
        out.push(FixedHeading {
            cam,
            yaw: truth + off,
        });
    }
    out
}

/// Mean errors of one placement, as the report prints them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Score {
    pos_m: Option<f64>,
    yaw_deg: Option<f64>,
    blind_pct: Option<f64>,
}

fn score(input: &PoseInput, placements: &[Option<Placement>]) -> Score {
    let e = pose::errors(input.yard, placements);
    let b = pose::blind_spots(input.yard, input.cams, placements);
    Score {
        pos_m: mean(&e.pos_m),
        yaw_deg: mean(&e.yaw_deg),
        blind_pct: (b.truth > 0).then(|| b.hits as f64 / b.truth as f64 * 100.0),
    }
}

/// What one round of questions did to one yard.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tally {
    asked: usize,
    before: Score,
    after: Score,
}

impl Tally {
    fn push(&self, report: &mut SeedReport, group: &'static str) {
        report.push(group, "cameras asked", "count", Some(self.asked as f64));
        let (b, a) = (self.before, self.after);
        report.push(group, "position error before answers", "m", b.pos_m);
        report.push(group, "position error after answers", "m", a.pos_m);
        report.push(group, "yaw error before answers", "deg", b.yaw_deg);
        report.push(group, "yaw error after answers", "deg", a.yaw_deg);
        report.push(group, "blind-spot top-1 before answers", "%", b.blind_pct);
        report.push(group, "blind-spot top-1 after answers", "%", a.blind_pct);
    }
}

/// Re-solves `evidence` with the exact and the noisy answers of the owner and adds the rows
/// that compare the placement before and after.
pub fn push_rows(
    report: &mut SeedReport,
    input: &PoseInput,
    evidence: &[WeightedEvidence],
    kind: Evidence,
) {
    let cams = input.cams.len();
    let truth: Vec<f32> = input.yard.cameras.iter().map(|c| c.2).collect();
    let first = solve_fixed(cams, evidence, &[]);
    let before = score(input, &first);
    for answer in [Answer::Exact, Answer::Noisy] {
        let fixed = answers(&first, &truth, answer, input.seed);
        let second = solve_fixed(cams, evidence, &fixed);
        let tally = Tally {
            asked: fixed.len(),
            before,
            after: score(input, &second),
        };
        tally.push(report, kind.group(answer));
    }
}

#[cfg(test)]
mod tests;
