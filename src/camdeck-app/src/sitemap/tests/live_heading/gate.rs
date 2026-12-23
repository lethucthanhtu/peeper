//! When the map may look at all: only while the Map is seen and nothing else uses the cameras.

use super::*;
use crate::build3d::Build3dState;
use crate::eco::Window;
use crate::sitemap::auto_scan::due_plans;
use crate::sitemap::tests::recovery::crashed;
use crate::state::pan_measure::MeasureMsg;
use crate::state::scan::{ScanController, ScanEvent, ScanOrigin, ScanPlan, reduce_at};
use crate::state::window_msgs;

/// The scan of a camera that was never scanned.
fn first_scan() -> (DeviceId, ScanPlan) {
    let mut st = ptz_cameras(1);
    update(&mut st, SitemapMsg::ScansLoaded(records(&[])));
    due_plans(&st, T0).remove(0)
}

fn eco(st: &mut AppState) {
    st.settings.eco = true;
}

fn build(st: &mut AppState) {
    update(st, SitemapMsg::StartBuild);
    assert!(st.sitemap.build.is_busy());
}

fn build_3d(st: &mut AppState) {
    st.sitemap.build3d.state = Build3dState::Starting;
}

fn measure(st: &mut AppState) {
    st.presets.entry(dev(0)).or_default();
    crate::state::update(st, Msg::PanMeasure(MeasureMsg::Start(dev(0))));
    assert!(st.pan_measure.running.is_some());
}

fn scan(st: &mut AppState) {
    st.scan.approved = true;
    let (device, plan) = first_scan();
    let start = ScanEvent::Start {
        device,
        plan,
        origin: ScanOrigin::Dialog,
    };
    reduce_at(st, start, Instant::now());
    assert!(st.scan.controller.is_active() && !st.sitemap.sweep.is_active());
}

/// A sweep alone, between two of its scans.
fn sweep(st: &mut AppState) {
    update(st, SitemapMsg::SweepThenBuild(vec![first_scan()]));
    st.scan.controller = ScanController::default();
    assert!(st.sitemap.sweep.is_active());
}

fn send_home(st: &mut AppState) {
    let interrupted = ScanRecord {
        state: ScanState::Interrupted,
        ..crashed()
    };
    st.sitemap.scans = Default::default();
    update(st, SitemapMsg::ScansLoaded(records(&[(0, interrupted)])));
    assert!(st.sitemap.recovery.is_busy());
}

fn window_away(st: &mut AppState) {
    st.window_away = true;
}

fn map_hidden(st: &mut AppState) {
    st.map_hidden = true;
}

type Begin = fn(&mut AppState);

const HOLDS: [(&str, Begin); 9] = [
    ("eco", eco),
    ("window away", window_away),
    ("map hidden", map_hidden),
    ("build", build),
    ("3D build", build_3d),
    ("measurement", measure),
    ("scan", scan),
    ("sweep", sweep),
    ("send-home", send_home),
];

#[test]
fn whatever_else_begins_ends_the_job_and_drops_its_answer() {
    for (what, begin) in HOLDS {
        let (mut map, look) = one();
        begin(&mut map.st);
        assert!(map.wake.take().is_some(), "{what}");
        map.send(5, SitemapMsg::LiveWake(0));
        assert!(look.stop.is_set(), "{what}: the job goes on");
        map.answer(6, &look, fix(77.0));
        assert_ne!(map.drawn_turn(6), Some(77.0), "{what}");
    }
}

#[test]
fn an_answer_that_is_the_first_message_since_something_else_began_is_dropped() {
    for (what, begin) in HOLDS {
        let (mut map, look) = one();
        begin(&mut map.st);
        map.answer(1, &look, fix(77.0));
        assert_ne!(map.drawn_turn(1), Some(77.0), "{what}");
    }
}

#[test]
fn whatever_else_runs_starts_no_job() {
    for (what, begin) in HOLDS {
        let (mut map, look) = one();
        map.answer(0, &look, fix(5.0));
        begin(&mut map.st);
        assert!(map.wake(70).is_none(), "{what}");
    }
}

#[test]
fn looking_goes_on_once_eco_is_off_again() {
    let (mut map, look) = one();
    eco(&mut map.st);
    assert!(map.wake(5).is_none());
    assert!(look.stop.is_set());
    map.st.settings.eco = false;
    assert!(map.wake(10).is_some());
}

/// The scan's own effects run right after the message that asked for them, so the stream has to
/// be told before the first one.
#[test]
fn the_job_ends_before_the_first_effect_of_a_scan_runs() {
    let (mut map, look) = one();
    scan(&mut map.st);
    let now = map.tick(1);
    let save = Effect::Sitemap(SitemapEffect::Load);
    observe_at(&mut map.st, &save, now);
    assert!(look.stop.is_set());
}

#[test]
fn a_message_ends_the_job_before_it_is_handled() {
    let (mut map, look) = one();
    map.send(1, SitemapMsg::StartBuild);
    assert!(look.stop.is_set());
}

#[test]
fn leaving_the_map_ends_the_job_and_the_timer() {
    let (mut map, look) = one();
    let fx = map.send(1, SitemapMsg::MapHidden);
    assert!(look.stop.is_set());
    let old = map.wake.expect("the timer of that visit");
    assert!(fx.is_empty(), "{fx:?}");
    assert!(map.send(5, SitemapMsg::LiveWake(old)).is_empty());
}

#[test]
fn a_closed_map_asks_for_nothing() {
    let mut map = closed(&[confirmed()]);
    let fx = map.send(0, SitemapMsg::LiveWake(1));
    assert!(fx.is_empty(), "{fx:?}");
}

/// One pass of the app's logic with the window hidden.
#[test]
fn hiding_the_window_ends_the_job() {
    let (mut map, look) = one();
    map.st.map_open = true;
    let hidden = Window {
        hidden: true,
        unfocused: true,
    };
    for m in window_msgs(hidden) {
        crate::state::update(&mut map.st, m);
    }
    assert!(look.stop.is_set());
}

/// Stop holds what moves a camera, and looking moves none.
#[test]
fn the_stop_of_the_map_does_not_hold_the_looking() {
    let (mut map, look) = one();
    map.st.map_open = true;
    crate::state::update(&mut map.st, Msg::Sitemap(SitemapMsg::CancelBuild));
    assert!(map.st.map_stopped);
    assert!(!look.stop.is_set());
    map.answer(1, &look, fix(5.0));
    assert_eq!(map.drawn_turn(1), Some(5.0));
    assert_due(&mut map, 61);
}

#[test]
fn looking_never_moves_a_camera() {
    let (mut map, look) = open(&[not_confirmed(), confirmed()]);
    let mut look = look.expect("a look");
    for (at, found) in [
        (700, fix(40.0)),
        (1400, Found::NotNow),
        (2100, Found::Never),
        (2800, fix(0.0)),
    ] {
        let fx = map.answer(at - 1, &look, found);
        let moves = |e: &Effect| !matches!(e, Effect::Sitemap(e) if !moves_a_camera(e));
        assert!(!fx.iter().any(moves), "{fx:?}");
        look = look_of(&fx)
            .or_else(|| map.wake(at + 60))
            .expect("the next look");
    }
}

#[test]
fn turning_eco_on_ends_the_job_with_its_own_message() {
    let (mut map, look) = one();
    for effect in crate::state::update(&mut map.st, Msg::SetEco(true)) {
        crate::sitemap::observe(&mut map.st, &effect);
    }
    assert!(look.stop.is_set());
}
