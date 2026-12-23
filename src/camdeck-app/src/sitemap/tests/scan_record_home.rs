//! Whether a scan that was cut short leaves a camera that has to go home.

use camdeck_pano::manifest::Outcome;

use super::auto_scan::T0;
use super::auto_scan_pass::scanning;
use super::auto_scan_start::{answer, of, saved};
use super::recovery::{restart, sent};
use super::sweep::report;
use super::*;
use crate::sitemap::sweep::scan_finished;
use crate::state::scan::{AbortReason, ScanController, ScanReport};

/// The app closed during the scan after `moves` moves, and no return was answered.
fn cut_short(moves: u32) -> AppState {
    let mut st = scanning(1);
    let end = ScanReport {
        outcome: Outcome::Aborted,
        abort_reason: Some(AbortReason::Shutdown),
        moves,
        parked: None,
        home_answered: false,
        ..report(0, 0, 0, false)
    };
    st.scan.controller = ScanController::default();
    // At the time of the restart, so no new scan is due then.
    let tick = Instant::now();
    scan_finished(&mut st, &end, Now { tick, unix: T0 });
    let record = of(&st, 0).expect("a record");
    assert_eq!(
        (record.state, record.moves),
        (ScanState::Interrupted, moves)
    );
    st
}

#[test]
fn an_interrupted_scan_that_never_moved_sends_nothing_home() {
    let (_, fx) = restart(&cut_short(0));
    assert!(saved(&fx).is_none() && sent(&fx).is_empty(), "{fx:?}");
}

#[test]
fn an_interrupted_scan_that_moved_sends_the_camera_home() {
    for moves in [1, 4] {
        let st = cut_short(moves);
        let home = of(&st, 0).and_then(|r| r.home).expect("a home");
        let (mut next, fx) = restart(&st);
        let fx = answer(&mut next, &fx, true);
        assert_eq!(sent(&fx), [(dev(0), home.as_str().to_owned())], "{moves}");
    }
}
