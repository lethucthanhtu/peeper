//! What the 3D build is doing, for the UI to show.

use super::error::Build3dError;
use super::gate::{Deferral, Profile, Readiness, Refusal};
use super::runner::Outcome;
use super::talk::Progress;

/// The state of the 3D build, from the gate's verdict to the end of a run.
#[derive(Clone, Debug, PartialEq)]
pub enum Build3dState {
    /// This PC is below a hard minimum; the build is not offered.
    Unavailable(Refusal),
    /// The build waits for a better moment.
    Waiting(Deferral),
    /// The build may start with this budget.
    Ready(Profile),
    /// The helper is building.
    Running {
        /// The stage running now.
        stage: String,
        /// How much of the whole build is done, from 0 to 1.
        fraction: f32,
        /// Estimated seconds left, once known.
        eta_s: Option<u32>,
    },
    /// The map was built and installed.
    Done {
        /// The most memory the helper used, when the platform counted it.
        peak_memory_bytes: Option<u64>,
    },
    /// The build did not install a map; the 2D map is as it was.
    Failed(Build3dError),
}

impl Build3dState {
    /// The state a gate verdict puts the build in.
    pub fn from_readiness(readiness: Readiness) -> Self {
        match readiness {
            Readiness::Ready(profile) => Self::Ready(profile),
            Readiness::Refused(why) => Self::Unavailable(why),
            Readiness::Deferred(why) => Self::Waiting(why),
        }
    }

    /// The state after a run ended.
    pub fn from_result(result: Result<Outcome, Build3dError>) -> Self {
        match result {
            Ok(outcome) => Self::Done {
                peak_memory_bytes: outcome.peak_memory_bytes,
            },
            Err(error) => Self::Failed(error),
        }
    }

    /// Whether the 2D map stays available and editable. It does in every state: the 3D build
    /// never blocks it. The match has no wildcard, so a new state must answer this too.
    pub fn keeps_2d_map(&self) -> bool {
        match self {
            Self::Unavailable(_)
            | Self::Waiting(_)
            | Self::Ready(_)
            | Self::Running { .. }
            | Self::Done { .. }
            | Self::Failed(_) => true,
        }
    }
}

impl From<Progress> for Build3dState {
    fn from(p: Progress) -> Self {
        Self::Running {
            stage: p.stage,
            fraction: p.fraction,
            eta_s: p.eta_s,
        }
    }
}

#[cfg(test)]
mod tests;
