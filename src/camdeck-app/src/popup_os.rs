//! The seam between the popup manager and the operating system, and the pure focus decision.
//!
//! [`PopupOs`] holds the four window calls the popup manager makes (find a popup window, own it,
//! put it above its owner, bring the owner forward). [`SystemPopupOs`] runs them through
//! [`crate::popup_owner`] on Windows; tests plug in a fake and need no window. [`focus_handoff`]
//! decides, from plain values, whether closing a popup hands the focus back to the main window.
//!
//! Why both live here: a new popup window is created and activated in the middle of a frame, and
//! the manager used to hand the focus to the main window at the end of that same frame whenever
//! any popup had closed. Switching from one popup to another (Settings to the bridges manager)
//! closed the first, raised the main window over the second, which was still unowned, and the
//! owner set afterwards does not reorder windows. The second popup stayed behind (ADR-0048).

/// The window calls behind popup ownership. Handles are raw `HWND` values (`isize`).
pub trait PopupOs {
    /// The one popup window titled `title` that `main` may own and that is not in `exclude`.
    fn find_popup(&self, main: isize, title: &str, exclude: &[isize]) -> Option<isize>;

    /// Makes `popup` an owned window of `main`, hidden from Alt+Tab and the taskbar. Returns
    /// whether the popup is now owned by `main`.
    fn set_owner(&self, popup: isize, main: isize) -> bool;

    /// Puts the owned `popup` directly above its owner `main`, without activating it and without
    /// raising it over other applications. A topmost popup is left alone.
    fn place_above_owner(&self, popup: isize, main: isize);

    /// Brings the main window forward after the last popup closed.
    fn reactivate_owner(&self, main: isize);
}

/// The real window calls (Windows only; elsewhere every call does nothing).
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemPopupOs;

impl PopupOs for SystemPopupOs {
    fn find_popup(&self, main: isize, title: &str, exclude: &[isize]) -> Option<isize> {
        #[cfg(windows)]
        {
            crate::popup_owner::find_popup_hwnd(main, title, exclude)
        }
        #[cfg(not(windows))]
        {
            let _ = (main, title, exclude);
            None
        }
    }

    fn set_owner(&self, popup: isize, main: isize) -> bool {
        #[cfg(windows)]
        {
            crate::popup_owner::adopt(popup, main)
        }
        #[cfg(not(windows))]
        {
            let _ = (popup, main);
            false
        }
    }

    fn place_above_owner(&self, popup: isize, main: isize) {
        #[cfg(windows)]
        {
            crate::popup_owner::place_above_owner(popup, main);
        }
        #[cfg(not(windows))]
        {
            let _ = (popup, main);
        }
    }

    fn reactivate_owner(&self, main: isize) {
        crate::popup_owner::reactivate_owner(main);
    }
}

/// What the popup manager does with the focus after a frame in which popups may have closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handoff {
    /// Leave the focus alone.
    Keep,
    /// Give the focus back to the main window.
    ToMain,
}

/// Whether closing popups hands the focus to the main window.
///
/// Only when a popup closed, the app is not hiding to the tray (`hiding`), and no popup is left
/// open (`popups_left`). A popup that is still open, or that opened in this very frame as the
/// replacement of the one that closed, keeps the focus: raising the main window would put it
/// over that popup.
pub fn focus_handoff(closed: bool, hiding: bool, popups_left: usize) -> Handoff {
    if closed && !hiding && popups_left == 0 {
        Handoff::ToMain
    } else {
        Handoff::Keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_the_last_popup_hands_the_focus_to_the_main_window() {
        assert_eq!(focus_handoff(true, false, 0), Handoff::ToMain);
    }

    #[test]
    fn switching_to_another_popup_keeps_the_focus_where_it_is() {
        // Settings closed and the bridges manager opened in the same frame: one popup is left.
        assert_eq!(focus_handoff(true, false, 1), Handoff::Keep);
        assert_eq!(focus_handoff(true, false, 3), Handoff::Keep);
    }

    #[test]
    fn hiding_to_the_tray_never_hands_the_focus_over() {
        assert_eq!(focus_handoff(true, true, 0), Handoff::Keep);
        assert_eq!(focus_handoff(true, true, 1), Handoff::Keep);
    }

    #[test]
    fn nothing_closed_means_nothing_to_hand_over() {
        for (hiding, left) in [(false, 0), (false, 2), (true, 0), (true, 2)] {
            assert_eq!(focus_handoff(false, hiding, left), Handoff::Keep);
        }
    }
}
