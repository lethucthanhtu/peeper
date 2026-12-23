//! The heading after a panorama scan: unknown while the camera's return is not confirmed, and
//! what makes it known again (ADR-0078 section 4). No camera is involved.

use camdeck_pano::manifest::Outcome;
use camdeck_sitemap::model::Opened;
use camdeck_sitemap::pose_watch::SETTLE_TIMEOUT;

use super::super::sweep::{finish, report};
use super::*;
use crate::sitemap::scan_record::{ScanRecord, ScanRecords, ScanState};
use crate::state::scan::make_scannable;

mod stopped;

/// The record of a scan with `moves` moves that ended as `state`.
fn record(state: ScanState, moves: u32, parked: Option<bool>) -> ScanRecord {
    ScanRecord {
        state,
        at: 1_800_000_000,
        attempts: 1,
        moves,
        parked,
        home: None,
        home_settled: false,
    }
}

fn lost_record() -> ScanRecord {
    record(ScanState::Failed, 3, Some(false))
}

/// The first saved preset of the camera is preset 1.
fn built_ptz() -> AppState {
    let mut st = built();
    make_scannable(&mut st, &dev(0));
    st
}

/// The app was restarted: the map and the scan record come from their files.
fn restarted(last: ScanRecord) -> AppState {
    let mut st = opened();
    read_records(&mut st, Some(last));
    st
}

/// The app was restarted and has read the map, but not the scan records yet.
fn opened() -> AppState {
    let opened = Opened {
        file: built().sitemap.site.expect("a map"),
        read_only: false,
    };
    let mut st = state_with(1);
    make_scannable(&mut st, &dev(0));
    run(&mut st, SitemapMsg::Loaded(Some(Box::new(opened))));
    st
}

fn read_records(st: &mut AppState, last: Option<ScanRecord>) {
    let file = ScanRecords(last.into_iter().map(|r| (key(0), r)).collect());
    run(st, SitemapMsg::ScansLoaded(file));
}

fn set_record(st: &mut AppState, now: ScanRecord) {
    let _ = st.sitemap.scans.set(key(0), Some(now));
}

/// The scan sends the camera back to `home`.
fn park(home: &str) -> Effect {
    Effect::Scan(ScanEffect::Park {
        seq: 1,
        device: dev(0),
        home: PresetId::new(home),
        fire_and_forget: false,
    })
}

/// The scan moves the camera and sends it home; `parked` comes later, with the record.
fn scan_moves(st: &mut AppState) {
    let step = Effect::Scan(ScanEffect::Move {
        seq: 1,
        device: dev(0),
        step: ScanStep::Preset(PresetId::new("2")),
    });
    for fx in [step, park("1")] {
        observe_at(st, &fx, long_ago());
    }
}

/// A time after which every move has settled by now.
fn long_ago() -> Instant {
    Instant::now()
        .checked_sub(SETTLE_TIMEOUT)
        .expect("the clock runs for longer than a move settles")
}

fn goto(st: &mut AppState, preset: &str, at: Instant) {
    observe_at(st, &ptz(0, PtzCmd::Goto(PresetId::new(preset))), at);
}

/// The map knows preset `slot`, `turn` degrees clockwise from the home heading.
fn place_preset(st: &mut AppState, slot: u8, turn: f32) {
    let site = st.sitemap.site.as_mut().expect("a map");
    let mut there = site.cameras.values().next().expect("a camera").clone();
    there.yaw_deg.value += turn;
    let camera = key(0);
    let view = View::Preset(slot);
    site.cameras.insert(ViewKey { camera, view }, there);
}

fn faces_home(st: &AppState) -> bool {
    facing_of(st).heading().is_some_and(|h| {
        h.source == FacingSource::Stored && (h.yaw_deg - stored_yaw(st)).abs() < 0.01
    })
}

#[test]
fn an_unconfirmed_return_makes_the_heading_unknown_after_a_restart() {
    for last in [
        record(ScanState::Failed, 3, Some(false)),
        record(ScanState::Done, 3, None),
        record(ScanState::Declined, 1, None),
        record(ScanState::Interrupted, 2, None),
        record(ScanState::Started, 0, None),
    ] {
        assert_eq!(
            facing_of(&restarted(last.clone())),
            Facing::Unknown,
            "{last:?}"
        );
    }
}

#[test]
fn a_confirmed_return_or_a_scan_without_moves_keeps_the_home_heading() {
    for last in [
        record(ScanState::Done, 3, Some(true)),
        record(ScanState::Failed, 0, None),
        record(ScanState::Failed, 0, Some(false)),
    ] {
        assert!(faces_home(&restarted(last.clone())), "{last:?}");
    }
}

#[test]
fn a_scan_that_confirms_its_return_gives_the_home_heading_again() {
    let mut st = built_ptz();
    scan_moves(&mut st);
    assert_eq!(facing_of(&st), Facing::Unknown, "sending it is no proof");
    set_record(&mut st, record(ScanState::Done, 4, Some(true)));
    assert!(faces_home(&st));
}

#[test]
fn an_older_confirmed_return_says_nothing_about_the_running_scan() {
    let mut st = built_ptz();
    set_record(&mut st, record(ScanState::Done, 4, Some(true)));
    scan_moves(&mut st);
    assert_eq!(facing_of(&st), Facing::Unknown);
}

#[test]
fn a_scan_with_an_unconfirmed_return_stays_unknown_through_the_build_after_it() {
    let mut st = built_ptz();
    scan_moves(&mut st);
    set_record(&mut st, lost_record());
    assert_eq!(facing_of(&st), Facing::Unknown);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert_eq!(facing_of(&st), Facing::Unknown);
}

#[test]
fn a_return_confirmed_later_makes_the_heading_known() {
    let mut st = restarted(lost_record());
    set_record(&mut st, record(ScanState::Failed, 3, Some(true)));
    assert!(faces_home(&st));
}

#[test]
fn a_goto_to_the_home_preset_counts_once_the_move_has_settled() {
    let mut st = restarted(lost_record());
    goto(&mut st, "1", Instant::now());
    assert_eq!(facing_of(&st), Facing::Unknown, "still on its way");
    goto(&mut st, "1", long_ago());
    assert!(faces_home(&st));

    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert!(faces_home(&st), "a build changes nothing about it");
    manual_move(&mut st);
    assert_eq!(facing_of(&st), Facing::Unknown);
}

#[test]
fn a_scan_move_to_the_home_preset_is_no_proof_of_the_return() {
    let mut st = restarted(lost_record());
    scan_moves(&mut st);
    assert_eq!(facing_of(&st), Facing::Unknown);
}

#[test]
fn a_goto_to_another_preset_is_not_taken_for_home() {
    let mut st = restarted(lost_record());
    goto(&mut st, "2", long_ago());
    pan(&mut st, 0.3);
    pan(&mut st, 0.6);
    assert_eq!(facing_of(&st), Facing::Unknown);
}

#[test]
fn a_goto_to_another_preset_uses_the_heading_the_map_has_for_it() {
    let mut st = restarted(lost_record());
    place_preset(&mut st, 2, 70.0);
    goto(&mut st, "2", Instant::now());
    assert_eq!(facing_of(&st), Facing::Unknown, "still on its way");
    goto(&mut st, "2", long_ago());
    let f = facing_of(&st);
    assert_eq!(f.heading().map(|h| h.source), Some(FacingSource::Preset(2)));
    assert!((turned(f, stored_yaw(&st)) - 70.0).abs() < 0.01, "{f:?}");
}

#[test]
fn the_home_the_scan_used_counts_before_the_first_saved_preset() {
    let mut st = built_ptz();
    observe_at(&mut st, &park("3"), long_ago());
    set_record(&mut st, lost_record());
    goto(&mut st, "1", long_ago());
    assert_eq!(facing_of(&st), Facing::Unknown);
    goto(&mut st, "3", long_ago());
    assert!(faces_home(&st));
}

#[test]
fn a_pan_with_an_anchor_from_before_the_scan_wins() {
    let mut st = built_ptz();
    read_records(&mut st, None);
    pan(&mut st, 0.0); // the anchor: the stored heading applies
    scan_moves(&mut st);
    set_record(&mut st, lost_record());
    assert_eq!(facing_of(&st), Facing::Unknown);
    pan(&mut st, 0.25);
    let f = facing_of(&st);
    assert_eq!(f.heading().map(|h| h.source), Some(FacingSource::Reported));
    assert!((turned(f, stored_yaw(&st)) - 45.0).abs() < 0.01, "{f:?}");

    set_record(&mut st, record(ScanState::Done, 4, Some(true)));
    let f = facing_of(&st);
    assert_eq!(f.heading().map(|h| h.source), Some(FacingSource::Reported));
}

#[test]
fn a_pan_after_a_restart_with_an_unconfirmed_return_is_no_anchor() {
    let mut st = restarted(lost_record());
    pan(&mut st, 0.3);
    assert_eq!(facing_of(&st), Facing::Unknown);
    pan(&mut st, 0.6);
    assert_eq!(facing_of(&st), Facing::Unknown);

    goto(&mut st, "1", long_ago());
    pan(&mut st, 0.1); // at home: the anchor
    assert!(faces_home(&st));
    pan(&mut st, 0.35);
    let f = facing_of(&st);
    assert!((turned(f, stored_yaw(&st)) - 45.0).abs() < 0.01, "{f:?}");
}

#[test]
fn an_anchor_from_before_the_records_were_read_goes_when_the_return_is_unconfirmed() {
    let mut st = opened();
    pan(&mut st, 0.3);
    read_records(&mut st, Some(lost_record()));
    assert_eq!(facing_of(&st), Facing::Unknown);
    pan(&mut st, 0.6);
    assert_eq!(facing_of(&st), Facing::Unknown);
}

#[test]
fn an_anchor_from_before_the_records_were_read_stays_when_nothing_is_lost() {
    let mut st = opened();
    pan(&mut st, 0.0);
    read_records(&mut st, Some(record(ScanState::Done, 4, Some(true))));
    pan(&mut st, 0.25);
    let f = facing_of(&st);
    assert!((turned(f, stored_yaw(&st)) - 45.0).abs() < 0.01, "{f:?}");
}

#[test]
fn a_stopped_dialog_scan_says_whether_the_camera_is_home() {
    for (parked, home) in [(Some(true), true), (Some(false), false), (None, false)] {
        let mut st = built_ptz();
        read_records(&mut st, None);
        scan_moves(&mut st);
        let mut rep = report(0, 2, 0, false);
        rep.outcome = Outcome::Aborted;
        rep.parked = parked;
        finish(&mut st, &rep);
        assert_eq!(faces_home(&st), home, "{parked:?}");
        assert_eq!(facing_of(&st) == Facing::Unknown, !home, "{parked:?}");
    }
}

#[test]
fn a_new_sweep_keeps_what_the_last_scan_did_to_the_heading() {
    let mut st = built_ptz();
    scan_moves(&mut st);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert_eq!(facing_of(&st), Facing::Unknown);
    run(&mut st, SitemapMsg::StartBuild);
    assert_eq!(facing_of(&st), Facing::Unknown);
}
