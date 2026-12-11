//! Why a 3D build stopped.

use crate::protocol::build3d::FailReason;

/// A 3D build failure.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// The site file cannot be read or is not a JSON object.
    #[error("site file: {0}")]
    BadSite(String),
    /// The build reached its time limit. Stages that finished keep their checkpoints.
    #[error("the build reached its time limit")]
    Timeout,
    /// A file in the work folder could not be written.
    #[error("work folder: {0}")]
    Io(#[from] std::io::Error),
}

impl BuildError {
    /// The protocol reason for this failure.
    pub fn reason(&self) -> FailReason {
        match self {
            Self::BadSite(_) => FailReason::BadSite,
            Self::Timeout => FailReason::Timeout,
            Self::Io(_) => FailReason::Io,
        }
    }
}
