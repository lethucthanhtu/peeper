//! The `peeper-stitch` helper protocol: versioned JSON lines (ADR-0046, ADR-0064 helper rules).
//!
//! The app writes one [`Request`] per line to the helper's stdin and reads [`Reply`] lines from
//! its stdout. Every line carries `"v"`; a line with another version is answered with
//! [`FailReason::UnsupportedVersion`] and nothing is run. A job ends with exactly one
//! [`ReplyBody::Result`] or [`ReplyBody::Located`] line. These types need only `serde`, so the
//! app can use them with `default-features = false`.

use serde::{Deserialize, Serialize};

pub mod build3d;

/// The protocol version this build speaks.
pub const PROTOCOL_VERSION: u32 = 1;

/// One request line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    #[serde(flatten)]
    pub command: Command,
}

impl Request {
    /// A request in this build's protocol version.
    pub fn new(command: Command) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            command,
        }
    }
}

/// What the helper is asked to do. Paths are folders and files on the local disk; the helper
/// reads nothing outside the scan folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Stitch the frames of a scan folder, write `panorama.jpg`, `panorama_preview.jpg` and the
    /// `stitch` section of `scan.json`.
    Stitch { scan: String },
    /// Place one new picture (a file inside the scan folder) against the stitched frames.
    Locate { scan: String, frame: String },
    /// Exit now.
    Quit,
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
        Self {
            v: PROTOCOL_VERSION,
            body,
        }
    }

    /// A failure reply.
    pub fn failed(reason: FailReason, detail: impl Into<String>) -> Self {
        Self::new(ReplyBody::Result {
            status: JobStatus::Failed,
            reason: Some(reason),
            detail: Some(detail.into()),
        })
    }
}

/// The content of a reply line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ReplyBody {
    /// Progress through a stage, for example `{"stage":"features","done":3,"total":12}`.
    Progress {
        stage: String,
        done: u32,
        total: u32,
    },
    /// The end of a `stitch` job.
    Result {
        status: JobStatus,
        #[serde(default)]
        reason: Option<FailReason>,
        #[serde(default)]
        detail: Option<String>,
    },
    /// The end of a `locate` job: the direction the picture looks at.
    Located { yaw: f64, pitch: f64, inliers: u32 },
}

/// Whether a job worked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Ok,
    Failed,
}

/// A machine-readable failure cause, stable across versions so the app can word it for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailReason {
    /// The request line is not valid JSON or not a known command.
    BadRequest,
    /// The request's `v` is not [`PROTOCOL_VERSION`].
    UnsupportedVersion,
    /// The scan folder, its manifest or a frame cannot be read or has an unsafe path.
    BadScan,
    /// Fewer than two usable frames.
    TooFewFrames,
    /// The frames do not overlap enough to be chained; the panorama would be a guess.
    ChainBroken,
    /// A single picture could not be placed.
    NoMatch,
    /// The job took longer than the helper's time limit.
    Timeout,
    /// A file could not be written.
    Io,
}

#[cfg(test)]
mod tests;
