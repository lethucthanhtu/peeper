//! The measurement itself: a sweep to each end, then always stop and go home.

use camdeck_core::traits::{Ptz, PtzVelocity};
use camdeck_sitemap::model::{PanRange, RangeSource};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::frames::{grab_within, wait_for_picture};
use super::home::{Offset, go_home};
use super::{
    DIRECTION_TIMEOUT, Failure, Frames, KEEP_ALIVE, PAN_EPS, Phase, Pictures, Request, SPEED,
    STALL_READS, STILL_PX, Stall, TICK, wrapped,
};

/// How one sweep ended.
struct Sweep {
    /// The pan read at the end, closed loop.
    end: Option<f32>,
    /// The position crossed the seam: the camera turns all the way round.
    wrapped: bool,
    /// The pictures of the sweep.
    pictures: Pictures,
    /// The position or the picture changed during the sweep.
    moved: bool,
}

/// Turns the camera to both ends and back, and returns what was learned. `progress` hears each
/// phase. Once a move went out, whatever happens, the camera gets a stop and is brought back home
/// before this returns; a cancel before the first move sends nothing at all.
pub async fn measure(
    ptz: &dyn Ptz,
    frames: &dyn Frames,
    req: &Request,
    cancel: &CancellationToken,
    progress: &(dyn Fn(Phase) + Send + Sync),
) -> Result<PanRange, Failure> {
    let start = ptz
        .position()
        .await
        .ok()
        .map(|p| p.pan)
        .filter(|p| p.is_finite());
    if start.is_none() && !wait_for_picture(frames, cancel).await? {
        // Nothing to tell where the camera is: do not move it at all.
        return Err(Failure::Blind);
    }
    let mut offset = Offset::default();
    let result = sweeps(ptz, frames, req, cancel, progress, start, &mut offset).await;
    if !offset.sent() {
        // Cancelled before the first move: the camera never moved, so it is left alone.
        return result;
    }
    progress(Phase::Returning);
    go_home(ptz, req.home.as_ref(), start, &offset).await;
    result
}

/// Both sweeps and what they add up to. `offset` keeps how far the camera went, for the way back.
async fn sweeps(
    ptz: &dyn Ptz,
    frames: &dyn Frames,
    req: &Request,
    cancel: &CancellationToken,
    progress: &(dyn Fn(Phase) + Send + Sync),
    start: Option<f32>,
    offset: &mut Offset,
) -> Result<PanRange, Failure> {
    progress(Phase::Left);
    let left = sweep(ptz, frames, -1.0, start, cancel, offset).await?;
    if left.wrapped {
        return Ok(PanRange::full_turn());
    }
    progress(Phase::Right);
    let right = sweep(ptz, frames, 1.0, left.end, cancel, offset).await?;
    if right.wrapped {
        return Ok(PanRange::full_turn());
    }
    if !left.moved && !right.moved {
        return Err(Failure::NoMovement);
    }
    let span_deg = right.pictures.degrees(req.hfov_deg);
    let left_deg = left.pictures.degrees(req.hfov_deg);
    let source = match (span_deg, left.end, right.end) {
        (Some(_), _, _) => RangeSource::Pictures,
        (None, Some(_), Some(_)) => RangeSource::Positions,
        (None, _, _) => return Err(Failure::NoDegrees),
    };
    Ok(PanRange {
        left_limit: left.end,
        right_limit: right.end,
        span_deg,
        left_deg,
        full_turn: false,
        source,
    })
}

/// Turns the camera in `dir` (-1 left, 1 right) until it stops at an end.
async fn sweep(
    ptz: &dyn Ptz,
    frames: &dyn Frames,
    dir: f32,
    from: Option<f32>,
    cancel: &CancellationToken,
    offset: &mut Offset,
) -> Result<Sweep, Failure> {
    let began = Instant::now();
    let mut at_end = Stall::new(STALL_READS, PAN_EPS);
    let mut still = Stall::new(STALL_READS, STILL_PX);
    let mut pictures = Pictures::default();
    let mut last = from;
    let mut moved = false;
    if let Some(frame) = grab_within(frames, cancel).await? {
        pictures.feed(frame);
    }
    if let Some(pan) = from {
        at_end.position(pan);
    }
    loop {
        if cancel.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        if began.elapsed() > DIRECTION_TIMEOUT {
            return Err(Failure::Timeout);
        }
        offset.sending();
        ptz.continuous_move(PtzVelocity::clamped(dir * SPEED, 0.0, 0.0), KEEP_ALIVE)
            .await
            .map_err(|e| Failure::Camera(e.to_string()))?;
        tokio::select! {
            () = cancel.cancelled() => return Err(Failure::Cancelled),
            () = tokio::time::sleep(TICK) => {}
        }
        let shift = match grab_within(frames, cancel).await? {
            Some(frame) => pictures.feed(frame),
            None => None,
        };
        let stalled = if let Some(prev) = last {
            let pan = ptz
                .position()
                .await
                .map_err(|e| Failure::Camera(e.to_string()))?
                .pan;
            if wrapped(prev, pan) {
                return Ok(Sweep {
                    end: None,
                    wrapped: true,
                    pictures,
                    moved: true,
                });
            }
            let step = (pan - prev).abs() > PAN_EPS;
            moved |= step;
            last = Some(pan);
            at_end.position(pan)
        } else {
            // Open loop: an unmatched pair of frames counts as movement.
            let px = shift.unwrap_or(f32::INFINITY);
            if px > STILL_PX {
                offset.ran(dir, TICK);
            }
            still.change(px)
        };
        if stalled {
            return Ok(Sweep {
                end: last,
                wrapped: false,
                moved: moved || pictures.moved(),
                pictures,
            });
        }
    }
}
