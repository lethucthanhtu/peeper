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
}

impl Question {
    /// The automatic value the owner confirms with "Yes".
    pub fn guess_m(&self) -> f32 {
        match self {
            Self::CameraHeight { guess_m, .. } | Self::KnownDistance { guess_m, .. } => *guess_m,
        }
    }
}

/// What the owner did with the question card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// "Yes": the automatic value is right, keep it as owner-confirmed.
    Yes,
    /// "It's ___ m": the owner typed a value in metres.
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
}

/// Pick at most one question: the one about the least certain value, never about a value that is
/// already good or that the owner set. A height wins a tie with a distance.
pub fn pick_question(inputs: &QuestionInputs) -> Option<Question> {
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
