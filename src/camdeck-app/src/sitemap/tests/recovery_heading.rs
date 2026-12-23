//! The heading on the map while a camera is sent home after a crash: nobody knows where it looks
//! until its return is confirmed.

use camdeck_sitemap::facing::Facing;
use camdeck_sitemap::model::Opened;

use super::auto_scan::{T0, ptz, record, records};
use super::auto_scan_start::{answer, send, show};
use super::recovery::{acknowledge, crashed, sent};
use super::*;

/// The next session: the map and the scan record come from their files.
fn next_session(last: ScanRecord) -> (AppState, Vec<Effect>) {
    let mut built = state_with(1);
    let file = solved_site(&mut built, 1);
    let mut st = ptz(1);
    let opened = Opened {
        file,
        read_only: false,
    };
    run(&mut st, SitemapMsg::Loaded(Some(Box::new(opened))));
    show(&mut st, T0);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(records(&[(0, last)])), T0);
    (st, fx)
}

fn heading(st: &AppState) -> Facing {
    facings(&st.sitemap)[&known_view(st, 0)]
}

/// The map hears of the commands in `fx`, as the app tells it before they run.
fn observed(st: &mut AppState, fx: &[Effect]) {
    for effect in fx {
        observe_at(st, effect, Instant::now());
    }
}

#[test]
fn the_heading_stays_unknown_after_a_send_home() {
    let (st, _) = next_session(record(ScanState::Done, T0, 1));
    assert_ne!(heading(&st), Facing::Unknown, "a confirmed return");

    let (mut st, fx) = next_session(crashed());
    assert_eq!(heading(&st), Facing::Unknown, "cut off by the crash");
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx).len(), 1);
    observed(&mut st, &fx);
    assert_eq!(heading(&st), Facing::Unknown, "on its way");
    acknowledge(&mut st, &fx);
    assert_eq!(heading(&st), Facing::Unknown, "the answer is no proof");

    let stop = crate::state::update(&mut st, Msg::Ptz(dev(0), PtzCmd::Stop));
    observed(&mut st, &stop);
    assert_eq!(heading(&st), Facing::Unknown, "stopped midway");
}

#[test]
fn a_stop_while_the_send_home_is_on_its_way_leaves_the_heading_unknown() {
    let (mut st, fx) = next_session(crashed());
    let fx = answer(&mut st, &fx, true);
    observed(&mut st, &fx);
    let stop = crate::state::update(&mut st, Msg::Ptz(dev(0), PtzCmd::Stop));
    observed(&mut st, &stop);
    acknowledge(&mut st, &fx);
    assert_eq!(heading(&st), Facing::Unknown);
}
