//! Asks the `peeper-stitch` helper where one picture looks on a finished scan (ADR-0046
//! section 3, ADR-0078 section 4).
//!
//! The helper places a file inside the scan folder against the stitched frames and answers
//! with the yaw and pitch of its centre. One helper runs per call, for at most [`TIMEOUT`].
//! The helper sits in a kill-on-close Job Object, so dropping the future ends it.

use std::path::Path;
use std::time::Duration;

use camdeck_pano::protocol::{Command, FailReason, JobStatus, ReplyBody};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};

use super::stitch::{StitchError, read_reply, run_helper, send};

/// The longest one locate job may run before the helper is killed.
pub(super) const TIMEOUT: Duration = Duration::from_secs(20);

/// Where a picture looks, in the scan's own yaw and pitch (degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Located {
    /// Heading of the picture's centre.
    pub yaw: f64,
    /// Elevation of the picture's centre.
    pub pitch: f64,
    /// How many feature matches support the answer.
    pub inliers: u32,
}

/// Starts the helper at `exe` and places `frame`, a file named relative to `scan_dir`, against
/// the stitched frames of that scan.
pub(super) async fn locate(
    exe: &Path,
    data_dir: &Path,
    scan_dir: &Path,
    frame: &str,
) -> Result<Located, StitchError> {
    run_helper(exe, data_dir, TIMEOUT, |stdin, stdout| {
        talk(stdin, stdout, scan_dir, frame)
    })
    .await
}

/// Sends the locate request and reads replies until the job's answer. Progress lines are
/// skipped.
pub(super) async fn talk<W, R>(
    mut stdin: W,
    stdout: R,
    scan_dir: &Path,
    frame: &str,
) -> Result<Located, StitchError>
where
    W: AsyncWrite + Unpin,
    R: AsyncRead + Unpin,
{
    let command = Command::Locate {
        scan: scan_dir.to_string_lossy().into_owned(),
        frame: frame.to_owned(),
    };
    send(&mut stdin, command).await?;
    let mut reader = BufReader::new(stdout);
    loop {
        match read_reply(&mut reader).await?.body {
            ReplyBody::Progress { .. } => {}
            ReplyBody::Located {
                yaw,
                pitch,
                inliers,
            } => {
                return Ok(Located {
                    yaw,
                    pitch,
                    inliers,
                });
            }
            ReplyBody::Result {
                status: JobStatus::Ok,
                ..
            } => return Err(StitchError::Protocol),
            ReplyBody::Result { reason, .. } => {
                return Err(StitchError::Failed(reason.unwrap_or(FailReason::BadScan)));
            }
        }
    }
}

#[cfg(test)]
#[path = "locate_tests.rs"]
mod tests;
