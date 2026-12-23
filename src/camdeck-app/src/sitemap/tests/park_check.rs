//! What a scan that ended without a proven return means for the next opening of the Map.

use camdeck_pano::manifest::Outcome;

use super::auto_scan::T0;
use super::auto_scan_pass::scanning;
use super::auto_scan_start::{answer, of, saved, send, show};
use super::recovery::{restart, sent};
use super::sweep::{finish, report};
use super::*;
use crate::sitemap::scan_record::ScanState;
use crate::state::scan::{AbortReason, ScanReport};

/// The report of a scan the closing app cut short before its picture could be checked.
fn cut_short(home_answered: bool) -> ScanReport {
    ScanReport {
        outcome: Outcome::Aborted,
        abort_reason: Some(AbortReason::Shutdown),
        stitch: None,
        parked: if home_answered { None } else { Some(false) },
        home_answered,
        ..report(0, 4, 0, false)
    }
}

/// The app after a scan that ended with `rep`, and what the disk was told.
fn ended(rep: &ScanReport) -> AppState {
    let mut st = scanning(1);
    finish(&mut st, rep);
    st
}

#[test]
fn an_answered_way_home_is_the_one_try_after_a_cancelled_scan() {
    let st = ended(&cut_short(true));
    let left = of(&st, 0).expect("a record");
    assert_eq!(left.state, ScanState::Interrupted);
    assert_eq!((left.parked, left.home_settled), (None, true));

    let (_, fx) = restart(&st);
    assert_eq!(sent(&fx), []);
}

#[test]
fn a_failed_way_home_is_tried_once_at_the_next_opening() {
    let st = ended(&cut_short(false));
    let left = of(&st, 0).expect("a record");
    assert_eq!((left.parked, left.home_settled), (Some(false), false));

    let (mut next, fx) = restart(&st);
    assert!(saved(&fx).is_some(), "the try is on the disk first");
    let fx = answer(&mut next, &fx, true);
    assert_eq!(sent(&fx).len(), 1);
    assert_eq!(sent(&restart(&next).1), [], "one try");
}

#[test]
fn a_manual_move_after_a_cancelled_scan_is_not_undone() {
    let mut st = ended(&cut_short(true));
    let away = PtzCmd::Goto(camdeck_core::ids::PresetId::new("2"));
    crate::state::update(&mut st, Msg::Ptz(dev(0), away));
    send(&mut st, SitemapMsg::MapHidden, T0);
    assert_eq!(sent(&show(&mut st, T0)), []);
    assert_eq!(sent(&restart(&st).1), [], "nor after a restart");
}

#[test]
fn the_record_keeps_what_the_picture_said() {
    for parked in [Some(true), Some(false), None] {
        let rep = ScanReport {
            parked,
            ..report(0, 4, 0, false)
        };
        let done = of(&ended(&rep), 0).expect("a record");
        assert_eq!((done.state, done.parked), (ScanState::Done, parked));
    }
}
