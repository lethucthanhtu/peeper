//! Tap-to-talk for the mic button (UX-78).
//!
//! The button keeps working as push-to-talk: talk starts on the press and stops on the release.
//! A short press (a tap) instead keeps talking after the release until the next click, so a long
//! message needs no held mouse button, and an assistive technology (whose "click" has no press
//! and release) can start and stop talk at all.
//!
//! Safety comes first, because a latched talk is an open microphone. The latch is cleared when
//! the window loses focus, when no frame has run for a moment (hidden to the tray, playback
//! open), when the talk failed or another tile took it, and when the talk key is pressed. The
//! stop control stays on screen while it is latched (`super::demand`).

use camdeck_core::ids::DeviceId;

/// A press shorter than this (seconds) is a tap that latches; a longer one is push-to-talk.
const TAP_MAX: f64 = 0.4;

/// A latched talk is dropped when the button was not drawn for this long (seconds).
const STALE_AFTER: f64 = 0.75;

/// What the mic button saw in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    /// The pointer button went down on the mic and is still down.
    pub down: bool,
    /// The button was clicked: a release over it, or an assistive technology's click.
    pub clicked: bool,
    /// The frame time in seconds.
    pub now: f64,
    /// The window has the focus.
    pub focused: bool,
    /// The talk the latch asked for ended or failed, or another tile talks now.
    pub lost: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// The pointer went down at this time: push-to-talk, or the start of a tap.
    Pressing(f64),
    /// Talk stays on after a tap, until the next click.
    On,
    /// The click that stops a latched talk is still down: wait for its release.
    Stopping,
}

/// How the mic button reads: the label and the AccessKit name follow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle,
    /// The pointer is down on the mic.
    Held,
    /// Talk stays on until the next click.
    Latched,
}

/// The tile whose mic is latched or pressed, if any. One talks at a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Latch {
    cur: Option<(DeviceId, Phase)>,
    seen: f64,
}

impl Latch {
    /// How `id`'s mic button reads now.
    pub fn mode(&self, id: &DeviceId) -> Mode {
        match &self.cur {
            Some((d, Phase::Pressing(_))) if d == id => Mode::Held,
            Some((d, Phase::On)) if d == id => Mode::Latched,
            _ => Mode::Idle,
        }
    }

    /// Drops whatever is latched (the talk key took over).
    pub fn clear(&mut self) {
        self.cur = None;
    }

    /// Advances `id`'s button by one frame and returns whether it asks for talk.
    pub fn step(&mut self, id: &DeviceId, f: Frame) -> bool {
        let fresh_press = f.down || f.clicked;
        let talk = match self.cur.take() {
            Some((d, Phase::On))
                if d == *id && (!f.focused || f.lost || f.now - self.seen > STALE_AFTER) =>
            {
                // Nothing to resume: a press now starts a new talk.
                self.begin(id, f)
            }
            Some((d, phase)) if d == *id => self.advance(id, phase, f),
            // Another tile owns the latch: only a fresh press takes it over.
            Some(other) if !fresh_press => {
                self.cur = Some(other);
                false
            }
            _ => self.begin(id, f),
        };
        if matches!(&self.cur, Some((d, _)) if d == id) {
            self.seen = f.now;
        }
        talk
    }

    fn begin(&mut self, id: &DeviceId, f: Frame) -> bool {
        if f.down {
            self.cur = Some((id.clone(), Phase::Pressing(f.now)));
        } else if f.clicked {
            self.cur = Some((id.clone(), Phase::On));
        }
        f.down || f.clicked
    }

    fn advance(&mut self, id: &DeviceId, phase: Phase, f: Frame) -> bool {
        let (next, talk) = match phase {
            Phase::Pressing(_) if f.down => (Some(phase), true),
            Phase::Pressing(since) if f.clicked && f.now - since < TAP_MAX => {
                (Some(Phase::On), true)
            }
            Phase::Pressing(_) => (None, false),
            Phase::On if f.down => (Some(Phase::Stopping), false),
            Phase::On if f.clicked => (None, false),
            Phase::On => (Some(Phase::On), true),
            Phase::Stopping if f.down => (Some(Phase::Stopping), false),
            Phase::Stopping => (None, false),
        };
        self.cur = next.map(|p| (id.clone(), p));
        talk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> DeviceId {
        DeviceId::lan(s)
    }

    fn frame(now: f64, down: bool, clicked: bool) -> Frame {
        Frame {
            down,
            clicked,
            now,
            focused: true,
            lost: false,
        }
    }

    /// A press at `t0` released over the button at `t1`, with a frame every 0.1 s in between.
    fn press(l: &mut Latch, who: &DeviceId, t0: f64, t1: f64) -> Vec<bool> {
        let mut out = Vec::new();
        let mut t = t0;
        while t < t1 - 1e-9 {
            out.push(l.step(who, frame(t, true, false)));
            t += 0.1;
        }
        out.push(l.step(who, frame(t1, false, true)));
        out
    }

    #[test]
    fn a_held_press_talks_until_the_release() {
        let (mut l, a) = (Latch::default(), id("a"));
        let seen = press(&mut l, &a, 1.0, 2.0);
        assert!(seen[..seen.len() - 1].iter().all(|t| *t), "{seen:?}");
        assert_eq!(seen.last(), Some(&false), "the release stops talk");
        assert_eq!(l.mode(&a), Mode::Idle);
        assert!(!l.step(&a, frame(2.1, false, false)));
    }

    #[test]
    fn a_tap_keeps_talking_after_the_release() {
        let (mut l, a) = (Latch::default(), id("a"));
        let seen = press(&mut l, &a, 1.0, 1.2);
        assert_eq!(seen.last(), Some(&true), "{seen:?}");
        assert_eq!(l.mode(&a), Mode::Latched);
        for i in 0..5 {
            assert!(l.step(&a, frame(1.3 + i as f64 * 0.1, false, false)));
        }
    }

    #[test]
    fn the_next_click_stops_and_its_release_does_not_start_again() {
        let (mut l, a) = (Latch::default(), id("a"));
        press(&mut l, &a, 1.0, 1.1);
        assert!(l.step(&a, frame(1.5, false, false)));
        assert!(!l.step(&a, frame(1.6, true, false)), "the press stops it");
        assert!(!l.step(&a, frame(1.7, true, false)));
        assert!(
            !l.step(&a, frame(1.8, false, true)),
            "the release stays off"
        );
        assert_eq!(l.mode(&a), Mode::Idle);
        assert!(!l.step(&a, frame(1.9, false, false)));
    }

    #[test]
    fn an_assistive_click_toggles_without_a_press() {
        let (mut l, a) = (Latch::default(), id("a"));
        assert!(l.step(&a, frame(1.0, false, true)));
        assert!(l.step(&a, frame(1.1, false, false)), "keeps talking");
        assert_eq!(l.mode(&a), Mode::Latched);
        assert!(!l.step(&a, frame(1.2, false, true)), "the next click stops");
        assert_eq!(l.mode(&a), Mode::Idle);
    }

    #[test]
    fn losing_focus_drops_a_latched_talk_for_good() {
        let (mut l, a) = (Latch::default(), id("a"));
        l.step(&a, frame(1.0, false, true));
        let away = Frame {
            focused: false,
            ..frame(1.1, false, false)
        };
        assert!(!l.step(&a, away));
        assert!(!l.step(&a, frame(1.2, false, false)), "no resume on return");
        assert_eq!(l.mode(&a), Mode::Idle);
    }

    #[test]
    fn a_failed_or_taken_talk_drops_the_latch() {
        let (mut l, a) = (Latch::default(), id("a"));
        l.step(&a, frame(1.0, false, true));
        let lost = Frame {
            lost: true,
            ..frame(1.1, false, false)
        };
        assert!(!l.step(&a, lost));
        assert!(!l.step(&a, frame(1.2, false, false)));
    }

    #[test]
    fn a_failure_while_held_does_not_restart_in_a_loop() {
        let (mut l, a) = (Latch::default(), id("a"));
        for i in 0..6 {
            let held = Frame {
                lost: true,
                ..frame(1.0 + i as f64 * 0.1, true, false)
            };
            assert!(l.step(&a, held), "a held press keeps asking, like before");
        }
        assert_eq!(l.mode(&a), Mode::Held);
    }

    #[test]
    fn a_latch_not_drawn_for_a_while_is_dropped() {
        let (mut l, a) = (Latch::default(), id("a"));
        l.step(&a, frame(1.0, false, true));
        assert!(!l.step(&a, frame(5.0, false, false)), "hidden, then back");
        assert_eq!(l.mode(&a), Mode::Idle);
    }

    #[test]
    fn a_pointer_held_still_for_long_is_not_mistaken_for_a_tap() {
        let (mut l, a) = (Latch::default(), id("a"));
        assert!(l.step(&a, frame(1.0, true, false)));
        assert!(l.step(&a, frame(9.0, true, false)), "no frames for a while");
        assert!(!l.step(&a, frame(9.1, false, true)), "this was a hold");
        assert_eq!(l.mode(&a), Mode::Idle);
    }

    #[test]
    fn another_tile_takes_over_only_on_a_fresh_press() {
        let (mut l, a, b) = (Latch::default(), id("a"), id("b"));
        l.step(&a, frame(1.0, false, true));
        assert!(!l.step(&b, frame(1.1, false, false)), "b just draws");
        assert_eq!(l.mode(&a), Mode::Latched, "a keeps its latch");
        assert!(l.step(&b, frame(1.2, false, true)));
        assert_eq!(l.mode(&b), Mode::Latched);
        assert!(!l.step(&a, frame(1.3, false, false)), "a no longer asks");
        assert_eq!(l.mode(&a), Mode::Idle);
    }

    #[test]
    fn a_short_press_released_away_from_the_button_is_no_tap() {
        let (mut l, a) = (Latch::default(), id("a"));
        assert!(l.step(&a, frame(1.0, true, false)));
        assert!(!l.step(&a, frame(1.1, false, false)));
        assert_eq!(l.mode(&a), Mode::Idle);
    }

    #[test]
    fn clear_drops_the_latch() {
        let (mut l, a) = (Latch::default(), id("a"));
        l.step(&a, frame(1.0, false, true));
        l.clear();
        assert!(!l.step(&a, frame(1.1, false, false)));
    }
}
