//! "Auto-turn to scan" (ADR-0088): off starts no scan and stops the one the Map began, a scan the
//! owner started goes on, a camera that a crash left turned away still goes home, and nothing that
//! was collected is deleted.

use camdeck_config::model::MapConfig;

use super::auto_scan::{T0, ptz, record, records};
use super::auto_scan_start::{answer, of, open, saved, send, show};
use super::auto_scan_stop::{opened, state_of, tell, ui};
use super::recovery::{acknowledge, crashed, sent};
use super::sweep::{finish, report, scans, wind_down};
use super::*;
use crate::sitemap::auto_scan::due_plans;
use crate::state::scan::{ScanEvent, ScanOrigin};
use crate::state::update;

/// The owner flips the switch in Settings.
pub(super) fn switch(st: &mut AppState, auto_scan: bool) -> Vec<Effect> {
    update(
        st,
        Msg::SetMapConfig(MapConfig {
            auto_scan,
            ..MapConfig::default()
        }),
    )
}

/// `n` due cameras whose records are read, with the switch off and the Map closed.
pub(super) fn switched_off(n: u8) -> AppState {
    let mut st = ptz(n);
    st.settings.map.auto_scan = false;
    tell(&mut st, SitemapMsg::ScansLoaded(records(&[])));
    st
}

/// The first of `n` cameras turns for the Map, and its record is on the disk.
pub(super) fn turning_first(n: u8) -> AppState {
    let (mut st, fx) = opened(n);
    assert!(scans(&answer(&mut st, &fx, true)));
    assert!(st.scan.is_scanning(&dev(0)));
    st
}

pub(super) fn is_save_config(fx: &[Effect]) -> bool {
    matches!(fx, [Effect::SaveConfig])
}

#[test]
fn off_the_open_map_scans_nothing_and_leaves_the_records_alone() {
    let mut st = ptz(2);
    st.settings.map.auto_scan = false;
    show(&mut st, T0);
    let old = record(ScanState::Failed, T0 - 80_000, 1);
    let kept = records(&[(0, old)]);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(kept.clone()), T0);
    assert_eq!(due_plans(&st, T0).len(), 2, "both are due");
    assert!(!scans(&fx) && saved(&fx).is_none(), "{fx:?}");
    assert!(!st.sitemap.sweep.is_active());
    assert_eq!(st.sitemap.visit, Visit::Open, "the pass is still to come");
    assert_eq!(st.sitemap.scans.records(), Some(&kept));
}

#[test]
fn off_a_camera_left_turned_away_still_goes_home_and_is_not_scanned() {
    let mut st = ptz(2);
    st.settings.map.auto_scan = false;
    show(&mut st, T0);
    let left = records(&[(0, crashed())]);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(left), T0);
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), [(dev(0), "3".to_owned())]);
    let fx = acknowledge(&mut st, &fx);
    assert!(!scans(&fx) && saved(&fx).is_none(), "{fx:?}");
    assert_eq!(of(&st, 1), None, "the second camera was due");
}

#[test]
fn switching_off_while_a_camera_goes_home_does_not_hold_it_back() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    assert!(is_save_config(&switch(&mut st, false)));
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx).len(), 1, "{fx:?}");
}

#[test]
fn switching_off_stops_the_scan_of_the_map_and_the_rest_of_its_pass() {
    let mut st = turning_first(2);
    let fx = switch(&mut st, false);
    assert!(matches!(fx[0], Effect::SaveConfig), "{fx:?}");
    let fx = wind_down(&mut st);
    assert!(!st.scan.is_scanning(&dev(0)), "it went home");
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
    answer(&mut st, &fx, true);
    assert!(!st.sitemap.sweep.is_active());
    assert_eq!(state_of(&st, 1), None, "never tried");
}

#[test]
fn switching_off_after_the_map_closed_stops_the_scan_that_goes_on() {
    let mut st = turning_first(1);
    update(&mut st, Msg::CloseMap);
    assert!(st.scan.is_scanning(&dev(0)));
    switch(&mut st, false);
    wind_down(&mut st);
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
}

#[test]
fn switching_off_before_the_first_move_puts_the_last_record_back() {
    let old = record(ScanState::Failed, T0 - 80_000, 1);
    let (mut st, asked) = open(1, &[(0, old.clone())]);
    assert_eq!(state_of(&st, 0), Some(ScanState::Started));
    let fx = switch(&mut st, false);
    assert!(!scans(&fx), "{fx:?}");
    assert_eq!(of(&st, 0), Some(old));
    assert!(!scans(&answer(&mut st, &asked, true)), "the late answer");
    assert!(!st.scan.is_scanning(&dev(0)));
}

#[test]
fn switching_off_leaves_a_sweep_of_the_owner_alone() {
    let mut st = switched_off(2);
    st.settings.map.auto_scan = true;
    let plans = due_plans(&st, T0);
    assert!(scans(&tell(&mut st, SitemapMsg::SweepThenBuild(plans))));
    assert!(is_save_config(&switch(&mut st, false)));
    assert!(st.scan.is_scanning(&dev(0)));
    finish(&mut st, &report(0, 4, 0, false));
    assert!(st.scan.is_scanning(&dev(1)), "the sweep goes on");
}

#[test]
fn off_the_owner_can_still_start_a_sweep() {
    let mut st = switched_off(1);
    let plans = due_plans(&st, T0);
    assert!(scans(&tell(&mut st, SitemapMsg::SweepThenBuild(plans))));
}

/// The pass of the Map ended before; the scan that runs now is the owner's.
#[test]
fn switching_off_leaves_a_scan_of_the_dialog_alone() {
    let (mut st, fx) = opened(1);
    // Taken before the first scan is on record: a finished camera is not due.
    let plan = {
        let mut fresh = st.clone();
        tell(&mut fresh, SitemapMsg::ScansLoaded(records(&[])));
        due_plans(&fresh, T0).remove(0).1
    };
    answer(&mut st, &fx, true);
    finish(&mut st, &report(0, 4, 0, false));
    st.scan.approved = true;
    let start = ScanEvent::Start {
        device: dev(0),
        plan,
        origin: ScanOrigin::Dialog,
    };
    update(&mut st, Msg::Scan(start));
    assert!(st.scan.is_scanning(&dev(0)));
    assert!(is_save_config(&switch(&mut st, false)));
    wind_down(&mut st);
    assert!(st.scan.is_scanning(&dev(0)), "nobody stopped it");
}

#[test]
fn switching_on_while_the_map_is_open_begins_the_pass() {
    let mut st = switched_off(1);
    update(&mut st, Msg::OpenMap);
    ui(&mut st);
    assert_eq!(state_of(&st, 0), None);
    let fx = switch(&mut st, true);
    assert!(matches!(fx[0], Effect::SaveConfig), "{fx:?}");
    assert!(scans(&answer(&mut st, &fx, true)));
}

#[test]
fn switching_on_with_the_map_closed_moves_nothing() {
    let mut st = switched_off(1);
    assert!(is_save_config(&switch(&mut st, true)));
    assert_eq!(st.sitemap.visit, Visit::Away);
}

#[test]
fn switching_off_while_stop_already_sends_the_camera_home_changes_nothing() {
    let mut st = turning_first(1);
    tell(&mut st, SitemapMsg::CancelBuild);
    assert!(is_save_config(&switch(&mut st, false)));
    wind_down(&mut st);
    assert!(!st.scan.is_scanning(&dev(0)));
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
}

#[test]
fn switching_off_during_the_build_after_the_scans_leaves_the_build_alone() {
    let mut st = turning_first(1);
    let fx = finish(&mut st, &report(0, 4, 0, false));
    answer(&mut st, &fx, true);
    assert!(st.sitemap.build.is_busy());
    assert!(is_save_config(&switch(&mut st, false)));
    assert!(st.sitemap.build.is_busy());
}

#[test]
fn off_and_on_again_does_not_begin_a_second_pass_in_one_visit() {
    let mut st = turning_first(2);
    switch(&mut st, false);
    let fx = wind_down(&mut st);
    answer(&mut st, &fx, true);
    st.sitemap.build = Default::default();
    assert!(is_save_config(&switch(&mut st, true)));
    assert_eq!(state_of(&st, 1), None);
}

#[test]
fn an_unchanged_switch_does_nothing() {
    let mut st = turning_first(1);
    assert!(switch(&mut st, true).is_empty());
    let mut st = switched_off(1);
    assert!(switch(&mut st, false).is_empty());
}

#[test]
fn switching_off_deletes_nothing_that_was_collected() {
    let done = record(ScanState::Done, T0, 1);
    let (mut st, _) = open(1, &[(0, done.clone())]);
    assert!(is_save_config(&switch(&mut st, false)));
    assert_eq!(of(&st, 0), Some(done));

    // The stop of a running scan writes how that scan ended, and only that.
    let mut st = turning_first(1);
    let mut fx = switch(&mut st, false);
    fx.extend(wind_down(&mut st));
    let deletes = |e: &Effect| matches!(e, Effect::Sitemap(SitemapEffect::DeleteStills));
    assert!(!fx.iter().any(deletes), "{fx:?}");
    let (on_disk, _) = saved(&fx).expect("a save");
    assert_eq!(on_disk.0.len(), 1);
}

#[test]
fn the_switch_reaches_the_saved_config() {
    let mut st = ptz(1);
    assert!(st.to_config().map.auto_scan);
    switch(&mut st, false);
    assert!(!st.to_config().map.auto_scan);
}
