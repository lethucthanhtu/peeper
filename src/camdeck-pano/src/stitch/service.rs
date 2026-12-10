//! The request loop of `peeper-stitch`: reads protocol lines, runs jobs, writes reply lines.
//!
//! It is generic over its input and output so tests drive it without a process. It never
//! opens a network connection or a camera; the only files it touches are inside the scan folder
//! a request names.

use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use super::{Budget, StitchError, locate_frame, stitch_scan};
use crate::protocol::{
    Command, FailReason, JobStatus, PROTOCOL_VERSION, Reply, ReplyBody, Request,
};

/// Limits of one helper process.
#[derive(Clone, Copy, Debug)]
pub struct ServeConfig {
    /// Longest a single job may run (ADR-0046: 60 s).
    pub job_timeout: Duration,
    /// The process exits after this long without a request.
    pub idle_timeout: Duration,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            job_timeout: Duration::from_secs(60),
            idle_timeout: Duration::from_secs(30),
        }
    }
}

/// Why the loop ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// A `quit` request.
    Quit,
    /// The input closed.
    InputClosed,
    /// No request arrived within the idle timeout.
    Idle,
}

/// Serves requests until quit, end of input or idleness. Write errors end the loop with the
/// error, since nobody is listening.
pub fn serve(
    lines: &Receiver<String>,
    out: &mut impl Write,
    cfg: &ServeConfig,
) -> std::io::Result<Exit> {
    loop {
        let line = match lines.recv_timeout(cfg.idle_timeout) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => return Ok(Exit::Idle),
            Err(RecvTimeoutError::Disconnected) => return Ok(Exit::InputClosed),
        };
        if line.trim().is_empty() {
            continue;
        }
        match parse(&line) {
            Err(reply) => send(out, &reply)?,
            Ok(Command::Quit) => return Ok(Exit::Quit),
            Ok(command) => run_job(command, out, cfg)?,
        }
    }
}

/// Parses a request line. The version is checked first so a future request shape still gets
/// `unsupported_version`.
fn parse(line: &str) -> Result<Command, Reply> {
    let value: serde_json::Value = serde_json::from_str(line)
        .map_err(|e| Reply::failed(FailReason::BadRequest, format!("not JSON: {e}")))?;
    match value.get("v").and_then(serde_json::Value::as_u64) {
        Some(v) if v == u64::from(PROTOCOL_VERSION) => {}
        Some(v) => {
            return Err(Reply::failed(
                FailReason::UnsupportedVersion,
                format!(
                    "protocol version {v} is not supported (this helper speaks {PROTOCOL_VERSION})"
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
    serde_json::from_value::<Request>(value)
        .map(|r| r.command)
        .map_err(|e| Reply::failed(FailReason::BadRequest, format!("unknown request: {e}")))
}

fn send(out: &mut impl Write, reply: &Reply) -> std::io::Result<()> {
    let line = serde_json::to_string(reply).map_err(std::io::Error::other)?;
    writeln!(out, "{line}")?;
    out.flush()
}

fn run_job(command: Command, out: &mut impl Write, cfg: &ServeConfig) -> std::io::Result<()> {
    let budget = Budget::new(cfg.job_timeout);
    let mut write_error: Option<std::io::Error> = None;
    let mut progress = |stage: &str, done: u32, total: u32| {
        let reply = Reply::new(ReplyBody::Progress {
            stage: stage.to_owned(),
            done,
            total,
        });
        if let Err(e) = send(out, &reply) {
            write_error.get_or_insert(e);
        }
    };
    let final_reply = match command {
        Command::Stitch { scan } => {
            let outcome = stitch_scan(Path::new(&scan), &budget, &mut progress);
            outcome.map(|_| {
                Reply::new(ReplyBody::Result {
                    status: JobStatus::Ok,
                    reason: None,
                    detail: None,
                })
            })
        }
        Command::Locate { scan, frame } => {
            locate_frame(Path::new(&scan), &frame, &budget, &mut progress).map(|l| {
                Reply::new(ReplyBody::Located {
                    yaw: l.yaw,
                    pitch: l.pitch,
                    inliers: l.inliers,
                })
            })
        }
        Command::Quit => return Ok(()),
    };
    if let Some(e) = write_error {
        return Err(e);
    }
    send(out, &final_reply.unwrap_or_else(|e| failure(&e)))
}

fn failure(e: &StitchError) -> Reply {
    Reply::failed(e.reason(), e.to_string())
}

#[cfg(test)]
mod tests;
