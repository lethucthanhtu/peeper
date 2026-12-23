//! What holds a camera that has to go home: Stop, a hidden window, and whatever else uses the
//! cameras, before the try is saved and while it is.

use super::auto_scan::{T0, ptz, record, records, turning};
use super::auto_scan_start::{answer, of, saved, send, show};
use super::recovery::{crashed, sent};
use super::*;
use crate::eco::Window;
use crate::sitemap::auto_scan::due_plans;
use crate::state::pan_measure::MeasureMsg;
use crate::state::scan::{ScanController, ScanEvent, ScanOrigin, reduce_at};
use crate::state::{update, window_msgs};

/// Handles `m` through the whole reducer, which keeps Stop and the hidden window in mind.
fn tell(st: &mut AppState, m: SitemapMsg) -> Vec<Effect> {
    update(st, Msg::Sitemap(m))
}

/// The Map screen tells what the cameras can do.
fn shown(st: &mut AppState) -> Vec<Effect> {
    let caps = st.cameras.iter().map(|c| (c.id.clone(), turning()));
    let caps = caps.collect();
    tell(st, SitemapMsg::MapShown(caps))
}

/// One pass of the app's logic with the window hidden or not.
fn window(st: &mut AppState, hidden: bool) -> Vec<Effect> {
    let window = Window {
        hidden,
        unfocused: hidden,
    };
    let msgs = window_msgs(window).into_iter();
    msgs.flat_map(|m| update(st, m)).collect()
}

/// The Map was opened from the app and the try of its one camera is being saved.
fn saving() -> (AppState, Vec<Effect>) {
    let mut st = ptz(1);
    tell(&mut st, SitemapMsg::ScansLoaded(records(&[(0, crashed())])));
    update(&mut st, Msg::OpenMap);
    let fx = shown(&mut st);
    assert!(saved(&fx).is_some() && st.sitemap.recovery.is_busy());
    (st, fx)
}

/// The camera still has to go home, and nothing is on its way.
fn assert_held(st: &AppState, what: &str) {
    assert!(!st.sitemap.recovery.is_busy(), "{what}");
    assert!(!of(st, 0).expect("a record").home_settled, "{what}");
}

#[test]
fn stop_while_the_try_is_saved_sends_nothing_until_the_map_is_opened_again() {
    let (mut st, fx) = saving();
    tell(&mut st, SitemapMsg::CancelBuild);
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), []);
    assert_held(&st, "stop");

    // The screen tells its cameras again, also after the window was hidden for a while.
    assert!(shown(&mut st).is_empty());
    window(&mut st, true);
    window(&mut st, false);
    assert!(shown(&mut st).is_empty());
    assert_held(&st, "shown after stop");

    update(&mut st, Msg::CloseMap);
    update(&mut st, Msg::OpenMap);
    let fx = shown(&mut st);
    assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1);
}

#[test]
fn a_window_that_hides_while_the_try_is_saved_sends_nothing() {
    let (mut st, fx) = saving();
    let hidden = window(&mut st, true);
    assert_eq!(sent(&answer(&mut st, &fx, true)), []);
    assert_eq!(sent(&answer(&mut st, &hidden, true)), []);
    assert!(shown(&mut st).is_empty(), "a frame drawn after it hid");
    assert_held(&st, "hidden");

    window(&mut st, false);
    let fx = shown(&mut st);
    assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1);
}

/// Two days later the camera may be scanned again.
const LATER: u64 = T0 + 2 * 24 * 60 * 60;

/// Two cameras on a built map; the Map is closed and the records were not read.
fn on_the_map() -> AppState {
    let mut st = ptz(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert!(!st.sitemap.build.is_busy());
    st
}

/// The records are read; the first camera has to go home, the second one is done.
fn read(st: &mut AppState) -> Vec<Effect> {
    let of = [(0, crashed()), (1, record(ScanState::Done, T0, 1))];
    send(st, SitemapMsg::ScansLoaded(records(&of)), T0)
}

fn build(st: &mut AppState) {
    send(st, SitemapMsg::StartBuild, T0);
    assert!(st.sitemap.build.is_busy());
}

fn measure(st: &mut AppState) {
    update(st, Msg::PanMeasure(MeasureMsg::Start(dev(0))));
    assert!(st.pan_measure.is_measuring(&dev(0)));
}

fn scan_from_the_dialog(st: &mut AppState) {
    st.scan.approved = true;
    let (device, plan) = due_plans(st, LATER).pop().expect("a due camera");
    let start = ScanEvent::Start {
        device,
        plan,
        origin: ScanOrigin::Dialog,
    };
    reduce_at(st, start, Instant::now());
    assert!(st.scan.controller.is_active() && !st.sitemap.sweep.is_active());
}

/// A sweep whose scan just ended. The app never shows this state between two messages; it pins
/// that the sweep alone holds the camera too.
fn sweep(st: &mut AppState) {
    let plans = due_plans(st, LATER);
    send(st, SitemapMsg::SweepThenBuild(plans), T0);
    st.scan.controller = ScanController::default();
    assert!(st.sitemap.sweep.is_active());
}

/// Starts something that uses the cameras.
type Begin = fn(&mut AppState);

#[test]
fn a_build_or_a_measurement_that_starts_while_the_try_is_saved_holds_it() {
    let both: [(&str, Begin); 2] = [("build", build), ("measurement", measure)];
    for (what, begin) in both {
        let mut st = on_the_map();
        show(&mut st, T0);
        let fx = read(&mut st);
        begin(&mut st);
        let fx = answer(&mut st, &fx, true);
        assert_eq!(sent(&fx), [], "{what}");
        assert_held(&st, what);

        // It is over: the next opening sends the camera home.
        st.sitemap.build = Default::default();
        st.pan_measure.running = None;
        send(&mut st, SitemapMsg::MapHidden, T0);
        let fx = show(&mut st, T0);
        assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1, "{what}");
    }
}

#[test]
fn whatever_uses_the_cameras_when_the_map_opens_holds_it() {
    let all: [(&str, Begin); 4] = [
        ("build", build),
        ("measurement", measure),
        ("scan", scan_from_the_dialog),
        ("sweep", sweep),
    ];
    for (what, begin) in all {
        let mut st = on_the_map();
        read(&mut st);
        begin(&mut st);
        let fx = show(&mut st, T0);
        assert!(saved(&fx).is_none(), "{what}: {fx:?}");
        assert_held(&st, what);
    }
}
