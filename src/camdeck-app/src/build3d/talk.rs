//! One conversation with the helper: the request line out, reply lines in.

use camdeck_pano::protocol::build3d::{Job, Reply, ReplyBody, Request, Status, VERSION};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use super::error::Build3dError;

/// The longest reply line read; anything longer is a broken helper.
const MAX_LINE: u64 = 64 * 1024;

/// How far the build has come, as the helper last said.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// The stage running now.
    pub stage: String,
    /// How much of the whole build is done, from 0 to 1.
    pub fraction: f32,
    /// Estimated seconds left, once known.
    pub eta_s: Option<u32>,
}

impl Progress {
    /// A progress with the fraction held to 0..=1 (a bad number counts as 0).
    fn new(stage: String, fraction: f32, eta_s: Option<u32>) -> Self {
        let fraction = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        Self {
            stage,
            fraction,
            eta_s,
        }
    }
}

/// Only the version of a reply line, read before the rest so a newer helper's line is a
/// version mismatch and not a parse failure.
#[derive(Deserialize)]
struct Version {
    v: u32,
}

/// Sends `job`, forwards each progress line, and returns when the helper reports a result.
///
/// `Ok(())` means the helper said it finished; the caller still validates the result file.
pub(super) async fn talk<W, R>(
    stdin: &mut W,
    stdout: R,
    job: &Job,
    mut on_progress: impl FnMut(Progress),
) -> Result<(), Build3dError>
where
    W: AsyncWrite + Unpin,
    R: AsyncRead + Unpin,
{
    let mut line =
        serde_json::to_string(&Request::new(job.clone())).map_err(|_| Build3dError::Protocol)?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|_| Build3dError::Ended)?;
    stdin.flush().await.map_err(|_| Build3dError::Ended)?;

    let mut reader = BufReader::new(stdout);
    let mut buf = String::new();
    loop {
        buf.clear();
        let n = (&mut reader)
            .take(MAX_LINE)
            .read_line(&mut buf)
            .await
            .map_err(read_error)?;
        if n == 0 {
            return Err(Build3dError::Ended);
        }
        if !buf.ends_with('\n') && n as u64 >= MAX_LINE {
            return Err(Build3dError::Protocol);
        }
        let version: Version = serde_json::from_str(&buf).map_err(|_| Build3dError::Protocol)?;
        if version.v != VERSION {
            return Err(Build3dError::VersionMismatch { found: version.v });
        }
        let reply: Reply = serde_json::from_str(&buf).map_err(|_| Build3dError::Protocol)?;
        match reply.body {
            ReplyBody::Progress {
                stage,
                fraction,
                eta_s,
            } => on_progress(Progress::new(stage, fraction, eta_s)),
            ReplyBody::Result {
                status: Status::Ok, ..
            } => return Ok(()),
            ReplyBody::Result {
                status: Status::Failed,
                reason,
                ..
            } => return Err(Build3dError::Failed(reason)),
        }
    }
}

/// A failed read of a reply line. Bytes that are not UTF-8, such as a character cut at
/// [`MAX_LINE`], are a broken helper; any other failure means the pipe is gone.
fn read_error(e: std::io::Error) -> Build3dError {
    if e.kind() == std::io::ErrorKind::InvalidData {
        Build3dError::Protocol
    } else {
        Build3dError::Ended
    }
}

#[cfg(test)]
mod tests;
