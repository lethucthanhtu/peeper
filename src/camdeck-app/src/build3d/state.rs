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
    Failed {
        /// Why the build ended without a map.
        error: Build3dError,
        /// The most memory the helper used, when it started and the platform counted it.
        peak_memory_bytes: Option<u64>,
    },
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
    pub fn from_outcome(outcome: Outcome) -> Self {
        let peak_memory_bytes = outcome.peak_memory_bytes;
        match outcome.result {
            Ok(()) => Self::Done { peak_memory_bytes },
            Err(error) => Self::Failed {
                error,
                peak_memory_bytes,
            },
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
