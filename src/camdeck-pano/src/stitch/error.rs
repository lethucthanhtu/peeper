//! Typed failures of the stitcher.

use crate::manifest::ManifestError;
use crate::protocol::FailReason;

/// Why a stitch or locate job did not produce a result. The stitcher never guesses: when the
/// pictures do not support an answer it says so.
#[derive(Debug, thiserror::Error)]
pub enum StitchError {
    /// The scan folder, its manifest or a path in it is unusable.
    #[error("unusable scan: {0}")]
    BadScan(String),
    #[error("cannot read or write the scan folder: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot decode or encode a picture: {0}")]
    Image(#[from] image::ImageError),
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    /// Fewer than two frames can be used.
    #[error("need at least two usable frames, found {found}")]
    TooFewFrames { found: usize },
    #[error("{found} frames is more than the {max} the stitcher accepts")]
    TooManyFrames { found: usize, max: usize },
    /// The frames fall into groups that do not overlap each other, so their order and spacing
    /// would be a guess. `groups` holds frame indices.
    #[error("the frames do not chain into one panorama (groups: {groups:?})")]
    ChainBroken { groups: Vec<Vec<u32>> },
    /// One picture shares too little with the stitched frames to be placed.
    #[error("the picture could not be placed against the panorama")]
    NoMatch,
    /// The pairwise matches contradict each other: the solved poses leave a large error.
    #[error("the frames disagree with each other (fit error {rms_px:.1} px)")]
    Inconsistent { rms_px: f64 },
    #[error("the time limit ran out")]
    Timeout,
}

impl StitchError {
    /// The stable protocol reason for this error.
    pub fn reason(&self) -> FailReason {
        match self {
            Self::BadScan(_) | Self::Manifest(_) | Self::Image(_) => FailReason::BadScan,
            Self::Io(_) => FailReason::Io,
            Self::TooFewFrames { .. } | Self::TooManyFrames { .. } => FailReason::TooFewFrames,
            Self::ChainBroken { .. } | Self::Inconsistent { .. } => FailReason::ChainBroken,
            Self::NoMatch => FailReason::NoMatch,
            Self::Timeout => FailReason::Timeout,
        }
    }
}
