//! Bringing the camera back after a measurement, whatever happened.

use std::time::Duration;

use camdeck_core::ids::PresetId;
use camdeck_core::traits::{Ptz, PtzVelocity};
use tokio::time::Instant;

use super::{HOME_EPS, KEEP_ALIVE, RETURN_TIMEOUT, SPEED, TICK};

/// Slowest speed on the way back to the starting pan, so the camera does not overshoot.
const CREEP: f32 = 0.05;

/// How far an open-loop camera turned from where it started: seconds of turning, signed (right
/// positive). Only an estimate: the camera's speed is assumed the same both ways.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offset {
    secs: f32,
    sent: bool,
}

impl Offset {
    /// The camera turned in `dir` (-1 left, 1 right) for `d`.
    pub fn ran(&mut self, dir: f32, d: Duration) {
        self.secs += dir.signum() * d.as_secs_f32();
    }

    /// Seconds turned, signed.
    pub fn secs(&self) -> f32 {
        self.secs
    }

    /// A move is about to go to the camera; from now on it must be stopped and brought back.
    pub fn sending(&mut self) {
        self.sent = true;
    }

    /// Whether any move went to the camera.
    pub fn sent(&self) -> bool {
        self.sent
    }
}

/// Stops the camera and brings it back: to `home` when there is a home preset, else back to the
/// starting pan `start` (closed loop), else back for the time it turned (open loop). Never fails
/// and never takes longer than [`RETURN_TIMEOUT`] plus one command; always ends with a stop.
pub async fn go_home(ptz: &dyn Ptz, home: Option<&PresetId>, start: Option<f32>, offset: &Offset) {
    let _ = ptz.stop().await;
    if let Some(id) = home
        && ptz.goto_preset(id).await.is_ok()
    {
        return;
    }
    match start {
        Some(start) => back_to_pan(ptz, start).await,
        None => back_for_time(ptz, offset).await,
    }
    let _ = ptz.stop().await;
}

/// Closed loop: turns toward `start` until within [`HOME_EPS`], past it, or out of time.
async fn back_to_pan(ptz: &dyn Ptz, start: f32) {
    let began = Instant::now();
    let mut before: Option<f32> = None;
    while began.elapsed() < RETURN_TIMEOUT {
        let Ok(pos) = ptz.position().await else {
            return;
        };
        let diff = short_way(start - pos.pan);
        let passed = before.is_some_and(|b| b.signum() != diff.signum());
        if diff.abs() <= HOME_EPS || passed {
            return;
        }
        before = Some(diff);
        let speed = (diff.abs() * 2.0).clamp(CREEP, SPEED) * diff.signum();
        if ptz
            .continuous_move(PtzVelocity::clamped(speed, 0.0, 0.0), KEEP_ALIVE)
            .await
            .is_err()
        {
            return;
        }
        tokio::time::sleep(TICK).await;
    }
}

/// Open loop: turns back the other way for as long as the camera turned (best effort).
async fn back_for_time(ptz: &dyn Ptz, offset: &Offset) {
    let secs = offset.secs();
    if secs.abs() < f32::EPSILON {
        return;
    }
    let total = Duration::from_secs_f32(secs.abs()).min(RETURN_TIMEOUT);
    let v = PtzVelocity::clamped(-secs.signum() * SPEED, 0.0, 0.0);
    let began = Instant::now();
    while let Some(left) = time_left(total, began.elapsed()) {
        if ptz.continuous_move(v, KEEP_ALIVE).await.is_err() {
            return;
        }
        tokio::time::sleep(left.min(TICK)).await;
    }
}

/// What is left of `total` after `elapsed`, or `None` when it is used up. The clock is read once
/// by the caller, so a read between the check and the subtraction cannot underflow.
fn time_left(total: Duration, elapsed: Duration) -> Option<Duration> {
    Some(total.saturating_sub(elapsed)).filter(|left| !left.is_zero())
}

/// A pan difference the short way round the ±1 seam.
fn short_way(diff: f32) -> f32 {
    if diff > 1.0 {
        diff - 2.0
    } else if diff < -1.0 {
        diff + 2.0
    } else {
        diff
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_left_never_underflows() {
        let total = Duration::from_secs(2);
        assert_eq!(
            time_left(total, Duration::from_millis(500)),
            Some(Duration::from_millis(1500))
        );
        assert_eq!(time_left(total, total), None);
        // Past the end: nothing left, no panic.
        assert_eq!(time_left(total, Duration::from_secs(3)), None);
    }
}
