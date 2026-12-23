//! The start checks and the Eco hook (ADR-0046 section 2). No camera is involved.

use std::time::Instant;

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::PresetId;
use camdeck_media::session::StateKind;

use super::super::{
    AbortReason, ConfigMode, ScanBudget, ScanConfig, ScanEffect, ScanEvent, ScanOrigin, StartError,
    plan,
};
use super::reducer::{finished, scanning, wind_down};
use super::sim::{device, preset_plan};
use crate::state::scan::{ScanInput, make_scannable};
use crate::state::tests::state_with;
use crate::state::{AppState, Effect, Msg, update};

/// An approved state whose camera passes every start check.
fn ready() -> AppState {
    let mut st = state_with(&device());
    make_scannable(&mut st, &device());
    update(&mut st, Msg::Scan(ScanEvent::Approve));
    st
}

/// The same camera in a session that never approved a scan.
fn unapproved() -> AppState {
    let mut st = state_with(&device());
    make_scannable(&mut st, &device());
    st
}

fn start_from(st: &mut AppState, origin: ScanOrigin) -> Vec<Effect> {
    update(
        st,
        Msg::Scan(ScanEvent::Start {
            device: device(),
            plan: preset_plan(&[2, 3]),
            origin,
        }),
    )
}

fn start_refused(st: &mut AppState) -> Option<StartError> {
    let fx = start_from(st, ScanOrigin::Dialog);
    assert!(fx.is_empty(), "{fx:?}");
    assert!(!st.scan.is_scanning(&device()));
    st.scan.rejected
}

#[test]
fn turning_eco_on_stops_the_scan() {
    let (mut st, _) = scanning();
    update(&mut st, Msg::SetEco(true));
    let fx = wind_down(&mut st, ScanInput::ParkDone);
    assert!(finished(&fx));
    assert!(matches!(
        st.scan.last_report.as_ref().and_then(|r| r.abort_reason),
        Some(AbortReason::EcoPaused)
    ));
}

#[test]
fn turning_eco_off_leaves_the_scan_running() {
    let (mut st, _) = scanning();
    st.settings.eco = true;
    update(&mut st, Msg::SetEco(false));
    assert!(st.scan.is_scanning(&device()));
}

#[test]
fn a_start_is_refused_while_eco_is_on() {
    let mut st = ready();
    st.settings.eco = true;
    assert_eq!(start_refused(&mut st), Some(StartError::Eco));
}

#[test]
fn a_start_is_refused_until_the_stream_is_live() {
    for kind in [
        None,
        Some(StateKind::Opening),
        Some(StateKind::Reconnecting),
    ] {
        let mut st = ready();
        match kind {
            None => {
                st.tiles.remove(&device());
            }
            Some(k) => {
                if let Some(v) = st.tiles.get_mut(&device()) {
                    v.state = k;
                }
            }
        }
        assert_eq!(
            start_refused(&mut st),
            Some(StartError::NotLive),
            "{kind:?}"
        );
    }
}

#[test]
fn a_camera_without_presets_in_the_app_is_refused() {
    let mut st = ready();
    st.presets.remove(&device());
    assert_eq!(start_refused(&mut st), Some(StartError::CannotScan));
}

#[test]
fn a_preset_only_camera_with_one_preset_is_refused() {
    let mut st = ready();
    if let Some(list) = st.presets.get_mut(&device()) {
        list.truncate(1);
    }
    let caps = PtzCaps {
        presets: true,
        ..PtzCaps::default()
    };
    let cfg = ScanConfig {
        presets: vec![PresetId::new("1")],
        home: PresetId::new("1"),
        mode: ConfigMode::Presets {
            stops: vec![PresetId::new("1")],
        },
        hfov_prior_deg: 60.0,
    };
    let Ok(one) = plan(&caps, &cfg) else {
        panic!("the plan itself is fine");
    };
    update(
        &mut st,
        Msg::Scan(ScanEvent::Start {
            device: device(),
            plan: one,
            origin: ScanOrigin::Dialog,
        }),
    );
    assert!(!st.scan.is_scanning(&device()));
    assert_eq!(st.scan.rejected, Some(StartError::CannotScan));
}

#[test]
fn a_ready_camera_starts() {
    let mut st = ready();
    start_from(&mut st, ScanOrigin::Dialog);
    assert!(st.scan.is_scanning(&device()));
}

#[test]
fn a_dialog_start_needs_the_sessions_approval() {
    assert_eq!(
        start_refused(&mut unapproved()),
        Some(StartError::NotApproved)
    );
}

#[test]
fn a_map_start_begins_without_the_approval_and_does_not_grant_it() {
    let mut st = unapproved();
    let fx = start_from(&mut st, ScanOrigin::Map);
    assert_eq!(st.scan.rejected, None);
    assert!(st.scan.is_scanning(&device()), "{fx:?}");
    assert!(!st.scan.approved, "the dialog still asks for the approval");
}

/// Asserts that a map start on `st` does nothing but record `why`.
fn map_start_refused(mut st: AppState, why: StartError) {
    assert!(!st.scan.approved);
    let seq = st.scan.seq;
    let fx = start_from(&mut st, ScanOrigin::Map);
    assert_eq!(st.scan.rejected, Some(why));
    assert!(fx.is_empty(), "{why:?}: {fx:?}");
    assert_eq!(st.scan.seq, seq, "{why:?}: no new scan");
}

#[test]
fn a_map_start_of_an_unknown_camera_is_refused() {
    let mut st = unapproved();
    update(&mut st, Msg::RemoveCamera(device()));
    map_start_refused(st, StartError::UnknownCamera);
}

#[test]
fn a_map_start_is_refused_while_eco_is_on() {
    let mut st = unapproved();
    st.settings.eco = true;
    map_start_refused(st, StartError::Eco);
}

#[test]
fn a_map_start_is_refused_while_the_camera_records() {
    let mut st = unapproved();
    st.recordings.insert(device(), Instant::now());
    map_start_refused(st, StartError::Recording);
}

#[test]
fn a_map_start_is_refused_until_the_stream_is_live() {
    let mut st = unapproved();
    if let Some(v) = st.tiles.get_mut(&device()) {
        v.state = StateKind::Reconnecting;
    }
    map_start_refused(st, StartError::NotLive);
}

#[test]
fn a_map_start_of_a_camera_that_cannot_scan_is_refused() {
    let mut st = unapproved();
    st.presets.remove(&device());
    map_start_refused(st, StartError::CannotScan);
}

#[test]
fn a_map_start_is_refused_while_a_scan_runs() {
    let (mut st, _) = scanning();
    st.scan.approved = false;
    map_start_refused(st, StartError::Busy);
}

#[test]
fn a_map_start_is_refused_without_move_budget() {
    let mut st = unapproved();
    let now = Instant::now();
    let ctl = &mut st.scan.controller;
    // Each scan sends a move and is then cut short, until too few moves are left.
    for _ in 0..ScanBudget::MOVES_PER_WINDOW {
        let (device, plan) = (device(), preset_plan(&[2, 3]));
        ctl.step(now, ScanInput::Start { device, plan });
        ctl.step(now, ScanInput::Abort(AbortReason::Shutdown));
    }
    assert!(!ctl.is_active());
    assert!(ctl.ledger_room(now) < ScanBudget::START_ROOM);
    map_start_refused(st, StartError::BudgetExhausted);
}

#[test]
fn the_folder_of_a_scan_learns_who_asked_for_it() {
    for origin in [ScanOrigin::Dialog, ScanOrigin::Map] {
        let mut st = ready();
        let begun = start_from(&mut st, origin)
            .into_iter()
            .find_map(|e| match e {
                Effect::Scan(ScanEffect::Begin { origin, .. }) => Some(origin),
                _ => None,
            });
        assert_eq!(begun, Some(origin));
    }
}
