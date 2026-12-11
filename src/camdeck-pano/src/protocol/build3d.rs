//! The `peeper-stitch build3d` protocol: the 3D site map first build (ADR-0073, plan P0.4).
//!
//! It is separate from the panorama protocol in [`super`] and has its own version, so the 3D
//! build can change without touching panorama stitching. The app starts
//! `peeper-stitch build3d`, writes one [`Request`] line to its stdin and reads [`Reply`] lines
//! from its stdout: zero or more [`ReplyBody::Progress`] lines (at most two a second), then
//! exactly one [`ReplyBody::Result`], after which the helper exits. A request whose `v` is not
//! [`VERSION`] is answered with [`FailReason::UnsupportedVersion`] and nothing is run.
//!
//! The helper writes only inside the request's work folder: one checkpoint per finished stage
//! under [`CHECKPOINT_DIR`] and, when every stage has finished, [`RESULT_FILE`]. Each file is
//! written atomically, so a stopped or killed build leaves only complete files behind. The
//! helper never writes the app's site file; installing the result is the app's job.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The longest a first build may run in the helper. It is a few minutes under the app's own
/// 60-minute limit (ADR-0073), so the helper's typed `timeout` reply arrives before the app
/// gives up and kills it.
pub const JOB_TIMEOUT: Duration = Duration::from_secs(55 * 60);

/// The `peeper-stitch` subcommand that runs a 3D build.
pub const SUBCOMMAND: &str = "build3d";

/// The version of this protocol.
pub const VERSION: u32 = 1;

/// The folder inside the work folder that holds one checkpoint file per finished stage.
pub const CHECKPOINT_DIR: &str = "checkpoints";

/// The file inside the work folder that holds the finished build.
pub const RESULT_FILE: &str = "result.json";

/// The request line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    #[serde(flatten)]
    pub job: Job,
}

impl Request {
    /// A request in this build's protocol version.
    pub fn new(job: Job) -> Self {
        Self { v: VERSION, job }
    }
}

/// What to build and with which budget.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// The 2D site file to start from (read only). An absolute path.
    pub site: String,
    /// The work folder for checkpoints and the result, an absolute path. The helper creates it
    /// if needed.
    pub work: String,
    /// Worker threads the build may use. The helper uses at most this many and never more
    /// than its own cap of four.
    pub threads: u32,
    /// The image resolution the stages work at.
    pub resolution: Resolution,
}

/// The image resolution a build works at (ADR-0073: half on 4-7 core machines).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Full,
    Half,
}

/// One reply line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub v: u32,
    #[serde(flatten)]
    pub body: ReplyBody,
}

impl Reply {
    /// A reply in this build's protocol version.
    pub fn new(body: ReplyBody) -> Self {
        Self { v: VERSION, body }
    }

    /// A finished build.
    pub fn ok() -> Self {
        Self::new(ReplyBody::Result {
            status: Status::Ok,
            reason: None,
            detail: None,
        })
    }

    /// A failed build.
    pub fn failed(reason: FailReason, detail: impl Into<String>) -> Self {
        Self::new(ReplyBody::Result {
            status: Status::Failed,
            reason: Some(reason),
            detail: Some(detail.into()),
        })
    }
}

/// The content of a reply line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ReplyBody {
    /// Progress of the whole build, for example
    /// `{"v":1,"event":"progress","stage":"site","fraction":0.4,"eta_s":90}`.
    Progress {
        /// The stage running now.
        stage: String,
        /// How much of the whole build is done, from 0 to 1.
        fraction: f32,
        /// Estimated seconds left, once there is enough progress to estimate.
        #[serde(default)]
        eta_s: Option<u32>,
    },
    /// The end of the build. With [`Status::Ok`], [`RESULT_FILE`] is in the work folder.
    Result {
        status: Status,
        #[serde(default)]
        reason: Option<FailReason>,
        #[serde(default)]
        detail: Option<String>,
    },
}

/// Whether the build finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Failed,
}

/// A machine-readable failure cause, stable across versions so the app can word it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailReason {
    /// The request line is not valid JSON or not a valid request.
    BadRequest,
    /// The request's `v` is not [`VERSION`].
    UnsupportedVersion,
    /// The site file cannot be read or is not a site file.
    BadSite,
    /// The build reached its time limit; finished stages keep their checkpoints.
    Timeout,
    /// A file in the work folder could not be written.
    Io,
}

#[cfg(test)]
mod tests;
