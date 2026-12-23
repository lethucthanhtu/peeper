//! Hiding the window ends the Map visit like leaving the Map does, but the screen stays open:
//! when the window is back, that is one new visit (ADR-0078 section 4).

use super::auto_scan::{T0, ptz, records};
use super::auto_scan_pass::scanning;
use super::auto_scan_start::{answer, of, saved, show};
use super::sweep::{finish, report, scans};
use super::*;
use crate::eco::Window;
use crate::state::{update, window_msgs};

const HIDDEN: Window = Window {
    hidden: true,
    unfocused: true,
};

/// One pass of the app with the window as `window` says.
fn pass(st: &mut AppState, window: Window) -> Vec<Effect> {
    let msgs = window_msgs(window).into_iter();
    msgs.flat_map(|m| update(st, m)).collect()
}

fn state_of(st: &AppState, n: u8) -> Option<ScanState> {
    of(st, n).map(|r| r.state)
}

/// Three due cameras; the window hides while the first one is scanned, and the scan ends.
fn hidden_during_the_first_scan() -> (AppState, Vec<Effect>) {
    let mut st = scanning(3);
    st.map_open = true;
    for _ in 0..3 {
        assert!(pass(&mut st, HIDDEN).is_empty());
    }
    assert!(st.scan.is_scanning(&dev(0)), "the scan goes on");
    let fx = finish(&mut st, &report(0, 4, 0, false));
    (st, fx)
}

#[test]
fn hiding_the_window_lets_the_scan_finish_and_starts_no_other() {
    let (mut st, fx) = hidden_during_the_first_scan();
    let done = of(&st, 0).expect("a record");
    assert_eq!((done.state, done.parked), (ScanState::Done, Some(true)));
    assert!(!st.sitemap.sweep.is_active());
    answer(&mut st, &fx, true);
    st.sitemap.build = Default::default();
    pass(&mut st, HIDDEN);
    for n in [1, 2] {
        assert_eq!(state_of(&st, n), None);
        assert!(!st.scan.is_scanning(&dev(n)));
    }
    assert!(st.map_open);
}

#[test]
fn showing_the_window_again_is_one_new_visit() {
    let (mut st, fx) = hidden_during_the_first_scan();
    answer(&mut st, &fx, true);
    st.sitemap.build = Default::default();
    pass(&mut st, Window::default());
    assert_eq!(st.sitemap.visit, Visit::Away, "the screen has to tell");
    let fx = show(&mut st, T0);
    assert_eq!(state_of(&st, 1), Some(ScanState::Started));
    assert!(saved(&fx).is_some(), "{fx:?}");
    for _ in 0..3 {
        assert!(pass(&mut st, Window::default()).is_empty());
        assert!(show(&mut st, T0).is_empty(), "one pass for the visit");
    }
    assert!(scans(&answer(&mut st, &fx, true)));
    assert!(st.scan.is_scanning(&dev(1)));
}

#[test]
fn losing_only_the_focus_goes_on_to_the_next_camera() {
    let mut st = scanning(3);
    st.map_open = true;
    let unfocused = Window {
        hidden: false,
        unfocused: true,
    };
    assert!(pass(&mut st, unfocused).is_empty());
    finish(&mut st, &report(0, 4, 0, false));
    assert_eq!(state_of(&st, 1), Some(ScanState::Started));
}

#[test]
fn hiding_with_the_map_closed_changes_nothing() {
    let mut st = ptz(3);
    update(&mut st, Msg::Sitemap(SitemapMsg::ScansLoaded(records(&[]))));
    assert!(pass(&mut st, HIDDEN).is_empty());
    assert!(!st.map_open);
    assert_eq!(st.sitemap.visit, Visit::Away);
    assert!(!st.sitemap.sweep.is_active());

    let mut st = scanning(3);
    st.map_open = false;
    assert!(pass(&mut st, HIDDEN).is_empty());
    finish(&mut st, &report(0, 4, 0, false));
    assert_eq!(state_of(&st, 1), Some(ScanState::Started));
}
