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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use super::*;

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
