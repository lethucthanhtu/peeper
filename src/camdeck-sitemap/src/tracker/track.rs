//! State of one live track.

use std::collections::VecDeque;
use std::time::Instant;

use super::kalman::Axis;
use super::{Det, TrackId, TrackMotion};
use crate::key::Class;

/// Observations kept for the observation-based velocity and the heading.
const RECENT: usize = 5;
/// Smallest object size (normalised) used to scale association gates.
const MIN_SCALE: f32 = 0.05;

/// Bottom-centre (foot) point of a normalised box.
pub(super) fn foot(rect: [f32; 4]) -> [f32; 2] {
    [(rect[0] + rect[2]) / 2.0, rect[3]]
}

/// One live track: a Kalman filter on the foot point plus bookkeeping.
pub(super) struct Track {
    pub(super) id: TrackId,
    pub(super) class: Class,
    /// Time this identity first appeared. A continuously observed person still expires after
    /// the in-memory retention window.
    pub(super) born: Instant,
    x: Axis,
    y: Axis,
    w: f32,
    h: f32,
    /// Time the filter state refers to.
    clock: Instant,
    pub(super) last_obs: Instant,
    pub(super) hits: u32,
    /// Frames since the last match (0 = matched in the last frame).
    pub(super) misses: u32,
    pub(super) start: [f32; 2],
    pub(super) retention_continuation: bool,
    pub(super) confirmed: bool,
    recent: VecDeque<(Instant, [f32; 2])>,
}

impl Track {
    pub(super) fn new(det: &Det, t: Instant, retention_continuation: bool) -> Self {
        let f = foot(det.rect);
        let mut recent = VecDeque::with_capacity(RECENT);
        recent.push_back((t, f));
        Self {
            id: TrackId::fresh(),
            class: det.class,
            born: t,
            x: Axis::new(f[0]),
            y: Axis::new(f[1]),
            w: det.rect[2] - det.rect[0],
            h: det.rect[3] - det.rect[1],
            clock: t,
            last_obs: t,
            hits: 1,
            misses: 0,
            start: f,
            retention_continuation,
            confirmed: false,
            recent,
        }
    }

    /// Advance the filter to `t`.
    pub(super) fn predict(&mut self, t: Instant) {
        let dt = t.saturating_duration_since(self.clock).as_secs_f32();
        self.x.predict(dt);
        self.y.predict(dt);
        self.clock = self.clock.max(t);
    }

    /// Filter position (valid after [`Track::predict`]).
    pub(super) fn pos(&self) -> [f32; 2] {
        [self.x.pos(), self.y.pos()]
    }

    /// Object size used to normalise distances: the longer box side.
    pub(super) fn scale(&self) -> f32 {
        self.h.max(self.w).max(MIN_SCALE)
    }

    /// Last observed foot point.
    pub(super) fn last_foot(&self) -> [f32; 2] {
        self.recent.back().map_or(self.start, |(_, f)| *f)
    }

    /// Velocity from the recent observations; `None` with fewer than two or no time between.
    fn obs_velocity(&self) -> Option<[f32; 2]> {
        self.velocity_over(self.obs_span()?)
    }

    /// Mean velocity of the recent observations, which span `over_s` seconds.
    fn velocity_over(&self, over_s: f32) -> Option<[f32; 2]> {
        let (_, f0) = *self.recent.front()?;
        let (_, f1) = *self.recent.back()?;
        Some([(f1[0] - f0[0]) / over_s, (f1[1] - f0[1]) / over_s])
    }

    /// Seconds between the first and the last recent observation; `None` with fewer than two or no
    /// time between.
    fn obs_span(&self) -> Option<f32> {
        let (t0, _) = *self.recent.front()?;
        let (t1, _) = *self.recent.back()?;
        let dt = t1.saturating_duration_since(t0).as_secs_f32();
        (dt > 0.0).then_some(dt)
    }

    /// The motion of a track matched in the last frame; a new track has no time between its
    /// observations yet.
    pub(super) fn motion(&self) -> Option<TrackMotion> {
        (self.misses == 0).then_some(())?;
        let over_s = self.obs_span()?;
        Some(TrackMotion {
            foot: self.last_foot(),
            velocity: self.velocity_over(over_s)?,
            over_s,
        })
    }

    /// Speed of the foot point from the recent observations, normalised units per second; 0 when
    /// unknown.
    pub(super) fn speed(&self) -> f32 {
        self.obs_velocity().map_or(0.0, |v| v[0].hypot(v[1]))
    }

    /// Where a lost track should be at `t`: last observation plus observation-based velocity.
    pub(super) fn lost_prediction(&self, t: Instant) -> [f32; 2] {
        let f = self.last_foot();
        let dt = t.saturating_duration_since(self.last_obs).as_secs_f32();
        let v = self.obs_velocity().unwrap_or([0.0, 0.0]);
        [f[0] + v[0] * dt, f[1] + v[1] * dt]
    }

    /// Seconds since the last matched detection.
    pub(super) fn gap(&self, t: Instant) -> f32 {
        t.saturating_duration_since(self.last_obs).as_secs_f32()
    }

    /// Match a detection. `recovered` re-seeds the filter from the observations (lost track).
    pub(super) fn observe(&mut self, det: &Det, t: Instant, recovered: bool) {
        let f = foot(det.rect);
        if recovered {
            let dt = t.saturating_duration_since(self.last_obs).as_secs_f32();
            let last = self.last_foot();
            let v = if dt > 0.0 {
                [(f[0] - last[0]) / dt, (f[1] - last[1]) / dt]
            } else {
                [0.0, 0.0]
            };
            self.x.reseed(f[0], v[0]);
            self.y.reseed(f[1], v[1]);
        } else {
            self.x.update(f[0]);
            self.y.update(f[1]);
        }
        self.w = 0.5 * self.w + 0.5 * (det.rect[2] - det.rect[0]);
        self.h = 0.5 * self.h + 0.5 * (det.rect[3] - det.rect[1]);
        self.hits += 1;
        self.misses = 0;
        self.last_obs = t;
        if self.recent.len() == RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back((t, f));
    }

    /// Direction of travel over the recent observations, radians in image space.
    pub(super) fn heading(&self) -> f32 {
        match (self.recent.front(), self.recent.back()) {
            (Some((_, a)), Some((_, b))) => (b[1] - a[1]).atan2(b[0] - a[0]),
            _ => 0.0,
        }
    }
}
