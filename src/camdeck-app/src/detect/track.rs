//! Turns per-frame detections into boxes that stay on screen briefly and fade out.
//!
//! Detection runs at a few frames per second, so a box would flicker if it were drawn only for
//! the frame it came from. A track keeps its box for [`HOLD`] seconds after it was last seen,
//! then fades over [`FADE`] seconds. A new detection of the same class that overlaps a track by
//! at least [`MATCH_IOU`] updates that track instead of starting a new one.

use super::{Class, Detection};

/// Seconds a box stays fully visible after its last detection.
pub const HOLD: f64 = 1.5;
/// Seconds the box then takes to fade out.
pub const FADE: f64 = 1.0;
/// Overlap needed to treat a detection as the same object.
pub const MATCH_IOU: f32 = 0.3;

/// Opacity of a box last seen `age` seconds ago.
pub fn alpha(age: f64) -> f32 {
    if age <= HOLD {
        1.0
    } else if age < HOLD + FADE {
        (1.0 - (age - HOLD) / FADE) as f32
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub det: Detection,
    /// Clock time (seconds) of the last matching detection.
    pub last_seen: f64,
}

/// The fading boxes of one camera.
#[derive(Clone, Debug, Default)]
pub struct Tracks {
    tracks: Vec<Track>,
}

impl Tracks {
    /// Merges one frame's detections at clock time `now`. Returns the classes of tracks that
    /// started with this frame (for notifications).
    pub fn update(&mut self, dets: &[Detection], now: f64) -> Vec<Class> {
        self.prune(now);
        let mut taken = vec![false; self.tracks.len()];
        let mut started = Vec::new();
        let mut order: Vec<&Detection> = dets.iter().collect();
        order.sort_by(|a, b| b.score.total_cmp(&a.score));
        for d in order {
            let best = self
                .tracks
                .iter()
                .enumerate()
                .filter(|(i, t)| !taken[*i] && t.det.class == d.class)
                .map(|(i, t)| (i, t.det.rect.iou(&d.rect)))
                .filter(|&(_, iou)| iou >= MATCH_IOU)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            match best {
                Some((i, _)) => {
                    taken[i] = true;
                    self.tracks[i] = Track {
                        det: *d,
                        last_seen: now,
                    };
                }
                None => {
                    started.push(d.class);
                    self.tracks.push(Track {
                        det: *d,
                        last_seen: now,
                    });
                    taken.push(true);
                }
            }
        }
        started
    }

    /// Drops tracks that have fully faded.
    pub fn prune(&mut self, now: f64) {
        self.tracks.retain(|t| alpha(now - t.last_seen) > 0.0);
    }

    /// Visible boxes with their opacity.
    pub fn visible(&self, now: f64) -> impl Iterator<Item = (&Detection, f32)> {
        self.tracks
            .iter()
            .map(move |t| (&t.det, alpha(now - t.last_seen)))
            .filter(|(_, a)| *a > 0.0)
    }

    /// Opacity of the strongest visible box, 0 when nothing is shown.
    pub fn strength(&self, now: f64) -> f32 {
        self.visible(now).map(|(_, a)| a).fold(0.0, f32::max)
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::NormRect;

    fn det(x: f32, class: Class) -> Detection {
        Detection {
            rect: NormRect::new(x, 0.1, x + 0.2, 0.3),
            class,
            score: 0.8,
        }
    }

    #[test]
    fn boxes_hold_then_fade_out_linearly() {
        assert_eq!(alpha(0.0), 1.0);
        assert_eq!(alpha(HOLD), 1.0);
        assert!((alpha(HOLD + FADE / 2.0) - 0.5).abs() < 1e-6);
        assert_eq!(alpha(HOLD + FADE), 0.0);
        assert_eq!(alpha(100.0), 0.0);
    }

    #[test]
    fn overlapping_detections_of_one_class_update_the_same_track() {
        let mut t = Tracks::default();
        assert_eq!(
            t.update(&[det(0.1, Class::Person)], 0.0),
            vec![Class::Person]
        );
        // Moved a little: same object, nothing new.
        assert!(t.update(&[det(0.12, Class::Person)], 0.5).is_empty());
        assert_eq!(t.visible(0.5).count(), 1);
        assert_eq!(t.visible(0.5).next().map(|(d, _)| d.rect.x0), Some(0.12));
        // Same place, other class: a new track.
        assert_eq!(
            t.update(&[det(0.12, Class::Animal)], 0.6),
            vec![Class::Animal]
        );
        // Far away: a new track.
        assert_eq!(
            t.update(&[det(0.7, Class::Person)], 0.7),
            vec![Class::Person]
        );
        assert_eq!(t.visible(0.7).count(), 3);
    }

    #[test]
    fn one_detection_cannot_feed_two_tracks_and_two_cannot_share_one() {
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0);
        // Two people side by side where there was one: one matches, one starts.
        let started = t.update(&[det(0.1, Class::Person), det(0.15, Class::Person)], 0.2);
        assert_eq!(started, vec![Class::Person]);
        assert_eq!(t.visible(0.2).count(), 2);
    }

    #[test]
    fn faded_tracks_are_pruned_and_strength_follows_the_freshest_box() {
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0);
        t.update(&[det(0.6, Class::Vehicle)], 2.0);
        // At 2.0 the person is fading (age 2.0), the vehicle is fresh.
        assert_eq!(t.strength(2.0), 1.0);
        let person = t
            .visible(2.0)
            .find(|(d, _)| d.class == Class::Person)
            .map(|(_, a)| a);
        assert!((person.unwrap_or(0.0) - 0.5).abs() < 1e-6);
        t.prune(2.6);
        assert_eq!(t.visible(2.6).count(), 1);
        t.prune(10.0);
        assert!(t.is_empty());
        assert_eq!(t.strength(10.0), 0.0);
    }
}
