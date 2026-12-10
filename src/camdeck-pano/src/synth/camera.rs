//! [`FakePtzCamera`]: an open-loop PTZ camera over a synthetic panorama.
//!
//! Like the real EZVIZ and Imou cameras it has no position read-back: the only way to move it is
//! a velocity held for a time. Its true speed differs from the commanded one by a configurable
//! error and jitter, so a stitcher that trusted the commands would drift. Time is simulated:
//! the test calls [`FakePtzCamera::advance`] and nothing reads a clock.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use camdeck_core::caps::PtzCaps;
use camdeck_core::error::Error;
use camdeck_core::ids::PresetId;
use camdeck_core::traits::{BoxFuture, Preset, Ptz, PtzVelocity};
use image::RgbImage;

use super::{Panorama, ViewOptions, render_view};
use crate::geom::{FrameGeometry, Pose, frame_to_angles};

/// How the fake camera behaves.
#[derive(Clone, Debug)]
pub struct FakePtzConfig {
    /// Picture size and field of view of every frame it serves.
    pub geometry: FrameGeometry,
    /// Degrees per second at full velocity (`1.0`) on both axes.
    pub deg_per_sec: f64,
    /// Constant relative speed error, for example `0.12` for 12% too fast.
    pub speed_error: f64,
    /// Random relative speed error per move, uniform in `+-jitter`.
    pub jitter: f64,
    /// Mechanical pitch limits in degrees (the camera stops there).
    pub pitch_limits: (f64, f64),
    /// Mechanical yaw limits, or `None` for a camera that turns all the way round.
    pub yaw_limits: Option<(f64, f64)>,
    /// Presets: name and the direction each one stores.
    pub presets: Vec<(String, Pose)>,
    pub caps: PtzCaps,
    /// Seed of the jitter.
    pub seed: u64,
    /// Imperfections added to every served frame.
    pub view: ViewOptions,
}

impl FakePtzConfig {
    /// A 640 x 360, 60 degree camera that moves 30 deg/s with continuous moves only.
    pub fn basic() -> Self {
        Self {
            geometry: FrameGeometry::from_hfov(640, 360, 60.0),
            deg_per_sec: 30.0,
            speed_error: 0.0,
            jitter: 0.0,
            pitch_limits: (-45.0, 45.0),
            yaw_limits: None,
            presets: Vec::new(),
            caps: PtzCaps {
                continuous: true,
                ..PtzCaps::default()
            },
            seed: 1,
            view: ViewOptions::default(),
        }
    }
}

/// What the camera was asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum FakeCommand {
    Move(PtzVelocity, Duration),
    Stop,
    GotoPreset(String),
    Point(f32, f32),
}

/// A command with the simulated time it arrived at.
#[derive(Clone, Debug, PartialEq)]
pub struct LoggedCommand {
    pub at: Duration,
    pub command: FakeCommand,
}

struct Motion {
    velocity: PtzVelocity,
    remaining: Duration,
    gain: f64,
}

struct State {
    aim: Pose,
    now: Duration,
    motion: Option<Motion>,
    log: Vec<LoggedCommand>,
    rng: fastrand::Rng,
}

/// The fake camera. Clone it to share one camera between the test and the code under test.
#[derive(Clone)]
pub struct FakePtzCamera {
    pano: Arc<Panorama>,
    config: Arc<FakePtzConfig>,
    state: Arc<Mutex<State>>,
}

impl FakePtzCamera {
    /// A camera looking at yaw 0, pitch 0 of `pano`.
    pub fn new(pano: Arc<Panorama>, config: FakePtzConfig) -> Self {
        let state = State {
            aim: Pose::new(0.0, 0.0),
            now: Duration::ZERO,
            motion: None,
            log: Vec::new(),
            rng: fastrand::Rng::with_seed(config.seed),
        };
        Self {
            pano,
            config: Arc::new(config),
            state: Arc::new(Mutex::new(state)),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the camera really points. Tests compare solved poses against this; the code under
    /// test never sees it.
    pub fn true_pose(&self) -> Pose {
        self.state().aim
    }

    /// The simulated time.
    pub fn now(&self) -> Duration {
        self.state().now
    }

    /// Every command received, in order.
    pub fn log(&self) -> Vec<LoggedCommand> {
        self.state().log.clone()
    }

    /// Lets simulated time pass. A running move continues, up to its timeout.
    pub fn advance(&self, dt: Duration) {
        let mut s = self.state();
        s.now += dt;
        let Some(motion) = s.motion.as_mut() else {
            return;
        };
        let moving = dt.min(motion.remaining);
        motion.remaining -= moving;
        let secs = moving.as_secs_f64() * self.config.deg_per_sec * motion.gain;
        let (dyaw, dpitch) = (
            f64::from(motion.velocity.pan) * secs,
            f64::from(motion.velocity.tilt) * secs,
        );
        let done = motion.remaining.is_zero();
        let c = &self.config;
        s.aim.yaw = match c.yaw_limits {
            Some((lo, hi)) => (s.aim.yaw + dyaw).clamp(lo, hi),
            None => crate::geom::equirect::wrap_deg(s.aim.yaw + dyaw),
        };
        s.aim.pitch = (s.aim.pitch + dpitch).clamp(c.pitch_limits.0, c.pitch_limits.1);
        if done {
            s.motion = None;
        }
    }

    /// Sends a continuous move, waits `hold` of simulated time and stops: one open-loop pulse.
    pub fn pulse(&self, v: PtzVelocity, hold: Duration) {
        self.start_move(v, hold + Duration::from_secs(5));
        self.advance(hold);
        self.stop_move();
    }

    /// The picture the camera sees now.
    pub fn frame(&self) -> RgbImage {
        let (aim, seed) = {
            let mut s = self.state();
            (s.aim, s.rng.u64(..))
        };
        let view = ViewOptions {
            seed: self.config.view.seed ^ seed,
            ..self.config.view
        };
        render_view(&self.pano, &aim, &self.config.geometry, &view)
    }

    fn start_move(&self, v: PtzVelocity, timeout: Duration) {
        let mut s = self.state();
        let at = s.now;
        s.log.push(LoggedCommand {
            at,
            command: FakeCommand::Move(v, timeout),
        });
        let jitter = if self.config.jitter > 0.0 {
            (s.rng.f64() * 2.0 - 1.0) * self.config.jitter
        } else {
            0.0
        };
        s.motion = Some(Motion {
            velocity: v,
            remaining: timeout,
            gain: 1.0 + self.config.speed_error + jitter,
        });
    }

    fn stop_move(&self) {
        let mut s = self.state();
        let at = s.now;
        s.log.push(LoggedCommand {
            at,
            command: FakeCommand::Stop,
        });
        s.motion = None;
    }

    fn unsupported() -> Error {
        Error::NotSupported {
            capability: camdeck_core::caps::CapabilityKind::Ptz,
        }
    }
}

impl Ptz for FakePtzCamera {
    fn continuous_move(
        &self,
        v: PtzVelocity,
        timeout: Duration,
    ) -> BoxFuture<'_, Result<(), Error>> {
        self.start_move(v, timeout);
        Box::pin(async { Ok(()) })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
        self.stop_move();
        Box::pin(async { Ok(()) })
    }

    fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
        let result = if self.config.caps.presets {
            Ok(self
                .config
                .presets
                .iter()
                .enumerate()
                .map(|(i, (name, _))| Preset {
                    id: PresetId::new((i + 1).to_string()),
                    name: name.clone(),
                    position: None,
                })
                .collect())
        } else {
            Err(Self::unsupported())
        };
        Box::pin(async { result })
    }

    fn goto_preset<'a>(&'a self, id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
        let found = id
            .as_str()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| self.config.presets.get(i));
        let result = match found {
            Some((name, pose)) if self.config.caps.presets => {
                let mut s = self.state();
                let at = s.now;
                s.log.push(LoggedCommand {
                    at,
                    command: FakeCommand::GotoPreset(name.clone()),
                });
                s.aim = *pose;
                Ok(())
            }
            _ => Err(Self::unsupported()),
        };
        Box::pin(async { result })
    }

    fn point(&self, x: f32, y: f32) -> BoxFuture<'_, Result<(), Error>> {
        let result = if self.config.caps.tap_to_point {
            let mut s = self.state();
            let at = s.now;
            s.log.push(LoggedCommand {
                at,
                command: FakeCommand::Point(x, y),
            });
            let (yaw, pitch) =
                frame_to_angles(&self.config.geometry, &s.aim, f64::from(x), f64::from(y));
            s.aim = Pose::new(
                yaw,
                pitch.clamp(self.config.pitch_limits.0, self.config.pitch_limits.1),
            );
            Ok(())
        } else {
            Err(Self::unsupported())
        };
        Box::pin(async { result })
    }
}

#[cfg(test)]
mod tests;
