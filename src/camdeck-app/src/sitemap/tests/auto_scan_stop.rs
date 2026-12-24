//! Stop holds until the owner leaves the Map and opens it again: hiding and showing the window
//! starts no camera by itself, and a scan started by hand always runs (ADR-0078 section 4).

use super::auto_scan::{T0, ptz, records, turning};
use super::auto_scan_start::{answer, of, saved};
use super::sweep::{finish, report, scans, wind_down};
use super::*;
use crate::eco::Window;
use crate::sitemap::auto_scan::due_plans;
use crate::state::{update, window_msgs};

const HIDDEN: Window = Window {
    hidden: true,
    unfocused: true,
};

pub(super) fn tell(st: &mut AppState, m: SitemapMsg) -> Vec<Effect> {
    update(st, Msg::Sitemap(m))
}

/// One pass of the app's logic with the window as `window` says.
fn logic(st: &mut AppState, window: Window) -> Vec<Effect> {
    let msgs = window_msgs(window).into_iter();
    msgs.flat_map(|m| update(st, m)).collect()
}

/// The Map screen is drawn: it tells what the cameras can do while no visit is open.
pub(super) fn ui(st: &mut AppState) -> Vec<Effect> {
    if !st.map_open || st.sitemap.visit != Visit::Away {
        return Vec::new();
    }
    let caps = st.cameras.iter().map(|c| (c.id.clone(), turning()));
    let caps = caps.collect();
    tell(st, SitemapMsg::MapShown(caps))
}

/// The window hides for a while and comes back, with no build running then.
fn hide_and_show(st: &mut AppState) -> Vec<Effect> {
    for _ in 0..2 {
        logic(st, HIDDEN);
    }
    st.sitemap.build = Default::default();
    let mut fx = logic(st, Window::default());
    fx.extend(ui(st));
    fx
}

/// The Map of `n` due cameras is open; returns what asks for the first record.
pub(super) fn opened(n: u8) -> (AppState, Vec<Effect>) {
    let mut st = ptz(n);
    tell(&mut st, SitemapMsg::ScansLoaded(records(&[])));
    update(&mut st, Msg::OpenMap);
    let fx = ui(&mut st);
    assert_eq!(state_of(&st, 0), Some(ScanState::Started));
    (st, fx)
}

/// The owner stops the scan of the first of `n` cameras, and that scan ends.
fn stopped(n: u8) -> AppState {
    let (mut st, fx) = opened(n);
    answer(&mut st, &fx, true);
    assert!(st.scan.is_scanning(&dev(0)));
    tell(&mut st, SitemapMsg::CancelBuild);
    let fx = wind_down(&mut st);
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
    answer(&mut st, &fx, true);
    st
}

pub(super) fn state_of(st: &AppState, n: u8) -> Option<ScanState> {
    of(st, n).map(|r| r.state)
}

fn assert_starts_nothing(st: &AppState, fx: &[Effect]) {
    assert!(saved(fx).is_none() && !scans(fx), "{fx:?}");
    assert!(!st.sitemap.sweep.is_active());
}

#[test]
fn stop_during_a_scan_holds_when_the_window_hides_and_shows() {
    let mut st = stopped(2);
    for _ in 0..2 {
        let fx = hide_and_show(&mut st);
        assert_starts_nothing(&st, &fx);
        assert_eq!(state_of(&st, 1), None, "never tried");
    }
}

#[test]
fn stop_before_the_record_is_saved_holds_when_the_window_hides_and_shows() {
    let (mut st, _) = opened(2);
    let fx = tell(&mut st, SitemapMsg::CancelBuild);
    answer(&mut st, &fx, true);
    assert_eq!(state_of(&st, 0), None, "it never turned");
    let fx = hide_and_show(&mut st);
    assert_starts_nothing(&st, &fx);
    assert_eq!(state_of(&st, 0), None);
}

#[test]
fn stop_during_a_build_holds_when_the_window_hides_and_shows() {
    let mut st = ptz(2);
    tell(&mut st, SitemapMsg::ScansLoaded(records(&[])));
    update(&mut st, Msg::OpenMap);
    tell(&mut st, SitemapMsg::StartBuild);
    assert!(st.sitemap.build.is_busy());
    ui(&mut st);
    assert!(!st.sitemap.sweep.is_active(), "it waits for the build");
    tell(&mut st, SitemapMsg::CancelBuild);
    let fx = hide_and_show(&mut st);
    assert_starts_nothing(&st, &fx);
}

#[test]
fn leaving_the_map_and_opening_it_again_scans_again() {
    for leave in [Msg::CloseMap, Msg::ToggleMap] {
        let mut st = stopped(2);
        hide_and_show(&mut st);
        update(&mut st, leave);
        update(&mut st, Msg::OpenMap);
        let fx = ui(&mut st);
        assert!(saved(&fx).is_some(), "{fx:?}");
        assert_eq!(state_of(&st, 1), Some(ScanState::Started));
    }
}

#[test]
fn hiding_without_a_stop_goes_on_after_the_show() {
    let (mut st, fx) = opened(2);
    answer(&mut st, &fx, true);
    logic(&mut st, HIDDEN);
    let fx = finish(&mut st, &report(0, 4, 0, false));
    answer(&mut st, &fx, true);
    assert_eq!(state_of(&st, 1), None);
    hide_and_show(&mut st);
    assert_eq!(state_of(&st, 1), Some(ScanState::Started));
}

#[test]
fn a_scan_started_by_hand_runs_after_a_stop() {
    let mut st = stopped(2);
    let fx = hide_and_show(&mut st);
    assert_starts_nothing(&st, &fx);
    let plans = due_plans(&st, T0);
    assert_eq!(plans.len(), 1);
    let fx = tell(&mut st, SitemapMsg::SweepThenBuild(plans));
    assert!(st.sitemap.sweep.is_active());
    if !scans(&fx) {
        assert!(scans(&answer(&mut st, &fx, true)));
    }
    assert!(st.scan.is_scanning(&dev(1)));
}

/// Hiding to the tray still draws the screen once, after the logic said the window is hidden.
#[test]
fn a_frame_drawn_after_the_window_hid_starts_no_visit() {
    let mut st = ptz(1);
    tell(&mut st, SitemapMsg::ScansLoaded(records(&[])));
    update(&mut st, Msg::OpenMap);
    // The visit ended before, or the window hides before the screen was drawn at all.
    logic(&mut st, HIDDEN);
    let fx = ui(&mut st);
    assert!(fx.is_empty(), "{fx:?}");
    assert_eq!(st.sitemap.visit, Visit::Away);
    assert_eq!(state_of(&st, 0), None);

    logic(&mut st, Window::default());
    let fx = ui(&mut st);
    assert!(saved(&fx).is_some(), "{fx:?}");
    logic(&mut st, HIDDEN);
    let fx = ui(&mut st);
    assert!(fx.is_empty(), "the visit is over: {fx:?}");
}
