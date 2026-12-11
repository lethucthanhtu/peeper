//! The request loop of `peeper-stitch`: reads protocol lines, runs jobs, writes reply lines.
//!
//! It is generic over its input and output so tests drive it without a process. It never
//! opens a network connection or a camera; the only files it touches are inside the scan folder
//! a request names.

use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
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
    /// How long past `job_timeout` a job may keep running before the watchdog calls `on_stuck`.
    pub watchdog_grace: Duration,
    /// Called by the watchdog thread when a job ignores its time limit. The helper ends the
    /// process; the app sees the exit and treats the job as failed.
    pub on_stuck: fn(),
}

/// Longest request line the helper reads (a request is a short JSON object).
pub const MAX_LINE_BYTES: usize = 64 * 1024;
/// Request lines queued between the reader thread and the job loop.
pub const QUEUE_LINES: usize = 4;

/// What the reader thread hands to [`serve`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// One request line.
    Line(String),
    /// A line that could not be read as a request (too long or not UTF-8); the text says why.
    Rejected(String),
}

/// A queue for [`read_lines`] and [`serve`].
pub fn input_queue() -> (SyncSender<Input>, Receiver<Input>) {
    mpsc::sync_channel(QUEUE_LINES)
}

/// Reads `reader` line by line into `tx`, never holding more than [`MAX_LINE_BYTES`] of a line.
/// An over-long line is skipped to its end and reported once; a line that is not UTF-8 is
/// reported. Returns when the input ends, fails, or the receiver is gone.
pub fn read_lines(mut reader: impl BufRead, tx: &SyncSender<Input>) {
    let mut line: Vec<u8> = Vec::new();
    let mut too_long = false;
    loop {
        let chunk = match reader.fill_buf() {
            Ok([]) | Err(_) => break,
            Ok(chunk) => chunk,
        };
        let newline = chunk.iter().position(|&b| b == b'\n');
        let content = &chunk[..newline.unwrap_or(chunk.len())];
        let used = newline.map_or(chunk.len(), |n| n + 1);
        if !too_long {
            if line.len() + content.len() > MAX_LINE_BYTES {
                too_long = true;
                line.clear();
            } else {
                line.extend_from_slice(content);
            }
        }
        reader.consume(used);
        if newline.is_some() {
            let input = if too_long {
                Input::Rejected(format!(
                    "request line is longer than {MAX_LINE_BYTES} bytes"
                ))
            } else {
                match String::from_utf8(std::mem::take(&mut line)) {
                    Ok(text) => Input::Line(text),
                    Err(_) => Input::Rejected("request line is not valid UTF-8".into()),
                }
            };
            line.clear();
            too_long = false;
            if tx.send(input).is_err() {
                return;
            }
        }
    }
    // A last line without a newline still counts, and is still answered when it is too long.
    if too_long {
        let _ = tx.send(Input::Rejected(format!(
            "request line is longer than {MAX_LINE_BYTES} bytes"
        )));
    } else if !line.is_empty() {
        let _ = tx.send(match String::from_utf8(line) {
            Ok(text) => Input::Line(text),
            Err(_) => Input::Rejected("request line is not valid UTF-8".into()),
        });
    }
}

/// Backstop for a job that does not honour its [`Budget`](super::Budget): dropping the guard
/// disarms it; if it is still armed after `limit`, `on_stuck` runs.
pub(crate) struct Watchdog {
    _disarm: mpsc::Sender<()>,
}

impl Watchdog {
    pub(crate) fn arm(limit: Duration, on_stuck: fn()) -> Self {
        let (tx, rx) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            if rx.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
                on_stuck();
            }
        });
        Self { _disarm: tx }
    }
}

pub(crate) fn exit_stuck() {
    eprintln!("peeper-stitch: a job ignored its time limit; exiting");
    std::process::exit(3);
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            job_timeout: Duration::from_secs(60),
            idle_timeout: Duration::from_secs(30),
            watchdog_grace: Duration::from_secs(10),
            on_stuck: exit_stuck,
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
    lines: &Receiver<Input>,
    out: &mut impl Write,
    cfg: &ServeConfig,
) -> std::io::Result<Exit> {
    loop {
        let line = match lines.recv_timeout(cfg.idle_timeout) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => return Ok(Exit::Idle),
            Err(RecvTimeoutError::Disconnected) => return Ok(Exit::InputClosed),
        };
        let line = match line {
            Input::Line(line) => line,
            Input::Rejected(why) => {
                send(out, &Reply::failed(FailReason::BadRequest, why))?;
                continue;
            }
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

/// Writes one reply line and flushes it.
pub(crate) fn send(out: &mut impl Write, reply: &impl serde::Serialize) -> std::io::Result<()> {
    let line = serde_json::to_string(reply).map_err(std::io::Error::other)?;
    writeln!(out, "{line}")?;
    out.flush()
}

fn run_job(command: Command, out: &mut impl Write, cfg: &ServeConfig) -> std::io::Result<()> {
    let budget = Budget::new(cfg.job_timeout);
    let _watchdog = Watchdog::arm(cfg.job_timeout + cfg.watchdog_grace, cfg.on_stuck);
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
