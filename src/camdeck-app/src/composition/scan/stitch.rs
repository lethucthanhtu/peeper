//! Stitches a finished scan in the `peeper-stitch` helper (ADR-0046 section 3, ADR-0064
//! helper rules).
//!
//! The helper runs next to the app inside a kill-on-close Job Object, with no window and at
//! below-normal priority. The app writes one versioned JSON request line and reads reply lines
//! until the job's result. The helper writes the panorama files and the manifest's `stitch`
//! section itself; on success the app reads that section back. The whole job has
//! [`TIMEOUT`]; dropping the running future drops the child, which kills the helper.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use camdeck_bridge::host::spawner::{ChildStdin, ChildStdout};
use camdeck_pano::manifest::{StitchResult, StitchStatus};
use camdeck_pano::protocol::{
    Command, FailReason, JobStatus, PROTOCOL_VERSION, Reply, ReplyBody, Request,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use super::store::read_manifest;

/// The helper's file name, next to the app's own.
pub(super) const HELPER: &str = "peeper-stitch.exe";
/// The longest a stitch job may run before it is killed.
pub(super) const TIMEOUT: Duration = Duration::from_secs(60);
/// The helper's memory cap; a 12-frame stitch peaks near half of it.
const MEMORY_MB: u32 = 1024;
/// The longest reply line read; anything longer is a broken helper.
const MAX_LINE: u64 = 64 * 1024;

/// Why a stitch did not produce a panorama. The text is short and shown to the user.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum StitchError {
    /// The helper is not installed next to the app.
    #[error("the stitching tool is not installed")]
    Missing,
    /// The helper could not be started.
    #[error("the stitching tool could not start")]
    Start,
    /// The helper ran past [`TIMEOUT`].
    #[error("stitching took too long")]
    Timeout,
    /// The helper ended or broke its pipe before a result.
    #[error("the stitching tool stopped without an answer")]
    Ended,
    /// A reply line was not one this build understands.
    #[error("the stitching tool gave an answer this version does not understand")]
    Protocol,
    /// The helper said the job failed.
    #[error("{}", reason_text(*.0))]
    Failed(FailReason),
    /// The helper said it worked but the manifest holds no usable result.
    #[error("the stitched result could not be read")]
    Result,
}

/// The user's words for a helper failure.
fn reason_text(r: FailReason) -> &'static str {
    match r {
        FailReason::TooFewFrames => "fewer than two frames could be used",
        FailReason::ChainBroken | FailReason::NoMatch => {
            "the frames do not overlap enough to be joined"
        }
        FailReason::Timeout => "stitching took too long",
        FailReason::BadScan => "the saved scan could not be read",
        FailReason::Io => "the panorama could not be written",
        FailReason::BadRequest | FailReason::UnsupportedVersion => {
            "the stitching tool does not match this version of the app"
        }
    }
}

/// Where the helper is installed: next to the running app.
pub(super) fn helper_path() -> Result<PathBuf, StitchError> {
    let exe = std::env::current_exe().map_err(|_| StitchError::Missing)?;
    let path = exe.with_file_name(HELPER);
    if path.is_file() {
        Ok(path)
    } else {
        Err(StitchError::Missing)
    }
}

/// Starts the helper at `exe`, runs `job` on its pipes and kills the helper when `job` ends or
/// runs past `limit`. `Timeout` when it ran past. Dropping the future drops the child, which
/// kills the helper. Shared by every request the app makes of the helper.
pub(super) async fn run_helper<T, F>(
    exe: &Path,
    data_dir: &Path,
    limit: Duration,
    job: impl FnOnce(ChildStdin, ChildStdout) -> F,
) -> Result<T, StitchError>
where
    F: Future<Output = Result<T, StitchError>>,
{
    let child =
        camdeck_bridge::host::job::spawn_helper(exe, data_dir, &[], MEMORY_MB).map_err(|e| {
            tracing::warn!(kind = %e.kind(), "stitch helper did not start");
            StitchError::Start
        })?;
    let mut stderr = child.stderr;
    // An unread stderr pipe that fills up would stall the helper.
    let drain = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
    });
    let res = tokio::time::timeout(limit, job(child.stdin, child.stdout)).await;
    child.handle.kill();
    drain.abort();
    res.map_err(|_| StitchError::Timeout)?
}

/// Starts the helper at `exe`, stitches the scan in `scan_dir` and returns the manifest's new
/// `stitch` section. `progress` gets `(done, total)` of each stage.
pub(super) async fn stitch(
    exe: &Path,
    data_dir: &Path,
    scan_dir: &Path,
    progress: impl FnMut(u32, u32),
) -> Result<StitchResult, StitchError> {
    run_helper(exe, data_dir, TIMEOUT, |stdin, stdout| {
        talk(stdin, stdout, scan_dir, progress)
    })
    .await?;
    let dir = scan_dir.to_owned();
    tokio::task::spawn_blocking(move || read_result(&dir))
        .await
        .map_err(|_| StitchError::Result)?
}

/// Writes one request line and flushes it.
pub(super) async fn send<W: AsyncWrite + Unpin>(
    stdin: &mut W,
    command: Command,
) -> Result<(), StitchError> {
    let mut line =
        serde_json::to_string(&Request::new(command)).map_err(|_| StitchError::Protocol)?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|_| StitchError::Ended)?;
    stdin.flush().await.map_err(|_| StitchError::Ended)
}

/// Sends the stitch request and reads replies until the job's result.
pub(super) async fn talk<W, R>(
    mut stdin: W,
    stdout: R,
    scan_dir: &Path,
    mut progress: impl FnMut(u32, u32),
) -> Result<(), StitchError>
where
    W: AsyncWrite + Unpin,
    R: AsyncRead + Unpin,
{
    let scan = scan_dir.to_string_lossy().into_owned();
    send(&mut stdin, Command::Stitch { scan }).await?;
    let mut reader = BufReader::new(stdout);
    loop {
        match read_reply(&mut reader).await?.body {
            ReplyBody::Progress { done, total, .. } => progress(done, total),
            ReplyBody::Result {
                status: JobStatus::Ok,
                ..
            } => return Ok(()),
            ReplyBody::Result { reason, .. } => {
                return Err(StitchError::Failed(reason.unwrap_or(FailReason::BadScan)));
            }
            ReplyBody::Located { .. } => return Err(StitchError::Protocol),
        }
    }
}

/// Reads one reply line in this build's protocol version.
pub(super) async fn read_reply<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
) -> Result<Reply, StitchError> {
    let mut buf = String::new();
    let n = (&mut *reader)
        .take(MAX_LINE)
        .read_line(&mut buf)
        .await
        .map_err(|_| StitchError::Protocol)?;
    if n == 0 {
        return Err(StitchError::Ended);
    }
    if !buf.ends_with('\n') && n as u64 == MAX_LINE {
        return Err(StitchError::Protocol);
    }
    let reply: Reply = serde_json::from_str(buf.trim_end()).map_err(|_| StitchError::Protocol)?;
    if reply.v != PROTOCOL_VERSION {
        return Err(StitchError::Protocol);
    }
    Ok(reply)
}

/// The `stitch` section the helper wrote into the scan's manifest.
pub(super) fn read_result(scan_dir: &Path) -> Result<StitchResult, StitchError> {
    let manifest = read_manifest(scan_dir).map_err(|_| StitchError::Result)?;
    match manifest.stitch {
        Some(s) if s.status == StitchStatus::Ok => Ok(s),
        _ => Err(StitchError::Result),
    }
}

#[cfg(test)]
#[path = "stitch_tests.rs"]
mod tests;
