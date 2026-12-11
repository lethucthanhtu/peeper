//! The request side of `peeper-stitch build3d`: one request line in, progress lines and one
//! result line out.

use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::{MIN_PROGRESS_INTERVAL, Pipeline, ProgressThrottle, eta_seconds};
pub use crate::protocol::build3d::JOB_TIMEOUT;
use crate::protocol::build3d::{FailReason, Job, Reply, ReplyBody, Request, VERSION};
use crate::stitch::Budget;
use crate::stitch::service::{Input, Watchdog, exit_stuck, send};

/// Limits of one `build3d` run.
#[derive(Clone, Copy, Debug)]
pub struct Build3dConfig {
    /// Longest the build may run; stages that finished keep their checkpoints.
    pub job_timeout: Duration,
    /// How long to wait for the request line.
    pub idle_timeout: Duration,
    /// How long past `job_timeout` a stage may keep running before the watchdog calls
    /// `on_stuck`.
    pub watchdog_grace: Duration,
    /// Called by the watchdog thread when a stage ignores the time limit.
    pub on_stuck: fn(),
    /// The shortest gap between two progress lines.
    pub min_progress_interval: Duration,
}

impl Default for Build3dConfig {
    fn default() -> Self {
        Self {
            job_timeout: JOB_TIMEOUT,
            idle_timeout: Duration::from_secs(30),
            watchdog_grace: Duration::from_secs(10),
            on_stuck: exit_stuck,
            min_progress_interval: MIN_PROGRESS_INTERVAL,
        }
    }
}

/// Reads one request from `lines`, runs `pipeline` on it and writes the replies to `out`.
/// Returns without a reply when no request arrives in time or the input closes; write errors
/// are returned, since nobody is listening. A failed progress line stops the build.
pub fn serve_one(
    lines: &Receiver<Input>,
    out: &mut impl Write,
    cfg: &Build3dConfig,
    pipeline: &Pipeline,
) -> std::io::Result<()> {
    let line = match lines.recv_timeout(cfg.idle_timeout) {
        Ok(Input::Line(line)) => line,
        Ok(Input::Rejected(why)) => return send(out, &Reply::failed(FailReason::BadRequest, why)),
        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return Ok(()),
    };
    let job = match parse(&line) {
        Ok(job) => job,
        Err(reply) => return send(out, &reply),
    };
    let budget = Budget::new(cfg.job_timeout);
    let _watchdog = Watchdog::arm(cfg.job_timeout + cfg.watchdog_grace, cfg.on_stuck);
    let started = Instant::now();
    let mut throttle = ProgressThrottle::new(cfg.min_progress_interval);
    let mut write_error: Option<std::io::Error> = None;
    let mut progress = |stage: &str, fraction: f32| {
        let now = Instant::now();
        if !throttle.admit(now) {
            return Ok(());
        }
        let reply = Reply::new(ReplyBody::Progress {
            stage: stage.to_owned(),
            fraction,
            eta_s: eta_seconds(now - started, fraction),
        });
        send(out, &reply).map_err(|e| {
            let copy = std::io::Error::new(e.kind(), e.to_string());
            write_error.get_or_insert(e);
            copy
        })
    };
    let outcome = pipeline.run(&job, &budget, &mut progress);
    if let Some(e) = write_error {
        return Err(e);
    }
    let reply = match outcome {
        Ok(()) => Reply::ok(),
        Err(e) => Reply::failed(e.reason(), e.to_string()),
    };
    send(out, &reply)
}

/// Parses the request line. The version is checked first, so a future request shape still
/// gets `unsupported_version`.
fn parse(line: &str) -> Result<Job, Reply> {
    let value: serde_json::Value = serde_json::from_str(line)
        .map_err(|e| Reply::failed(FailReason::BadRequest, format!("not JSON: {e}")))?;
    match value.get("v").and_then(serde_json::Value::as_u64) {
        Some(v) if v == u64::from(VERSION) => {}
        Some(v) => {
            return Err(Reply::failed(
                FailReason::UnsupportedVersion,
                format!(
                    "build3d protocol version {v} is not supported (this helper speaks {VERSION})"
                ),
            ));
        }
        None => {
            return Err(Reply::failed(
                FailReason::BadRequest,
                "missing protocol version",
            ));
        }
    }
    let job = serde_json::from_value::<Request>(value)
        .map(|r| r.job)
        .map_err(|e| {
            Reply::failed(
                FailReason::BadRequest,
                format!("not a build3d request: {e}"),
            )
        })?;
    for (field, path) in [("site", &job.site), ("work", &job.work)] {
        if path.is_empty() || !Path::new(path).is_absolute() {
            return Err(Reply::failed(
                FailReason::BadRequest,
                format!("{field} must be an absolute path"),
            ));
        }
    }
    Ok(job)
}

#[cfg(test)]
mod tests;
