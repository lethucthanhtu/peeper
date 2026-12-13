//! Why a 3D build did not install a map. The text is short and shown to the user.

use camdeck_pano::protocol::build3d::FailReason;

/// Why a 3D build did not replace the 2D site file. In every case the 2D site file on disk is as
/// it was.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Build3dError {
    /// The helper is not installed next to the app.
    #[error("the 3D build tool is not installed")]
    Missing,
    /// The helper could not be started.
    #[error("the 3D build tool could not start")]
    Start,
    /// The helper ran past the time limit and was stopped.
    #[error("the 3D build took too long and was stopped")]
    Timeout,
    /// The helper ended or broke its pipe before a result (it may have run out of memory).
    #[error("the 3D build tool stopped without an answer")]
    Ended,
    /// A reply line was not one this build understands.
    #[error("the 3D build tool gave an answer this version does not understand")]
    Protocol,
    /// A reply line was in another protocol version.
    #[error("the 3D build tool does not match this version of the app (protocol {found})")]
    VersionMismatch {
        /// The `v` the helper sent.
        found: u32,
    },
    /// The helper said the build failed.
    #[error("{}", failed_text(*.0))]
    Failed(Option<FailReason>),
    /// The helper said it worked but its result is missing or not a site file.
    #[error("the 3D build result could not be read")]
    BadResult,
    /// The current 2D site file could not be read, so a safe install could not be promised.
    #[error("the 2D map file could not be read")]
    Site,
    /// The 2D map changed while the build ran; the build is kept out so no edit is lost.
    #[error("the 2D map changed during the 3D build, so the result was not installed")]
    Stale,
    /// The finished map could not be written.
    #[error("the 3D map could not be saved")]
    Install,
    /// The finished map could not be written and the map was edited meanwhile, so the edited map
    /// (which holds the 3D result) stays in use and is saved with the next change.
    #[error("the 3D map could not be saved yet, and the map was edited meanwhile")]
    Unsaved,
    /// The owner stopped the build; its work folder is kept so the next run resumes.
    #[error("the 3D build was stopped")]
    Cancelled,
    /// A build already runs for this data folder; only one may run at a time.
    #[error("a 3D build is already running")]
    Busy,
}

/// The user's words for a helper failure.
fn failed_text(reason: Option<FailReason>) -> &'static str {
    match reason {
        Some(FailReason::BadSite) => "the 2D map could not be read by the 3D build tool",
        Some(FailReason::Timeout) => "the 3D build took too long",
        Some(FailReason::Io) => "the 3D build could not write its files",
        Some(FailReason::BadRequest | FailReason::UnsupportedVersion) => {
            "the 3D build tool does not match this version of the app"
        }
        None => "the 3D build failed",
    }
}
