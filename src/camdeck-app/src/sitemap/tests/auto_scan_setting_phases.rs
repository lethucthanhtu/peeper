//! "Auto-turn to scan" (ADR-0088) flipped at each phase of the Map's pass, during Eco mode and
//! with a camera that is offline.

use camdeck_media::session::StateKind;

use super::auto_scan::T0;
use super::auto_scan_setting::{is_save_config, switch, switched_off, turning_first};
use super::auto_scan_start::{answer, saved};
use super::auto_scan_stop::{opened, state_of, tell, ui};
use super::sweep::{finish, report, scans, wind_down};
use super::*;
use crate::sitemap::auto_scan::due_plans;
use crate::state::update;

/// The Map is opened with the switch off, so its pass is still to come.
fn open_switched_off(n: u8) -> AppState {
    let mut st = switched_off(n);
    update(&mut st, Msg::OpenMap);
    ui(&mut st);
    st
}

fn set_live(st: &mut AppState, n: u8, live: bool) {
    let tile = st.tiles.get_mut(&dev(n)).expect("a tile");
    tile.state = if live {
        StateKind::Live
    } else {
        StateKind::Reconnecting
    };
}

/// The first camera is done and the second waits for its record to reach the disk.
fn between_two() -> (AppState, Vec<Effect>) {
    let mut st = turning_first(2);
    let asked = finish(&mut st, &report(0, 4, 0, false));
    assert_eq!(state_of(&st, 1), Some(ScanState::Started));
    assert!(!st.scan.is_scanning(&dev(1)), "not before the answer");
    (st, asked)
}

#[test]
fn switching_on_during_eco_keeps_the_pass_for_when_eco_ends() {
    let mut st = open_switched_off(1);
    update(&mut st, Msg::SetEco(true));
    let fx = switch(&mut st, true);
    assert!(is_save_config(&fx), "{fx:?}");
    assert_eq!(st.sitemap.visit, Visit::Open, "the pass is still to come");
    assert_eq!(state_of(&st, 0), None);

    let fx = update(&mut st, Msg::SetEco(false));
    assert!(matches!(fx[0], Effect::SaveConfig), "{fx:?}");
    assert!(scans(&answer(&mut st, &fx, true)));
}

#[test]
fn a_map_opened_during_eco_begins_its_pass_when_eco_ends() {
    let mut st = switched_off(1);
    st.settings.map.auto_scan = true;
    update(&mut st, Msg::SetEco(true));
    update(&mut st, Msg::OpenMap);
    let fx = ui(&mut st);
    assert!(!scans(&fx) && saved(&fx).is_none(), "{fx:?}");
    let fx = update(&mut st, Msg::SetEco(false));
    assert!(scans(&answer(&mut st, &fx, true)));
}

#[test]
fn the_end_of_eco_starts_nothing_when_off_or_with_the_map_closed() {
    let closed = {
        let mut st = switched_off(1);
        st.settings.map.auto_scan = true;
        st
    };
    for mut st in [open_switched_off(1), closed] {
        update(&mut st, Msg::SetEco(true));
        assert!(is_save_config(&update(&mut st, Msg::SetEco(false))));
        assert_eq!(state_of(&st, 0), None);
    }
}

#[test]
fn off_while_a_camera_moves_lets_the_step_end_and_then_sends_it_home() {
    let mut st = turning_first(1);
    switch(&mut st, false);
    assert!(st.scan.is_scanning(&dev(0)), "the step in progress ends");
    assert!(st.sitemap.sweep.is_active());
    wind_down(&mut st);
    assert!(!st.scan.is_scanning(&dev(0)));
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
}

#[test]
fn off_between_two_cameras_never_starts_the_second() {
    let (mut st, asked) = between_two();
    let fx = switch(&mut st, false);
    assert!(!scans(&fx), "{fx:?}");
    assert!(!scans(&answer(&mut st, &asked, true)), "the late answer");
    assert!(!st.scan.is_scanning(&dev(1)));
    assert_eq!(state_of(&st, 0), Some(ScanState::Done), "it had finished");
    assert_eq!(state_of(&st, 1), None, "it never moved");
}

#[test]
fn a_camera_the_stopped_pass_did_not_reach_is_scanned_at_the_next_opening() {
    let mut st = turning_first(2);
    switch(&mut st, false);
    let fx = wind_down(&mut st);
    answer(&mut st, &fx, true);
    st.sitemap.build = Default::default();
    update(&mut st, Msg::CloseMap);
    switch(&mut st, true);
    update(&mut st, Msg::OpenMap);
    let fx = ui(&mut st);
    assert!(scans(&answer(&mut st, &fx, true)));
    assert!(st.scan.is_scanning(&dev(1)));
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
}

#[test]
fn off_and_quickly_on_again_does_not_take_the_stop_back() {
    let mut st = turning_first(2);
    switch(&mut st, false);
    assert!(is_save_config(&switch(&mut st, true)));
    let fx = wind_down(&mut st);
    assert!(!scans(&answer(&mut st, &fx, true)));
    assert_eq!(state_of(&st, 0), Some(ScanState::Declined));
    assert_eq!(state_of(&st, 1), None);
}

#[test]
fn off_and_quickly_on_again_before_the_first_move_starts_nothing() {
    let (mut st, asked) = opened(1);
    switch(&mut st, false);
    let on = switch(&mut st, true);
    assert!(!scans(&on), "{on:?}");
    assert!(!scans(&answer(&mut st, &asked, true)), "the late answer");
    assert!(!st.scan.is_scanning(&dev(0)));
}

#[test]
fn on_with_an_offline_camera_scans_only_the_live_one() {
    let mut st = open_switched_off(2);
    set_live(&mut st, 0, false);
    let fx = switch(&mut st, true);
    assert!(scans(&answer(&mut st, &fx, true)));
    assert!(st.scan.is_scanning(&dev(1)));
    assert_eq!(state_of(&st, 0), None);
}

#[test]
fn an_offline_camera_keeps_the_pass_for_when_it_is_back() {
    let mut st = open_switched_off(1);
    set_live(&mut st, 0, false);
    assert!(is_save_config(&switch(&mut st, true)));
    assert_eq!(st.sitemap.visit, Visit::Open, "no pass began");
    set_live(&mut st, 0, true);
    let due = due_plans(&st, T0);
    assert_eq!(due.len(), 1);
    let caps = SitemapMsg::MapShown(st.sitemap.ptz_caps.clone().into_iter().collect());
    let fx = tell(&mut st, caps);
    assert!(scans(&answer(&mut st, &fx, true)));
}
