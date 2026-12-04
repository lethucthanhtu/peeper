//! Eco mode (ADR-0034): the live switch and the video repaint cap.
//!
//! The decoder threads call the repaint callback once per frame, so a 25 fps camera wakes the
//! UI 25 times a second per tile. In Eco mode [`throttled`] turns every request into "repaint
//! within [`REPAINT_INTERVAL`]". egui keeps only the soonest pending delay and eframe never
//! moves a scheduled repaint later, so a burst of requests collapses into one repaint per
//! interval (about 10 fps) and the last frame is still drawn.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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
