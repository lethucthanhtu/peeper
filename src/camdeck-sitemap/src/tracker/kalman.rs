//! One-axis constant-velocity Kalman filter (state: position and velocity).
//!
//! Image x and y are filtered independently; a person's walk is close enough to that to keep
//! the filter at a handful of lines. Units are normalised image units and seconds.

/// Measurement noise variance: the detector box foot jitters by about half a percent of the frame.
const MEAS_VAR: f32 = 0.005 * 0.005;
/// White-noise acceleration spectral density: people turn and stop.
const ACCEL_VAR: f32 = 0.01;
/// Initial velocity variance: nothing is known about the speed of a new track.
const INIT_VEL_VAR: f32 = 0.04;

/// Filter state of one axis: mean (`p`, `v`) and the three distinct covariance terms.
#[derive(Clone, Copy)]
pub(super) struct Axis {
    p: f32,
    v: f32,
    pp: f32,
    pv: f32,
    vv: f32,
}

impl Axis {
    /// A new filter at position `p` with unknown velocity.
    pub(super) fn new(p: f32) -> Self {
        Self {
            p,
            v: 0.0,
            pp: MEAS_VAR,
            pv: 0.0,
            vv: INIT_VEL_VAR,
        }
    }

    /// Advance the state by `dt` seconds (no-op for `dt <= 0`).
    pub(super) fn predict(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        self.p += self.v * dt;
        let (pp, pv, vv) = (self.pp, self.pv, self.vv);
        self.pp = pp + 2.0 * dt * pv + dt * dt * vv + ACCEL_VAR * dt.powi(3) / 3.0;
        self.pv = pv + dt * vv + ACCEL_VAR * dt * dt / 2.0;
        self.vv = vv + ACCEL_VAR * dt;
    }

    /// Fold in a position measurement `z`.
    pub(super) fn update(&mut self, z: f32) {
        let s = self.pp + MEAS_VAR;
        let (k0, k1) = (self.pp / s, self.pv / s);
        let y = z - self.p;
        self.p += k0 * y;
        self.v += k1 * y;
        let (pp, pv) = (self.pp, self.pv);
        self.pp = (1.0 - k0) * pp;
        self.pv = (1.0 - k0) * pv;
        self.vv -= k1 * pv;
    }

    /// Re-seed the filter at an observation with an observation-based velocity (OC-SORT style
    /// recovery after the track was lost, instead of trusting the drifted prediction).
    pub(super) fn reseed(&mut self, p: f32, v: f32) {
        *self = Self {
            p,
            v,
            pp: MEAS_VAR,
            pv: 0.0,
            vv: INIT_VEL_VAR / 4.0,
        };
    }

    /// Filtered position.
    pub(super) fn pos(&self) -> f32 {
        self.p
    }
}
