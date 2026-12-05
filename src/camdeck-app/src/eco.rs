//! Eco mode (ADR-0034): the live switch and the video repaint cap.
//!
//! The decoder threads call the repaint callback once per frame, so a 25 fps camera wakes the
//! UI 25 times a second per tile. In Eco mode [`throttled`] turns every request into "repaint
//! within [`REPAINT_INTERVAL`]". egui keeps only the soonest pending delay and eframe never
//! moves a scheduled repaint later, so a burst of requests collapses into one repaint per
//! interval (about 10 fps) and the last frame is still drawn.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use camdeck_core::frame::RepaintFn;
use eframe::egui;

/// The shortest gap between two video-driven repaints in Eco mode (about 10 fps).
pub const REPAINT_INTERVAL: Duration = Duration::from_millis(100);

/// The live Eco flag shared with threads that cannot see `AppState`. The app keeps it equal
/// to `Settings::eco`, so toggling the setting takes effect without a restart.
pub type EcoFlag = Arc<AtomicBool>;

/// A repaint callback that calls `now` while `eco` is off and `later(REPAINT_INTERVAL)` while
/// it is on.
pub fn throttled(
    eco: EcoFlag,
    now: impl Fn() + Send + Sync + 'static,
    later: impl Fn(Duration) + Send + Sync + 'static,
) -> RepaintFn {
    Arc::new(move || {
        if eco.load(Ordering::Relaxed) {
            later(REPAINT_INTERVAL)
        } else {
            now()
        }
    })
}

/// How the window looks to the app. The default is a window the user is looking at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Minimised or fully covered: eframe does not call `App::ui`, only `App::logic`.
    pub hidden: bool,
    /// Visible but another window has the keyboard focus.
    pub unfocused: bool,
}

impl Window {
    /// What the OS last told egui. A value the platform never reported counts as "fine".
    pub fn read(ctx: &egui::Context) -> Self {
        ctx.input(|i| {
            let v = i.viewport();
            Self {
                hidden: v.minimized == Some(true) || v.occluded == Some(true),
                unfocused: v.focused == Some(false),
            }
        })
    }

    /// Nobody is watching the video.
    pub fn away(self) -> bool {
        self.hidden || self.unfocused
    }
}

/// Eco stops a camera's stream while the window is away, unless local detection needs its
/// frames.
pub fn idle(eco: bool, window: Window, detecting: bool) -> bool {
    eco && window.away() && !detecting
}

/// How long Eco runs before its first working-set trim: the decoders, the first textures and
/// the font atlas have settled, and what the startup touched once is cold.
pub const TRIM_SETTLE: Duration = Duration::from_secs(20);
/// How long the window has to stay away before Eco trims again. The streams of cameras without
/// detection stop 10 s after the window goes away, so by now their buffers are free.
pub const TRIM_AWAY: Duration = Duration::from_secs(15);
/// The shortest gap between two trims. Every trim costs page faults for whatever is still hot.
pub const TRIM_MIN_GAP: Duration = Duration::from_secs(60);

/// When Eco gives the process's cold pages back to Windows (ADR-0034 addendum): once after
/// [`TRIM_SETTLE`] and once per spell with the window away for [`TRIM_AWAY`], never more often
/// than [`TRIM_MIN_GAP`], and never with Eco off. This shrinks the working set only. The
/// committed memory (private bytes) stays, and pages that are used again fault back in.
#[derive(Debug, Default)]
pub struct Trimmer {
    eco_since: Option<Instant>,
    settled: bool,
    away_since: Option<Instant>,
    away_done: bool,
    last: Option<Instant>,
}

impl Trimmer {
    /// Call once per frame (also while the window is hidden); true when to trim now.
    pub fn due(&mut self, now: Instant, eco: bool, away: bool) -> bool {
        if !eco {
            // Forget the spell, keep `last`: toggling Eco must not be a way around the gap.
            *self = Self {
                last: self.last,
                ..Self::default()
            };
            return false;
        }
        let since = *self.eco_since.get_or_insert(now);
        if away {
            self.away_since.get_or_insert(now);
        } else {
            self.away_since = None;
            self.away_done = false;
        }
        let settle = !self.settled && now.duration_since(since) >= TRIM_SETTLE;
        let away_spell = !self.away_done
            && self
                .away_since
                .is_some_and(|t| now.duration_since(t) >= TRIM_AWAY);
        if !(settle || away_spell) {
            return false;
        }
        if self
            .last
            .is_some_and(|t| now.duration_since(t) < TRIM_MIN_GAP)
        {
            return false;
        }
        // Any trim is the settle trim as well: a second one right after is wasted faults.
        self.settled = true;
        self.away_done |= away_spell;
        self.last = Some(now);
        true
    }
}

/// Asks Windows to move this process's cold pages out of its working set (they stay in the
/// standby list, and come back on the next touch). Returns whether the call succeeded.
pub fn trim_working_set() -> bool {
    os::empty_working_set()
}

#[allow(unsafe_code)]
mod os {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    pub fn empty_working_set() -> bool {
        // SAFETY: the pseudo-handle is always valid for this process and has the access
        // `EmptyWorkingSet` needs (PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA).
        unsafe { EmptyWorkingSet(GetCurrentProcess()) }.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use super::*;

    const HIDDEN: Window = Window {
        hidden: true,
        unfocused: true,
    };
    const BLURRED: Window = Window {
        hidden: false,
        unfocused: true,
    };

    #[test]
    fn a_watched_window_is_never_away_and_never_idles_a_camera() {
        let w = Window::default();
        assert!(!w.away());
        assert!(!idle(true, w, false));
    }

    #[test]
    fn a_hidden_or_unfocused_window_is_away() {
        assert!(HIDDEN.away());
        assert!(BLURRED.away());
        let covered = Window {
            hidden: true,
            unfocused: false,
        };
        assert!(covered.away());
    }

    #[test]
    fn eco_idles_only_cameras_without_local_detection_while_away() {
        for w in [HIDDEN, BLURRED] {
            assert!(idle(true, w, false), "no detection: stop the stream");
            assert!(!idle(true, w, true), "detection keeps its stream");
        }
    }

    #[test]
    fn with_eco_off_no_camera_idles() {
        for w in [Window::default(), HIDDEN, BLURRED] {
            assert!(!idle(false, w, false));
            assert!(!idle(false, w, true));
        }
    }

    #[test]
    fn the_window_is_read_from_the_viewport_state() {
        let read = |vp: egui::ViewportInfo| {
            let ctx = egui::Context::default();
            let mut raw = egui::RawInput::default();
            raw.viewports.insert(egui::ViewportId::ROOT, vp);
            let mut seen = Window::default();
            crate::ui::theme::run_headless(&ctx, raw, |ui| seen = Window::read(ui.ctx()));
            seen
        };
        assert_eq!(read(egui::ViewportInfo::default()), Window::default());
        let minimized = egui::ViewportInfo {
            minimized: Some(true),
            ..Default::default()
        };
        assert!(read(minimized).hidden);
        let occluded = egui::ViewportInfo {
            occluded: Some(true),
            ..Default::default()
        };
        assert!(read(occluded).hidden);
        let blurred = egui::ViewportInfo {
            focused: Some(false),
            ..Default::default()
        };
        let w = read(blurred);
        assert!(w.unfocused && !w.hidden);
        let focused = egui::ViewportInfo {
            focused: Some(true),
            ..Default::default()
        };
        assert_eq!(read(focused), Window::default());
    }

    /// A callback with a counter for the immediate path and a log of the delayed one.
    fn callback(
        eco: bool,
    ) -> (
        RepaintFn,
        EcoFlag,
        Arc<AtomicUsize>,
        Arc<Mutex<Vec<Duration>>>,
    ) {
        let flag: EcoFlag = Arc::new(AtomicBool::new(eco));
        let now = Arc::new(AtomicUsize::new(0));
        let later = Arc::new(Mutex::new(Vec::new()));
        let (n, l) = (now.clone(), later.clone());
        let f = throttled(
            flag.clone(),
            move || {
                n.fetch_add(1, Ordering::SeqCst);
            },
            move |d| l.lock().unwrap().push(d),
        );
        (f, flag, now, later)
    }

    fn at(secs: u64) -> Instant {
        static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *BASE.get_or_init(Instant::now) + Duration::from_secs(secs)
    }

    #[test]
    fn eco_trims_once_after_it_settles() {
        let mut t = Trimmer::default();
        assert!(!t.due(at(0), true, false));
        assert!(!t.due(at(19), true, false));
        assert!(t.due(at(20), true, false));
        for s in 21..600 {
            assert!(!t.due(at(s), true, false), "no periodic trim at {s} s");
        }
    }

    #[test]
    fn eco_off_never_trims_and_forgets_its_state() {
        let mut t = Trimmer::default();
        for s in 0..200 {
            assert!(!t.due(at(s), false, s > 50));
        }
        // Turning Eco on starts the settle time from that moment.
        assert!(!t.due(at(200), true, false));
        assert!(!t.due(at(219), true, false));
        assert!(t.due(at(220), true, false));
    }

    #[test]
    fn toggling_eco_off_and_on_does_not_beat_the_minimum_gap() {
        let mut t = Trimmer::default();
        assert!(!t.due(at(0), true, false));
        assert!(t.due(at(20), true, false));
        assert!(!t.due(at(30), false, false)); // Eco off
        assert!(!t.due(at(31), true, false)); // Eco on again: the settle time restarts
        assert!(
            !t.due(at(51), true, false),
            "settled again, but 31 s after the last trim"
        );
        assert!(!t.due(at(79), true, false));
        assert!(
            t.due(at(80), true, false),
            "the gap ends 60 s after the first trim"
        );
    }

    #[test]
    fn a_window_away_for_a_while_trims_once_per_spell() {
        let mut t = Trimmer::default();
        assert!(!t.due(at(0), true, false));
        assert!(t.due(at(20), true, false)); // settle
        assert!(!t.due(at(100), true, true));
        assert!(!t.due(at(114), true, true));
        assert!(t.due(at(115), true, true));
        for s in 116..400 {
            assert!(
                !t.due(at(s), true, true),
                "one trim per spell, not at {s} s"
            );
        }
        // Back, then away again: a new spell.
        assert!(!t.due(at(400), true, false));
        assert!(!t.due(at(401), true, true));
        assert!(t.due(at(416), true, true));
    }

    #[test]
    fn a_short_blur_does_not_trim() {
        let mut t = Trimmer::default();
        assert!(!t.due(at(0), true, false));
        assert!(t.due(at(20), true, false));
        assert!(!t.due(at(100), true, true));
        assert!(!t.due(at(110), true, true));
        assert!(!t.due(at(111), true, false));
        assert!(!t.due(at(112), true, true));
        assert!(!t.due(at(126), true, true), "the spell restarted at 112 s");
        assert!(t.due(at(127), true, true));
    }

    #[test]
    fn an_away_trim_also_counts_as_the_settle_trim() {
        let mut t = Trimmer::default();
        // Away from the start: the away trim fires at 15 s, and the settle point at 20 s finds
        // the work done. No second trim at 75 s when the gap ends.
        assert!(!t.due(at(0), true, true));
        assert!(!t.due(at(14), true, true));
        assert!(t.due(at(15), true, true));
        for s in 16..300 {
            assert!(!t.due(at(s), true, true), "no redundant trim at {s} s");
        }
    }

    #[test]
    fn trims_are_at_least_a_minute_apart() {
        let mut t = Trimmer::default();
        assert!(!t.due(at(0), true, false));
        assert!(t.due(at(20), true, false));
        // A new away spell 40 s later is due at 55 s of its own, but the gap holds it to 80 s.
        assert!(!t.due(at(40), true, false));
        assert!(!t.due(at(41), true, true));
        assert!(
            !t.due(at(56), true, true),
            "15 s away, 36 s after the last trim"
        );
        assert!(!t.due(at(79), true, true));
        assert!(t.due(at(80), true, true));
    }

    #[test]
    fn trimming_the_working_set_of_the_test_process_works() {
        assert!(trim_working_set());
    }

    #[test]
    fn the_interval_caps_video_repaints_at_about_ten_per_second() {
        assert_eq!(REPAINT_INTERVAL, Duration::from_millis(100));
    }

    #[test]
    fn with_eco_off_every_request_repaints_at_once() {
        let (f, _flag, now, later) = callback(false);
        for _ in 0..50 {
            f();
        }
        assert_eq!(now.load(Ordering::SeqCst), 50);
        assert!(later.lock().unwrap().is_empty());
    }

    #[test]
    fn with_eco_on_every_request_waits_for_the_interval() {
        let (f, _flag, now, later) = callback(true);
        for _ in 0..50 {
            f();
        }
        assert_eq!(now.load(Ordering::SeqCst), 0);
        let later = later.lock().unwrap();
        assert_eq!(later.len(), 50);
        assert!(later.iter().all(|d| *d == REPAINT_INTERVAL));
    }

    #[test]
    fn toggling_the_flag_takes_effect_on_the_next_request() {
        let (f, flag, now, later) = callback(true);
        f();
        assert_eq!(later.lock().unwrap().len(), 1);
        flag.store(false, Ordering::Relaxed);
        f();
        assert_eq!(now.load(Ordering::SeqCst), 1);
        flag.store(true, Ordering::Relaxed);
        f();
        assert_eq!(later.lock().unwrap().len(), 2);
    }
}
