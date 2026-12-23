//! What the map's own pass does when a scan ends: the record it leaves, whether the next camera
//! is scanned and whether the still build runs.

use camdeck_pano::manifest::Outcome;

use super::auto_scan::T0;
use super::auto_scan_start::{abort, answer, of, open, saved, send, show};
use super::sweep::{finish, grabs, report, scans, wind_down};
use super::*;
use crate::sitemap::sweep::Fallback;
use crate::state::scan::{AbortReason, ScanEvent, ScanReport, StartError, reduce_at};

/// A pass over `n` cameras whose first scan is running.
pub(super) fn scanning(n: u8) -> AppState {
    let (mut st, fx) = open(n, &[]);
    answer(&mut st, &fx, true);
    assert!(st.scan.is_scanning(&dev(0)));
    st
}

fn state_of(st: &AppState, n: u8) -> Option<ScanState> {
    of(st, n).map(|r| r.state)
}

/// The next camera's `Started` record is being written, and no build runs.
fn assert_goes_on(st: &AppState, fx: &[Effect]) {
    assert_eq!(state_of(st, 1), Some(ScanState::Started));
    assert!(st.sitemap.sweep.is_active());
    assert_eq!(grabs(fx), 0, "{fx:?}");
}

/// The pass is over, the second camera was left alone and the still build runs.
fn assert_ends_with_a_build(st: &AppState, fx: &[Effect]) {
    assert_eq!(state_of(st, 1), None);
    assert!(!st.sitemap.sweep.is_active());
    assert_eq!(grabs(fx), 2, "{fx:?}");
}

#[test]
fn a_done_scan_goes_on_and_the_last_one_builds() {
    let mut st = scanning(2);
    let fx = finish(&mut st, &report(0, 4, 0, false));
    let done = of(&st, 0).expect("a record");
    assert_eq!((done.state, done.attempts), (ScanState::Done, 1));
    assert_eq!((done.moves, done.parked), (4, Some(true)));
    assert_goes_on(&st, &fx);
    answer(&mut st, &fx, true);
    assert!(st.scan.is_scanning(&dev(1)));
    let fx = finish(&mut st, &report(1, 4, 0, false));
    assert_eq!(saved(&fx).expect("a save").0.0.len(), 2);
    assert_eq!(grabs(&fx), 2);
    assert_eq!(st.sitemap.sweep.note(), None);
}

#[test]
fn an_older_save_answer_does_not_start_the_next_camera() {
    let mut st = scanning(2);
    let fx = finish(&mut st, &report(0, 4, 0, false));
    // One step holds two saves: the finished record, then the next camera's `Started` record.
    let tickets: Vec<u64> = fx
        .iter()
        .filter_map(|e| match e {
            Effect::Sitemap(SitemapEffect::SaveScans { ticket, .. }) => Some(*ticket),
            _ => None,
        })
        .collect();
    let [finished, started] = tickets[..] else {
        panic!("two saves expected: {fx:?}");
    };
    assert!(finished < started);

    let late = send(
        &mut st,
        SitemapMsg::ScansSaved {
            ticket: finished,
            ok: true,
        },
        T0,
    );
    assert!(!scans(&late), "{late:?}");
    assert!(
        !st.scan.is_scanning(&dev(1)),
        "camera 2 waits for its own record"
    );

    let go = send(
        &mut st,
        SitemapMsg::ScansSaved {
            ticket: started,
            ok: true,
        },
        T0,
    );
    assert!(scans(&go), "{go:?}");
    assert!(st.scan.is_scanning(&dev(1)));
}

#[test]
fn a_done_scan_without_a_usable_picture_is_still_done() {
    let mut st = scanning(2);
    let mut rep = report(0, 4, 0, false);
    rep.stitch = None;
    let fx = finish(&mut st, &rep);
    assert_eq!(state_of(&st, 0), Some(ScanState::Done));
    assert_goes_on(&st, &fx);
}

#[test]
fn a_failed_scan_goes_on() {
    let mut st = scanning(2);
    let rep = ScanReport {
        outcome: Outcome::Failed,
        parked: Some(false),
        home_answered: false,
        ..report(0, 4, 0, false)
    };
    let fx = finish(&mut st, &rep);
    let failed = of(&st, 0).expect("a record");
    assert_eq!(failed.state, ScanState::Failed);
    assert_eq!(failed.parked, Some(false));
    assert_goes_on(&st, &fx);
}

#[test]
fn a_technical_abort_goes_on() {
    let mut st = scanning(2);
    let fx = abort(&mut st, AbortReason::StreamLost);
    assert_eq!(state_of(&st, 0), Some(ScanState::Failed));
    assert_goes_on(&st, &fx);
}

#[test]
fn the_tile_banners_stop_declines_and_ends() {
    let mut st = scanning(2);
    let mut fx = reduce_at(&mut st, ScanEvent::Stop, Instant::now());
    fx.extend(wind_down(&mut st));
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
    assert_ends_with_a_build(&st, &fx);
}

#[test]
fn cancel_on_the_map_declines_and_ends() {
    let mut st = scanning(2);
    let fx = send(&mut st, SitemapMsg::CancelBuild, T0);
    assert_eq!(grabs(&fx), 0, "the camera goes home first");
    let fx = wind_down(&mut st);
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
    assert_ends_with_a_build(&st, &fx);
    st.sitemap.build = Default::default();
    assert!(show(&mut st, T0).is_empty(), "nothing starts again");
}

#[test]
fn moving_the_scanned_camera_declines_and_ends() {
    let mut st = scanning(2);
    let why = AbortReason::UserMove {
        same_camera: true,
        moves_camera: true,
    };
    let fx = abort(&mut st, why);
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
    assert_ends_with_a_build(&st, &fx);
}

#[test]
fn moving_another_camera_fails_and_ends() {
    let mut st = scanning(2);
    let why = AbortReason::UserMove {
        same_camera: false,
        moves_camera: true,
    };
    let fx = abort(&mut st, why);
    assert_eq!(state_of(&st, 0), Some(ScanState::Failed));
    assert_ends_with_a_build(&st, &fx);
}

#[test]
fn closing_the_app_interrupts_and_builds_nothing() {
    let mut st = scanning(2);
    let fx = reduce_at(&mut st, ScanEvent::Shutdown, Instant::now());
    assert_eq!(state_of(&st, 0), Some(ScanState::Interrupted));
    assert!(saved(&fx).is_some(), "{fx:?}");
    assert_eq!(state_of(&st, 1), None);
    assert!(!st.sitemap.sweep.is_active());
    assert_eq!(grabs(&fx), 0);
}

#[test]
fn closing_the_app_after_cancel_keeps_the_owners_no() {
    let mut st = scanning(2);
    send(&mut st, SitemapMsg::CancelBuild, T0);
    let mut fx = reduce_at(&mut st, ScanEvent::Shutdown, Instant::now());
    fx.extend(wind_down(&mut st));
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
    assert_eq!(state_of(&st, 1), None);
    assert!(!st.sitemap.sweep.is_active());
}

#[test]
fn leaving_the_map_lets_the_scan_finish_and_starts_no_other() {
    let mut st = scanning(2);
    let fx = send(&mut st, SitemapMsg::MapHidden, T0);
    assert!(fx.is_empty(), "{fx:?}");
    assert!(st.scan.is_scanning(&dev(0)));
    let fx = finish(&mut st, &report(0, 4, 0, false));
    assert_eq!(state_of(&st, 0), Some(ScanState::Done));
    assert_ends_with_a_build(&st, &fx);
}

#[test]
fn a_camera_refused_for_the_budget_is_due_at_the_next_opening() {
    let (mut st, mut fx) = open(3, &[]);
    for i in 0..2 {
        answer(&mut st, &fx, true);
        assert!(st.scan.is_scanning(&dev(i)));
        fx = finish(&mut st, &report(i, 4, 0, false));
    }
    super::sweep::spend_budget(&mut st);
    let fx = answer(&mut st, &fx, true);
    assert!(!scans(&fx), "{fx:?}");
    assert_eq!(of(&st, 2), None);
    assert_eq!(saved(&fx).expect("a save").0.0.len(), 2);
    assert_eq!(grabs(&fx), 3);
    assert_eq!(
        st.sitemap.sweep.note(),
        Some(Fallback::Refused(StartError::BudgetExhausted))
    );

    st.sitemap.build = Default::default();
    assert!(show(&mut st, T0).is_empty(), "one pass for each opening");
    send(&mut st, SitemapMsg::MapHidden, T0);
    show(&mut st, T0);
    assert_eq!(state_of(&st, 2), Some(ScanState::Started));
}
