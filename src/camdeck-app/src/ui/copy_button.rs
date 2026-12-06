//! The Copy button every "copy this to the clipboard" spot uses.
//!
//! An icon button (two sheets). After a successful copy it shows a check mark and says "Copied"
//! for [`FEEDBACK_SECS`], then goes back to the copy icon by itself. egui does not repaint an idle
//! window, so the click schedules one repaint for the moment the feedback ends.
//!
//! The timing is [`CopyFeedback`], a pure value that takes the time as an argument, so it is
//! unit-tested without a window or a real clock.

use std::time::Duration;

use eframe::egui;

use super::icons::{self, Icon};
use crate::i18n::{self, Key};

/// How long the button shows "Copied" after a click, in seconds.
pub const FEEDBACK_SECS: f64 = 2.0;

/// When a button was last clicked, in egui seconds (`Context::input(|i| i.time)`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CopyFeedback {
    copied_at: Option<f64>,
}

impl CopyFeedback {
    /// A copy happened at `now`. A second click restarts the window.
    pub fn click(&mut self, now: f64) {
        self.copied_at = Some(now);
    }

    /// How long "Copied" still shows at `now`; `None` once the window is over (or before any
    /// click).
    pub fn remaining(&self, now: f64) -> Option<Duration> {
        let elapsed = (now - self.copied_at?).max(0.0);
        let left = FEEDBACK_SECS - elapsed;
        (left > 0.0).then(|| Duration::from_secs_f64(left))
    }

    /// True while the button shows "Copied".
    pub fn is_copied(&self, now: f64) -> bool {
        self.remaining(now).is_some()
    }
}

/// A Copy icon button. `name` is its tooltip and screen-reader name while idle (`None`: "Copy");
/// after a copy both say "Copied".
///
/// `copy` runs on the click and puts the text on the clipboard. It returns whether that worked;
/// the button only shows "Copied" when it did, so a failed copy does not claim success. The
/// caller shows any toast. `salt` tells apart several buttons in one window.
pub fn show(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    name: Option<&str>,
    copy: impl FnOnce() -> bool,
) -> egui::Response {
    let key = ui.make_persistent_id(("camdeck.copy_button", salt));
    let now = ui.input(|i| i.time);
    let mut feedback = ui
        .data(|d| d.get_temp::<CopyFeedback>(key))
        .unwrap_or_default();
    let left = feedback.remaining(now);
    let (icon, tip) = if left.is_some() {
        (Icon::Check, i18n::t(Key::SettingsMcpCopied))
    } else {
        (Icon::Copy, name.unwrap_or(i18n::t(Key::SettingsMcpCopy)))
    };
    let mut resp = icons::button(ui, icon, tip, true, left.is_some());
    if resp.clicked() && copy() {
        feedback.click(now);
        ui.data_mut(|d| d.insert_temp(key, feedback));
        resp.mark_changed();
        // Without this the check stays until the next input event.
        ui.ctx()
            .request_repaint_after(feedback.remaining(now).unwrap_or_default());
    } else if let Some(left) = left {
        ui.ctx().request_repaint_after(left);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    #[test]
    fn a_button_that_was_never_clicked_is_not_copied() {
        let f = CopyFeedback::default();
        assert!(!f.is_copied(0.0));
        assert_eq!(f.remaining(5.0), None);
    }

    #[test]
    fn copied_shows_for_two_seconds_and_then_reverts() {
        let mut f = CopyFeedback::default();
        f.click(10.0);
        assert!(f.is_copied(10.0));
        assert!(f.is_copied(11.9));
        assert!(!f.is_copied(12.1));
        assert!(!f.is_copied(12.0), "exactly at the end it has reverted");
    }

    #[test]
    fn the_repaint_delay_is_the_time_that_is_left() {
        let mut f = CopyFeedback::default();
        f.click(10.0);
        assert_eq!(f.remaining(10.0), Some(secs(2.0)));
        let left = f.remaining(11.5).unwrap();
        assert!((left.as_secs_f64() - 0.5).abs() < 1e-9, "{left:?}");
        assert_eq!(f.remaining(12.5), None);
    }

    #[test]
    fn a_second_click_restarts_the_window() {
        let mut f = CopyFeedback::default();
        f.click(10.0);
        f.click(11.5);
        assert!(f.is_copied(13.0), "1.5 s after the second click");
        assert!(!f.is_copied(13.6));
        let left = f.remaining(12.0).unwrap();
        assert!((left.as_secs_f64() - 1.5).abs() < 1e-9, "{left:?}");
    }

    #[test]
    fn a_clock_that_runs_backwards_keeps_the_full_window() {
        let mut f = CopyFeedback::default();
        f.click(10.0);
        assert_eq!(f.remaining(9.0), Some(secs(2.0)));
    }
}
