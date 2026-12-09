//! The one question a build may ask, and the answers the owner can give.

use camdeck_geo::{ConfidenceLabel, Estimate, Source};

use crate::key::CameraKey;

/// The single question shown with a draft map (spec section 7.3).
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    /// "Is this camera about `guess_m` metres above the ground?"
    CameraHeight {
        /// The camera asked about.
        cam: CameraKey,
        /// The automatic height, metres.
        guess_m: f32,
    },
    /// "Are these two cameras about `guess_m` metres apart?"
    KnownDistance {
        /// One camera of the pair.
        a: CameraKey,
        /// The other camera of the pair.
        b: CameraKey,
        /// The automatic distance, metres.
        guess_m: f32,
    },
    /// "Which way does this camera look?" — the map placed it only through hand-offs (or not at
    /// all), so its heading is a guess. The owner turns an arrow on the map.
    CameraHeading {
        /// The camera asked about.
        cam: CameraKey,
        /// The guessed heading in the site frame, degrees clockwise from +y.
        guess_deg: f32,
    },
}

impl Question {
    /// The automatic value the owner confirms with "Yes": metres, or degrees for a heading.
    pub fn guess(&self) -> f32 {
        match self {
            Self::CameraHeight { guess_m, .. } | Self::KnownDistance { guess_m, .. } => *guess_m,
            Self::CameraHeading { guess_deg, .. } => *guess_deg,
        }
    }

    /// The owner's answer as the value to store, or `None` when it cannot be one: a heading is
    /// any finite angle (wrapped to `0..360`), a height or distance must be above zero.
    pub fn accept(&self, value: f32) -> Option<f32> {
        if !value.is_finite() {
            return None;
        }
        match self {
            Self::CameraHeading { .. } => Some(wrap_deg(value)),
            Self::CameraHeight { .. } | Self::KnownDistance { .. } => {
                (value > 0.0).then_some(value)
            }
        }
    }
}

/// `deg` as a compass bearing in `0..360`.
pub fn wrap_deg(deg: f32) -> f32 {
    let wrapped = deg.rem_euclid(360.0);
    // `rem_euclid` can round up to exactly 360 for tiny negative inputs.
    if wrapped >= 360.0 { 0.0 } else { wrapped }
}

/// What the owner did with the question card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// "Yes": the automatic value is right, keep it as owner-confirmed.
    Yes,
    /// "It's ___ m" (metres), or "Looks right" on a turned heading arrow (degrees).
    Value(f32),
    /// "Skip": keep the automatic value and its confidence.
    Skip,
}

/// The uncertain values of a solved draft, as far as the question picker needs them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestionInputs {
    /// Camera heights above ground.
    pub heights: Vec<(CameraKey, Estimate<f32>)>,
    /// Distances between linked camera pairs.
    pub distances: Vec<(CameraKey, CameraKey, Estimate<f32>)>,
    /// Headings the solve could only guess (no overlap pinned them), degrees.
    pub headings: Vec<(CameraKey, Estimate<f32>)>,
}

/// Pick at most one question: the one about the least certain value, never about a value that is
/// already good or that the owner set. A height wins a tie with a distance.
///
/// A guessed heading comes before any height or distance: a wrong heading turns every camera
/// placed from it, so it skews more of the map than one scale value (ADR-0068). Among guessed
/// headings the widest one is asked; the first listed wins a tie.
pub fn pick_question(inputs: &QuestionInputs) -> Option<Question> {
    pick_heading(&inputs.headings).or_else(|| pick_scale(inputs))
}

fn pick_heading(headings: &[(CameraKey, Estimate<f32>)]) -> Option<Question> {
    headings
        .iter()
        .filter(|(_, e)| e.source != Source::OwnerSet && e.value.is_finite())
        // `rev` because `max_by` keeps the last of equal maxima.
        .rev()
        .max_by(|(_, x), (_, y)| x.cov.total_cmp(&y.cov))
        .map(|(cam, e)| Question::CameraHeading {
            cam: cam.clone(),
            guess_deg: wrap_deg(e.value),
        })
}

fn pick_scale(inputs: &QuestionInputs) -> Option<Question> {
    let heights = inputs
        .heights
        .iter()
        .filter(|(_, e)| askable(e))
        .map(|(cam, e)| {
            let q = Question::CameraHeight {
                cam: cam.clone(),
                guess_m: e.value,
            };
            (e.relative_sigma(), q)
        });
    let distances = inputs
        .distances
        .iter()
        .filter(|(_, _, e)| askable(e))
        .map(|(a, b, e)| {
            let q = Question::KnownDistance {
                a: a.clone(),
                b: b.clone(),
                guess_m: e.value,
            };
            (e.relative_sigma(), q)
        });
    // `max_by` keeps the last of equal maxima, so chain distances first to let heights win ties.
    distances
        .chain(heights)
        .max_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, q)| q)
}

/// Worth asking: not good already, not owner-set, and a value the owner could confirm.
fn askable(e: &Estimate<f32>) -> bool {
    e.source != Source::OwnerSet
        && e.value.is_finite()
        && e.value > 0.0
        && e.label() != ConfidenceLabel::Good
}
