//! Per-camera multi-object tracker in normalised image space.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::RETENTION;
use crate::key::Class;

mod assoc;
mod kalman;
mod track;

use assoc::associate;
use track::Track;

/// Confidence at or above which a detection is "confident" (ByteTrack high-score set).
const HIGH_SCORE: f32 = 0.5;
/// Confidence below which a detection is ignored.
const LOW_SCORE: f32 = 0.1;
/// A confirmed track that has not been matched for this long ends.
pub const MAX_AGE: Duration = Duration::from_secs(3);
/// Matches needed before a track is confirmed and `Started` is emitted.
const CONFIRM_HITS: u32 = 2;
/// Upper bound on live tracks per tracker; new ones are ignored beyond it.
const MAX_TRACKS: usize = 64;
/// Association gate in object sizes (distance from prediction divided by the box size).
const GATE: f32 = 1.0;
/// Widest gate for a lost track.
const LOST_GATE_MAX: f32 = 3.0;

/// Identifier of one track. Unique process-wide, so ids from different cameras never collide.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct TrackId(u64);

impl TrackId {
    /// Allocate a fresh id. The tracker does this itself; it is public so consumers can build
    /// synthetic [`TrackEvent`]s in their own tests.
    pub fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        TrackId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// One detection in a frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Det {
    /// Box as `[x0, y0, x1, y1]`, normalised to the frame (0..1).
    pub rect: [f32; 4],
    /// Object class.
    pub class: Class,
    /// Detector confidence (0..1).
    pub score: f32,
}

/// How a track moved over its latest observations, in normalised image space.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TrackMotion {
    /// Last observed bottom-centre (foot) point.
    pub foot: [f32; 2],
    /// Mean velocity of the foot point over the last `over_s` seconds, units per second.
    pub velocity: [f32; 2],
    /// Seconds between the first and the last observation the velocity was measured from.
    pub over_s: f32,
}

/// Something worth telling the zone learner and the story engine about a track.
#[derive(Clone, PartialEq, Debug)]
pub enum TrackEvent {
    /// A track was confirmed.
    Started {
        /// The track.
        id: TrackId,
        /// Bottom-centre (foot) point where the track first appeared, normalised.
        at: [f32; 2],
        /// Object class.
        class: Class,
        /// This is a short-lived successor to an identity cut only by retention, not an arrival.
        retention_continuation: bool,
    },
    /// A confirmed track was not seen for the maximum age.
    Ended {
        /// The track.
        id: TrackId,
        /// Last observed bottom-centre (foot) point, normalised.
        at: [f32; 2],
        /// Direction of travel in image space, radians, `atan2(dy, dx)`.
        heading: f32,
        /// Speed of the foot point over the last observations, normalised image units per
        /// second; 0 when it is not known (fewer than two observations).
        speed: f32,
        /// Object class.
        class: Class,
    },
}

/// Multi-object tracker for one camera view.
///
/// Constant-velocity Kalman filter on each foot point, ByteTrack-style two-stage association
/// (confident detections first, then weak ones for the tracks still unmatched) and an OC-SORT
/// style third stage that re-associates lost tracks from their last observation and velocity.
/// Tracks are kept in RAM only and wiped after [`RETENTION`].
pub struct Tracker {
    tracks: Vec<Track>,
    assignments: Vec<(usize, TrackId)>,
    continuations: Vec<Continuation>,
}

/// The last point of a track forgotten only for the retention contract.
struct Continuation {
    at: [f32; 2],
    class: Class,
    expires: Instant,
}

impl Tracker {
    /// An empty tracker.
    pub fn new() -> Self {
        Self {
            tracks: Vec::new(),
            assignments: Vec::new(),
            continuations: Vec::new(),
        }
    }

    /// Feed one frame of detections taken at `t`. Call it also with no detections so that lost
    /// tracks can end. Returns the track events this frame caused.
    pub fn update(&mut self, dets: &[Det], t: Instant) -> Vec<TrackEvent> {
        self.assignments.clear();
        self.expire(t);
        let mut events = Vec::new();
        for tr in &mut self.tracks {
            tr.predict(t);
        }
        let mut det_free: Vec<bool> = dets.iter().map(valid).collect();
        let mut matched = vec![false; self.tracks.len()];

        let active: Vec<usize> = (0..self.tracks.len())
            .filter(|&i| self.tracks[i].misses == 0)
            .collect();
        let lost: Vec<usize> = (0..self.tracks.len())
            .filter(|&i| self.tracks[i].misses > 0)
            .collect();
        let pick = |free: &[bool], keep: &dyn Fn(f32) -> bool| -> Vec<usize> {
            (0..dets.len())
                .filter(|&i| free[i] && keep(dets[i].score))
                .collect()
        };

        // Stage 1: confident detections against the tracks matched last frame.
        let high = pick(&det_free, &|s| s >= HIGH_SCORE);
        let m1 = associate(&self.tracks, &active, dets, &high, |tr| tr.pos(), |_| GATE);
        self.apply(&m1, dets, t, false, &mut matched, &mut det_free);

        // Stage 2: weak detections against the active tracks still unmatched.
        let rest: Vec<usize> = active.iter().copied().filter(|&i| !matched[i]).collect();
        let low = pick(&det_free, &|s| (LOW_SCORE..HIGH_SCORE).contains(&s));
        let m2 = associate(&self.tracks, &rest, dets, &low, |tr| tr.pos(), |_| GATE);
        self.apply(&m2, dets, t, false, &mut matched, &mut det_free);

        // Stage 3: lost tracks against the confident detections left over, from the last
        // observation and its velocity, with a gate that widens the longer the track was lost.
        let high = pick(&det_free, &|s| s >= HIGH_SCORE);
        let m3 = associate(
            &self.tracks,
            &lost,
            dets,
            &high,
            |tr| tr.lost_prediction(t),
            |tr| (GATE + tr.gap(t)).min(LOST_GATE_MAX),
        );
        self.apply(&m3, dets, t, true, &mut matched, &mut det_free);

        for (i, tr) in self.tracks.iter_mut().enumerate() {
            if !matched[i] {
                tr.misses += 1;
            } else if !tr.confirmed && tr.hits >= CONFIRM_HITS {
                tr.confirmed = true;
                events.push(TrackEvent::Started {
                    id: tr.id,
                    at: tr.start,
                    class: tr.class,
                    retention_continuation: tr.retention_continuation,
                });
            }
        }
        self.tracks.retain(|tr| {
            if tr.misses == 0 {
                return true;
            }
            if !tr.confirmed {
                return false; // a ghost seen once never reaches the zone learner
            }
            if t.saturating_duration_since(tr.last_obs) <= MAX_AGE {
                return true;
            }
            events.push(TrackEvent::Ended {
                id: tr.id,
                at: tr.last_foot(),
                heading: tr.heading(),
                speed: tr.speed(),
                class: tr.class,
            });
            false
        });

        // Unmatched confident detections start new tracks.
        for (di, d) in dets.iter().enumerate() {
            if det_free[di] && d.score >= HIGH_SCORE && self.tracks.len() < MAX_TRACKS {
                let tr = Track::new(d, t, self.take_continuation(d, t));
                self.assignments.push((di, tr.id));
                self.tracks.push(tr);
            }
        }
        events
    }

    /// Forget tracks at their birth or last-observation retention boundary, whichever comes
    /// first. Retention is not evidence that a person left the view, so this emits no `Ended`.
    pub fn expire(&mut self, t: Instant) {
        self.continuations.retain(|marker| marker.expires > t);
        let mut live = Vec::with_capacity(self.tracks.len());
        for track in self.tracks.drain(..) {
            let retained = t.saturating_duration_since(track.born) < RETENTION
                && t.saturating_duration_since(track.last_obs) < RETENTION;
            if retained {
                live.push(track);
            } else if track.confirmed && t.saturating_duration_since(track.last_obs) < MAX_AGE {
                self.continuations.push(Continuation {
                    at: track.last_foot(),
                    class: track.class,
                    expires: t + MAX_AGE,
                });
            }
        }
        self.tracks = live;
        self.assignments.clear();
    }

    fn take_continuation(&mut self, det: &Det, t: Instant) -> bool {
        let at = track::foot(det.rect);
        let scale = (det.rect[2] - det.rect[0])
            .max(det.rect[3] - det.rect[1])
            .max(0.05);
        let marker = self.continuations.iter().position(|marker| {
            marker.class == det.class
                && marker.expires > t
                && (marker.at[0] - at[0]).hypot(marker.at[1] - at[1]) <= GATE * scale
        });
        marker.is_some_and(|index| {
            self.continuations.remove(index);
            true
        })
    }

    /// Delay until the next track reaches its retention boundary.
    pub fn next_expiry(&self, now: Instant) -> Option<Duration> {
        self.tracks
            .iter()
            .map(|track| {
                RETENTION
                    .saturating_sub(now.saturating_duration_since(track.born))
                    .min(RETENTION.saturating_sub(now.saturating_duration_since(track.last_obs)))
            })
            .filter(|remaining| !remaining.is_zero())
            .min()
    }

    /// Apply matches: update the tracks and remember the detection-to-track assignments.
    fn apply(
        &mut self,
        pairs: &[(usize, usize)],
        dets: &[Det],
        t: Instant,
        recovered: bool,
        matched: &mut [bool],
        det_free: &mut [bool],
    ) {
        for &(ti, di) in pairs {
            self.tracks[ti].observe(&dets[di], t, recovered);
            self.assignments.push((di, self.tracks[ti].id));
            matched[ti] = true;
            det_free[di] = false;
        }
    }

    /// Detection index to track id from the last [`Tracker::update`], so the caller can attach
    /// appearance to the right track.
    pub fn assignments(&self) -> &[(usize, TrackId)] {
        &self.assignments
    }

    /// How track `id` is moving. `None` when it is not live, missed the last frame or has no
    /// time between its observations (a new track).
    pub fn motion(&self, id: TrackId) -> Option<TrackMotion> {
        self.tracks.iter().find(|tr| tr.id == id)?.motion()
    }

    /// Class of live track `id`.
    pub fn class(&self, id: TrackId) -> Option<Class> {
        self.tracks.iter().find(|tr| tr.id == id).map(|tr| tr.class)
    }

    /// Ids of the live tracks.
    pub fn ids(&self) -> impl Iterator<Item = TrackId> + '_ {
        self.tracks.iter().map(|tr| tr.id)
    }

    /// Number of live tracks.
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether there are no live tracks.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
}

/// Normalised coordinates may overshoot the frame a little (boxes clipped by the edge), not more.
const COORD_RANGE: std::ops::RangeInclusive<f32> = -0.5..=1.5;

/// Whether a detection has a usable box: finite, near the frame and with positive area.
fn valid(d: &Det) -> bool {
    d.rect.iter().all(|v| COORD_RANGE.contains(v)) && d.rect[2] > d.rect[0] && d.rect[3] > d.rect[1]
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
