//! Turns per-frame detections into boxes that follow moving objects and fade out quickly.
//!
//! Detection runs at a few frames per second, so a box drawn only for the frame it came from
//! would flicker, and one that jumped from result to result would look choppy. A track keeps its
//! box for [`hold_for`] seconds after it was last seen, then fades over [`FADE`] seconds. When a
//! new detection of the same class belongs to a track ([`affinity`]: overlapping, or its centre
//! close by) the track's shown rectangle eases to the new one over [`ease_for`] seconds, one
//! sample interval, so the box glides instead of jumping. Everything here is a pure function of
//! the clock times passed in; nothing reads the wall clock.

use super::{Class, Detection, NormRect};

/// Seconds the box takes to fade out after its hold.
pub const FADE: f64 = 0.3;
/// Overlap needed to treat a detection as the same object.
pub const MATCH_IOU: f32 = 0.3;
/// A moved object still counts as the same one when the centres are within this share of the
/// larger box diagonal.
pub const MATCH_CENTRE: f32 = 0.5;

/// Seconds a box stays fully visible after its last detection: about three sample intervals, so
/// one or two missed frames do not make it blink, but short enough that a ghost leaves quickly.
pub fn hold_for(interval: f64) -> f64 {
    (3.0 * interval).clamp(0.4, 1.5)
}

/// Seconds the shown rectangle takes to reach a new detection: one sample interval, so it arrives
/// as the next result is due.
pub fn ease_for(interval: f64) -> f64 {
    interval.clamp(0.08, 0.3)
}

/// Opacity of a box last seen `age` seconds ago, held for `hold` seconds.
pub fn alpha(age: f64, hold: f64) -> f32 {
    if age <= hold {
        1.0
    } else if age < hold + FADE {
        (1.0 - (age - hold) / FADE) as f32
    } else {
        0.0
    }
}

/// How well a detection fits a track's last rectangle, or `None` when it does not. Overlapping
/// by [`MATCH_IOU`] always wins over a centre-only match; among centre matches the closer
/// one wins.
pub fn affinity(track: &NormRect, det: &NormRect) -> Option<f32> {
    let iou = track.iou(det);
    if iou >= MATCH_IOU {
        return Some(1.0 + iou);
    }
    let (tx, ty) = centre(track);
    let (dx, dy) = centre(det);
    let dist = (tx - dx).hypot(ty - dy);
    let limit = MATCH_CENTRE * diagonal(track).max(diagonal(det));
    (limit > 0.0 && dist <= limit).then(|| 1.0 - dist / limit)
}

fn centre(r: &NormRect) -> (f32, f32) {
    ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
}

fn diagonal(r: &NormRect) -> f32 {
    (r.x1 - r.x0).hypot(r.y1 - r.y0)
}

fn lerp(a: &NormRect, b: &NormRect, t: f32) -> NormRect {
    let m = |a: f32, b: f32| a + (b - a) * t;
    NormRect {
        x0: m(a.x0, b.x0),
        y0: m(a.y0, b.y0),
        x1: m(a.x1, b.x1),
        y1: m(a.y1, b.y1),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    /// The latest detection: where the box is heading.
    pub det: Detection,
    /// Clock time (seconds) of the last matching detection.
    pub last_seen: f64,
    /// Where the shown rectangle was when that detection arrived.
    from: NormRect,
    /// Seconds the shown rectangle takes to go from `from` to `det.rect`.
    ease: f64,
    /// Seconds the box stays fully visible after `last_seen`.
    hold: f64,
}

impl Track {
    fn new(det: Detection, now: f64, interval: f64) -> Self {
        Track {
            det,
            last_seen: now,
            from: det.rect,
            ease: ease_for(interval),
            hold: hold_for(interval),
        }
    }

    /// The rectangle to draw at `now`: a straight line from `from` to the latest detection over
    /// `ease` seconds, then the detection itself.
    fn shown(&self, now: f64) -> NormRect {
        let t = ((now - self.last_seen) / self.ease).clamp(0.0, 1.0) as f32;
        lerp(&self.from, &self.det.rect, t)
    }

    fn alpha(&self, now: f64) -> f32 {
        alpha(now - self.last_seen, self.hold)
    }

    /// Whether the box is still gliding to a new place or fading, so the picture changes from
    /// one frame to the next.
    fn moving(&self, now: f64) -> bool {
        let age = now - self.last_seen;
        let alpha = self.alpha(now);
        let gliding = age < self.ease && self.from != self.det.rect;
        alpha > 0.0 && (gliding || alpha < 1.0)
    }
}

/// The boxes of one camera.
#[derive(Clone, Debug, Default)]
pub struct Tracks {
    tracks: Vec<Track>,
}

impl Tracks {
    /// Merges one frame's detections at clock time `now`. `interval` is the expected seconds
    /// between analysed frames of this camera; it sets how long boxes are held and how fast they
    /// glide. Returns the classes of tracks that started with this frame (for notifications); an
    /// object that merely moved is not a new one.
    pub fn update(&mut self, dets: &[Detection], now: f64, interval: f64) -> Vec<Class> {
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
                .filter_map(|(i, t)| affinity(&t.det.rect, &d.rect).map(|a| (i, a)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            match best {
                Some((i, _)) => {
                    taken[i] = true;
                    let t = &mut self.tracks[i];
                    // Glide on from wherever the box is drawn right now, so a new result in the
                    // middle of a glide does not make it jump.
                    let from = t.shown(now);
                    *t = Track {
                        from,
                        ..Track::new(*d, now, interval)
                    };
                }
                None => {
                    started.push(d.class);
                    self.tracks.push(Track::new(*d, now, interval));
                    taken.push(true);
                }
            }
        }
        started
    }

    /// Drops tracks that have fully faded.
    pub fn prune(&mut self, now: f64) {
        self.tracks.retain(|t| t.alpha(now) > 0.0);
    }

    /// Visible boxes at `now`, each with the rectangle it is drawn at (gliding towards the latest
    /// detection) and its opacity.
    pub fn visible(&self, now: f64) -> impl Iterator<Item = (Detection, f32)> {
        self.tracks
            .iter()
            .map(move |t| {
                let det = Detection {
                    rect: t.shown(now),
                    ..t.det
                };
                (det, t.alpha(now))
            })
            .filter(|(_, a)| *a > 0.0)
    }

    /// Opacity of the strongest visible box, 0 when nothing is shown.
    pub fn strength(&self, now: f64) -> f32 {
        self.visible(now).map(|(_, a)| a).fold(0.0, f32::max)
    }

    /// Whether any box is gliding or fading at `now`: the screen must be redrawn every frame
    /// while that lasts, and need not be when every box sits still.
    pub fn moving(&self, now: f64) -> bool {
        self.tracks.iter().any(|t| t.moving(now))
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

    /// 2 fps: the old behaviour, a hold of 1.5 s.
    const SLOW: f64 = 0.5;
    /// 5 fps, the default speed.
    const MID: f64 = 0.2;

    fn det(x: f32, class: Class) -> Detection {
        Detection {
            rect: NormRect::new(x, 0.1, x + 0.2, 0.3),
            class,
            score: 0.8,
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn x0_of(t: &Tracks, now: f64) -> f32 {
        t.visible(now)
            .next()
            .map(|(d, _)| d.rect.x0)
            .unwrap_or(f32::NAN)
    }

    #[test]
    fn boxes_hold_then_fade_out_linearly() {
        assert_eq!(alpha(0.0, 1.5), 1.0);
        assert_eq!(alpha(1.5, 1.5), 1.0);
        assert!((alpha(1.5 + FADE / 2.0, 1.5) - 0.5).abs() < 1e-6);
        assert_eq!(alpha(1.5 + FADE, 1.5), 0.0);
        assert_eq!(alpha(100.0, 1.5), 0.0);
    }

    #[test]
    fn hold_and_glide_scale_with_the_sample_interval_within_their_limits() {
        // 2 fps and slower hold the longest; 1 fps does not hold longer than 1.5 s.
        assert!(near(hold_for(1.0) as f32, 1.5));
        assert!(near(hold_for(0.5) as f32, 1.5));
        // 5 fps: three intervals.
        assert!(near(hold_for(0.2) as f32, 0.6));
        // Real-time (10 fps) and faster hold at least 0.4 s.
        assert!(near(hold_for(0.1) as f32, 0.4));
        assert!(near(hold_for(0.05) as f32, 0.4));
        // A faster speed always gives the same or a shorter hold.
        let holds: Vec<f64> = [0.5, 0.33, 0.2, 0.1].iter().map(|i| hold_for(*i)).collect();
        assert!(holds.windows(2).all(|w| w[0] >= w[1]), "{holds:?}");
        // The glide is one interval, kept between 80 and 300 ms.
        assert!(near(ease_for(1.0) as f32, 0.3));
        assert!(near(ease_for(0.2) as f32, 0.2));
        assert!(near(ease_for(0.05) as f32, 0.08));
        // A box at real-time speed is gone within hold + fade, well under a second.
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0, 0.1);
        assert_eq!(t.visible(0.4).count(), 1);
        assert_eq!(t.visible(0.4 + FADE + 0.01).count(), 0);
        // At 2 fps the same box lives 1.5 + 0.3 s.
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0, SLOW);
        assert_eq!(t.visible(1.5).count(), 1);
        assert_eq!(t.visible(1.5 + FADE + 0.01).count(), 0);
    }

    #[test]
    fn overlapping_detections_of_one_class_update_the_same_track() {
        let mut t = Tracks::default();
        assert_eq!(
            t.update(&[det(0.1, Class::Person)], 0.0, SLOW),
            vec![Class::Person]
        );
        // Moved a little: same object, nothing new. Well after the glide, it sits there.
        assert!(t.update(&[det(0.12, Class::Person)], 0.5, SLOW).is_empty());
        assert_eq!(t.visible(1.0).count(), 1);
        assert!(near(x0_of(&t, 1.0), 0.12));
        // Same place, other class: a new track.
        assert_eq!(
            t.update(&[det(0.12, Class::Animal)], 0.6, SLOW),
            vec![Class::Animal]
        );
        // Far away: a new track.
        assert_eq!(
            t.update(&[det(0.7, Class::Person)], 0.7, SLOW),
            vec![Class::Person]
        );
        assert_eq!(t.visible(0.7).count(), 3);
    }

    #[test]
    fn a_fast_mover_that_no_longer_overlaps_stays_one_track_and_is_not_started() {
        let a = det(0.1, Class::Person);
        let b = det(0.22, Class::Person);
        // The boxes are 0.2 wide and moved 0.12: too little overlap for IoU, close by centre.
        assert!(a.rect.iou(&b.rect) < MATCH_IOU);
        assert!(affinity(&a.rect, &b.rect).is_some());
        let mut t = Tracks::default();
        assert_eq!(t.update(&[a], 0.0, MID), vec![Class::Person]);
        assert!(
            t.update(&[b], 0.2, MID).is_empty(),
            "a moved object is not new"
        );
        assert_eq!(t.visible(0.2).count(), 1);
        // And it keeps following: a third step, again out of IoU reach of the second.
        assert!(t.update(&[det(0.34, Class::Person)], 0.4, MID).is_empty());
        assert_eq!(t.visible(0.4).count(), 1);
        // The same distance in another class is a different object.
        assert_eq!(
            t.update(&[det(0.46, Class::Vehicle)], 0.6, MID),
            vec![Class::Vehicle]
        );
        // Beyond half the diagonal it is a different object even in the same class.
        let far = det(0.1 + 0.2, Class::Person);
        assert!(affinity(&a.rect, &far.rect).is_none());
    }

    #[test]
    fn overlap_beats_a_nearer_centre_and_a_closer_centre_beats_a_farther_one() {
        let big = NormRect::new(0.0, 0.0, 0.5, 0.5);
        let inside = NormRect::new(0.1, 0.1, 0.4, 0.4);
        let beside = NormRect::new(0.4, 0.0, 0.55, 0.15);
        assert!(affinity(&big, &beside).is_some());
        assert!(affinity(&big, &inside) > affinity(&big, &beside));
        let t = NormRect::new(0.4, 0.4, 0.6, 0.6);
        let close = NormRect::new(0.52, 0.4, 0.72, 0.6);
        let farther = NormRect::new(0.535, 0.4, 0.735, 0.6);
        assert!(affinity(&t, &close).is_some() && affinity(&t, &farther).is_some());
        assert!(affinity(&t, &close) > affinity(&t, &farther));
        // Empty boxes never match by centre.
        let empty = NormRect::new(0.4, 0.4, 0.4, 0.4);
        assert!(affinity(&empty, &empty).is_none());
    }

    #[test]
    fn the_shown_box_eases_to_the_new_detection_over_one_interval() {
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0, MID);
        t.update(&[det(0.22, Class::Person)], 0.5, MID);
        // Just updated: still where it was. Half way through the 0.2 s glide: half way there.
        assert!(near(x0_of(&t, 0.5), 0.1));
        assert!(near(x0_of(&t, 0.6), 0.16));
        // At the end and after: at the detection.
        assert!(near(x0_of(&t, 0.7), 0.22));
        assert!(near(x0_of(&t, 0.9), 0.22));
        // All four edges glide, and the size too.
        let big = Detection {
            rect: NormRect::new(0.2, 0.0, 0.8, 0.6),
            ..det(0.1, Class::Person)
        };
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0, MID);
        t.update(&[big], 0.0, MID);
        let mid = t.visible(0.1).next().map(|(d, _)| d.rect);
        let want = lerp(&det(0.1, Class::Person).rect, &big.rect, 0.5);
        assert_eq!(mid, Some(want));
    }

    #[test]
    fn a_new_result_in_the_middle_of_a_glide_continues_from_where_the_box_is() {
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0, MID);
        t.update(&[det(0.22, Class::Person)], 0.5, MID);
        let before = x0_of(&t, 0.6);
        assert!(near(before, 0.16));
        t.update(&[det(0.3, Class::Person)], 0.6, MID);
        assert!(near(x0_of(&t, 0.6), before), "no jump at the new result");
        assert!(near(x0_of(&t, 0.7), (0.16 + 0.3) / 2.0));
        assert!(near(x0_of(&t, 0.8), 0.3));
    }

    #[test]
    fn a_new_box_appears_in_place_without_gliding_in() {
        let mut t = Tracks::default();
        t.update(&[det(0.4, Class::Person)], 0.0, MID);
        assert!(near(x0_of(&t, 0.0), 0.4));
        assert!(!t.moving(0.0));
    }

    #[test]
    fn the_screen_needs_redrawing_only_while_a_box_glides_or_fades() {
        let mut t = Tracks::default();
        assert!(!t.moving(0.0), "no boxes, nothing to animate");
        t.update(&[det(0.1, Class::Person)], 0.0, MID);
        // Held and still: nothing changes on screen.
        assert!(!t.moving(0.3));
        // A move starts a glide for one ease time.
        t.update(&[det(0.22, Class::Person)], 0.5, MID);
        assert!(t.moving(0.55));
        assert!(!t.moving(0.75));
        // After the hold the box fades, which is animation too, until it is gone.
        assert!(t.moving(0.5 + hold_for(MID) + 0.1));
        let gone = 0.5 + hold_for(MID) + FADE + 0.01;
        assert!(!t.moving(gone));
        assert_eq!(t.visible(gone).count(), 0);
        // The same object seen again in the same place does not glide.
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0, MID);
        t.update(&[det(0.1, Class::Person)], 0.2, MID);
        assert!(!t.moving(0.25));
    }

    #[test]
    fn one_detection_cannot_feed_two_tracks_and_two_cannot_share_one() {
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0, SLOW);
        // Two people side by side where there was one: one matches, one starts.
        let started = t.update(
            &[det(0.1, Class::Person), det(0.15, Class::Person)],
            0.2,
            SLOW,
        );
        assert_eq!(started, vec![Class::Person]);
        assert_eq!(t.visible(0.2).count(), 2);
    }

    #[test]
    fn faded_tracks_are_pruned_and_strength_follows_the_freshest_box() {
        let mut t = Tracks::default();
        t.update(&[det(0.1, Class::Person)], 0.0, SLOW);
        t.update(&[det(0.6, Class::Vehicle)], 1.65, SLOW);
        // At 1.65 the person is half way through its fade (hold 1.5, fade 0.3), the vehicle
        // is fresh.
        assert_eq!(t.strength(1.65), 1.0);
        let person = t
            .visible(1.65)
            .find(|(d, _)| d.class == Class::Person)
            .map(|(_, a)| a);
        assert!((person.unwrap_or(0.0) - 0.5).abs() < 1e-6);
        t.prune(1.9);
        assert_eq!(t.visible(1.9).count(), 1);
        t.prune(10.0);
        assert!(t.is_empty());
        assert_eq!(t.strength(10.0), 0.0);
    }
}
