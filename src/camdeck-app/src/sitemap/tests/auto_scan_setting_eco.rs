//! "Auto-turn to scan" (ADR-0088) at the end of Eco mode: a scan the owner started goes on, and
//! nothing starts after a Stop, during a recording or in a read-only window. A camera that a crash
//! left turned away goes home then only with the setting on.

use std::time::Instant;

use super::auto_scan::{T0, ptz, records};
use super::auto_scan_setting::{is_save_config, switched_off, turning_first};
use super::auto_scan_start::answer;
use super::auto_scan_stop::{opened, state_of, tell, ui};
use super::recovery::{crashed, sent};
use super::sweep::{finish, report, scans, wind_down};
use super::*;
use crate::sitemap::auto_scan::due_plans;
use crate::sitemap::sweep::Fallback;
use crate::state::scan::{ScanEvent, ScanOrigin, StartError};
use crate::state::update;

fn eco(st: &mut AppState, on: bool) -> Vec<Effect> {
    update(st, Msg::SetEco(on))
}

/// The setting is on and the Map of one due camera was opened during Eco mode.
fn opened_during_eco() -> AppState {
    let mut st = switched_off(1);
    st.settings.map.auto_scan = true;
    eco(&mut st, true);
    update(&mut st, Msg::OpenMap);
    ui(&mut st);
    assert_eq!(st.sitemap.visit, Visit::Open, "the pass is still to come");
    st
}

#[test]
fn the_end_of_eco_lets_the_owners_sweep_go_on_with_the_setting_off() {
    let mut st = switched_off(2);
    let plans = due_plans(&st, T0);
    tell(&mut st, SitemapMsg::SweepThenBuild(plans));
    assert!(st.scan.is_scanning(&dev(0)));

    // Eco mode ends the first scan, and is off again before that camera is home.
    eco(&mut st, true);
    assert!(is_save_config(&eco(&mut st, false)));
    assert!(st.sitemap.sweep.is_active(), "nobody stopped the sweep");
    wind_down(&mut st);
    assert!(st.scan.is_scanning(&dev(1)), "the owner's second camera");
}

#[test]
fn the_end_of_eco_leaves_a_scan_of_the_dialog_alone_with_the_setting_off() {
    let plan = due_plans(&switched_off(1), T0).remove(0).1;
    // A pass of the Map came first, so the sweep still remembers that the Map began it.
    let (mut st, fx) = opened(1);
    answer(&mut st, &fx, true);
    finish(&mut st, &report(0, 4, 0, false));
    st.settings.map.auto_scan = false;
    st.scan.approved = true;
    let start = ScanEvent::Start {
        device: dev(0),
        plan,
        origin: ScanOrigin::Dialog,
    };
    update(&mut st, Msg::Scan(start));
    // Set directly, because turning Eco mode on ends the scan: this holds the end of Eco mode to
    // its own promise, whatever the scan feature did before.
    st.settings.eco = true;
    assert!(is_save_config(&eco(&mut st, false)));
    wind_down(&mut st);
    assert!(st.scan.is_scanning(&dev(0)), "nobody stopped it");
}

#[test]
fn the_end_of_eco_restarts_nothing_after_a_stop() {
    let mut st = turning_first(2);
    tell(&mut st, SitemapMsg::CancelBuild);
    let fx = wind_down(&mut st);
    answer(&mut st, &fx, true);
    st.sitemap.build = Default::default();

    eco(&mut st, true);
    assert!(is_save_config(&eco(&mut st, false)));
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
    assert_eq!(state_of(&st, 1), None, "it never moved");
    assert!(!st.sitemap.sweep.is_active());
}

#[test]
fn the_end_of_eco_during_a_recording_scans_nothing() {
    let mut st = opened_during_eco();
    st.recordings.insert(dev(0), Instant::now());
    let asked = eco(&mut st, false);
    assert!(!scans(&asked), "{asked:?}");
    let fx = answer(&mut st, &asked, true);
    assert!(!scans(&fx), "{fx:?}");
    assert!(!st.scan.is_scanning(&dev(0)));
    assert_eq!(state_of(&st, 0), None, "the record is taken back");
    let refused = Fallback::Refused(StartError::Recording);
    assert_eq!(st.sitemap.sweep.note(), Some(refused));
}

#[test]
fn the_end_of_eco_in_a_read_only_window_scans_nothing() {
    let mut st = opened_during_eco();
    st.sitemap.read_only = true;
    assert!(is_save_config(&eco(&mut st, false)));
    assert_eq!(state_of(&st, 0), None);
    assert!(!st.sitemap.sweep.is_active());
}

/// The Map was opened during Eco mode, and a crash had left its one camera turned away.
fn turned_away_during_eco(auto_scan: bool) -> AppState {
    let mut st = ptz(1);
    st.settings.map.auto_scan = auto_scan;
    tell(&mut st, SitemapMsg::ScansLoaded(records(&[(0, crashed())])));
    eco(&mut st, true);
    update(&mut st, Msg::OpenMap);
    let fx = ui(&mut st);
    assert!(fx.is_empty(), "Eco mode holds the way home back: {fx:?}");
    st
}

#[test]
fn the_end_of_eco_sends_a_turned_away_camera_home_with_the_setting_on() {
    let mut st = turned_away_during_eco(true);
    let asked = eco(&mut st, false);
    let fx = answer(&mut st, &asked, true);
    assert_eq!(sent(&fx), [(dev(0), "3".to_owned())]);
}

#[test]
fn with_the_setting_off_a_turned_away_camera_waits_for_the_next_opening_after_eco() {
    let mut st = turned_away_during_eco(false);
    assert!(is_save_config(&eco(&mut st, false)));
    update(&mut st, Msg::CloseMap);
    update(&mut st, Msg::OpenMap);
    let asked = ui(&mut st);
    let fx = answer(&mut st, &asked, true);
    assert_eq!(sent(&fx), [(dev(0), "3".to_owned())]);
}
