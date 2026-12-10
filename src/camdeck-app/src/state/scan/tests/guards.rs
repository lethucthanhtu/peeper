//! The start checks and the Eco hook (ADR-0046 section 2). No camera is involved.

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::PresetId;
use camdeck_media::session::StateKind;

use super::super::{AbortReason, ConfigMode, ScanConfig, ScanEvent, StartError, plan};
use super::reducer::{finished, scanning, wind_down};
use super::sim::{device, preset_plan};
use crate::state::scan::{ScanInput, make_scannable};
use crate::state::tests::state_with;
use crate::state::{AppState, Msg, update};

/// An approved state whose camera passes every start check.
fn ready() -> AppState {
    let mut st = state_with(&device());
    make_scannable(&mut st, &device());
    update(&mut st, Msg::Scan(ScanEvent::Approve));
    st
}

fn start_refused(st: &mut AppState) -> Option<StartError> {
    let fx = update(
        st,
        Msg::Scan(ScanEvent::Start {
            device: device(),
            plan: preset_plan(&[2, 3]),
        }),
    );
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
        }),
    );
    assert!(!st.scan.is_scanning(&device()));
    assert_eq!(st.scan.rejected, Some(StartError::CannotScan));
}

#[test]
fn a_ready_camera_starts() {
    let mut st = ready();
    update(
        &mut st,
        Msg::Scan(ScanEvent::Start {
            device: device(),
            plan: preset_plan(&[2, 3]),
        }),
    );
    assert!(st.scan.is_scanning(&device()));
}
