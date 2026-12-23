//! The scan feature in the app reducer: start checks, stale answers, and the hooks that
//! stop a scan or keep other features off the scanned camera. No camera is involved.

use std::time::{Duration, Instant};

use camdeck_core::caps::StreamId;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::PtzVelocity;
use time::macros::datetime;

use super::super::reduce::reduce_at;
use super::super::{
    AbortReason, HomeCheck, ScanAction, ScanBudget, ScanEffect, ScanEvent, ScanInput, ScanOrigin,
    ScanPhase, StartError,
};
use super::sim::{Sim, camera, device, preset_plan, stitch_result};
use crate::state::scan::make_scannable;
use crate::state::tests::{schedule_at_07, scheduled_gotos, state_with};
use crate::state::{AppState, Effect, Msg, PtzCmd, RecordEvent, update};

fn start(st: &mut AppState) -> Vec<Effect> {
    update(
        st,
        Msg::Scan(ScanEvent::Start {
            device: device(),
            plan: preset_plan(&[2, 3]),
            origin: ScanOrigin::Dialog,
        }),
    )
}

/// An approved, running scan of [`device`] on its sub stream.
pub(super) fn scanning() -> (AppState, Vec<Effect>) {
    let mut st = state_with(&device());
    make_scannable(&mut st, &device());
    st.chosen.insert(device(), StreamId::Sub);
    update(&mut st, Msg::Scan(ScanEvent::Approve));
    let fx = start(&mut st);
    assert!(st.scan.is_scanning(&device()), "{fx:?}");
    (st, fx)
}

pub(super) fn runner(st: &mut AppState, input: ScanInput, now: Instant) -> Vec<Effect> {
    reduce_at(st, ScanEvent::Runner { seq: 1, input }, now)
}

/// Lets an aborted scan finish: the running move answers, the cooldown passes, the park is
/// sent and answers with `park_reply`. Returns the effects of that last answer.
pub(super) fn wind_down(st: &mut AppState, park_reply: ScanInput) -> Vec<Effect> {
    let now = Instant::now();
    runner(st, ScanInput::MoveDone, now);
    let later = now + ScanBudget::COOLDOWN + Duration::from_secs(1);
    let fx = runner(st, ScanInput::Tick, later);
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::Scan(ScanEffect::Park { .. }))),
        "{fx:?}"
    );
    runner(st, park_reply, later)
}

pub(super) fn finished(fx: &[Effect]) -> bool {
    fx.iter()
        .any(|e| matches!(e, Effect::Scan(ScanEffect::Finish { .. })))
}

fn switches(fx: &[Effect]) -> Vec<StreamId> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::SwitchStream(id, s) if *id == device() => Some(s.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_scan_needs_the_sessions_approval() {
    let mut st = state_with(&device());
    assert!(start(&mut st).is_empty());
    assert_eq!(st.scan.rejected, Some(StartError::NotApproved));
    assert!(!st.scan.is_scanning(&device()));
}

#[test]
fn an_unknown_camera_is_refused() {
    let mut st = state_with(&DeviceId::new("cam-b"));
    update(&mut st, Msg::Scan(ScanEvent::Approve));
    assert!(start(&mut st).is_empty());
    assert_eq!(st.scan.rejected, Some(StartError::UnknownCamera));
}

#[test]
fn a_recording_camera_is_never_scanned() {
    let mut st = state_with(&device());
    st.recordings.insert(device(), Instant::now());
    update(&mut st, Msg::Scan(ScanEvent::Approve));
    assert!(start(&mut st).is_empty());
    assert_eq!(st.scan.rejected, Some(StartError::Recording));
}

#[test]
fn a_start_switches_to_main_and_sends_the_first_move() {
    let (st, fx) = scanning();
    assert!(matches!(
        fx.first(),
        Some(Effect::Scan(ScanEffect::Begin { seq: 1, .. }))
    ));
    assert_eq!(switches(&fx), vec![StreamId::Main]);
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::Scan(ScanEffect::Move { seq: 1, .. }))),
        "{fx:?}"
    );
    assert!(!fx.iter().any(|e| matches!(e, Effect::Ptz(..))), "{fx:?}");
    assert_eq!(st.scan.restore_stream, Some(device()));
}

#[test]
fn an_answer_of_an_earlier_scan_is_dropped() {
    let (mut st, _) = scanning();
    let stale = Msg::Scan(ScanEvent::Runner {
        seq: 0,
        input: ScanInput::MoveDone,
    });
    assert!(update(&mut st, stale).is_empty());
    let forged = Msg::Scan(ScanEvent::Runner {
        seq: 1,
        input: ScanInput::Start {
            device: device(),
            plan: preset_plan(&[2]),
        },
    });
    assert!(update(&mut st, forged).is_empty());
}

#[test]
fn a_manual_move_stops_the_scan_then_runs() {
    let (mut st, _) = scanning();
    let manual = Msg::Ptz(device(), PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)));
    let fx = update(&mut st, manual);
    assert!(finished(&fx), "{fx:?}");
    assert!(
        !fx.iter()
            .any(|e| matches!(e, Effect::Scan(ScanEffect::Park { .. }))),
        "the user's move wins over the park: {fx:?}"
    );
    assert!(matches!(fx.last(), Some(Effect::Ptz(..))), "{fx:?}");
    assert_eq!(switches(&fx), vec![StreamId::Sub]);
    assert!(!st.scan.is_scanning(&device()));
}

#[test]
fn a_manual_move_on_another_camera_parks_the_scanned_one() {
    let (mut st, _) = scanning();
    let other = DeviceId::new("cam-b");
    let fx = update(&mut st, Msg::Ptz(other, PtzCmd::Stop));
    assert!(matches!(fx.last(), Some(Effect::Ptz(..))), "{fx:?}");
    let state = st.scan.controller.status();
    assert!(state.is_some(), "the scan winds down through its park");
}

#[test]
fn scheduled_moves_skip_the_scanned_camera() {
    let (mut st, _) = scanning();
    schedule_at_07(&device(), &mut st);
    update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:58 +07:00)),
    );
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 0, "{fx:?}");
}

#[test]
fn a_recording_start_stops_the_scan() {
    let (mut st, _) = scanning();
    update(
        &mut st,
        Msg::Recording(device(), RecordEvent::Started(Instant::now())),
    );
    let fx = wind_down(&mut st, ScanInput::ParkDone);
    assert!(finished(&fx), "{fx:?}");
    assert!(
        matches!(
            st.scan.last_report.as_ref().and_then(|r| r.abort_reason),
            Some(AbortReason::RecordingStarted)
        ),
        "{:?}",
        st.scan.last_report
    );
}

#[test]
fn removing_the_camera_stops_the_scan() {
    let (mut st, _) = scanning();
    update(&mut st, Msg::RemoveCamera(device()));
    // The park is still tried; the gone camera answers with a failure and the scan ends.
    let fx = wind_down(&mut st, ScanInput::ParkFailed);
    assert!(finished(&fx), "{fx:?}");
    assert!(!st.scan.is_scanning(&device()));
}

#[test]
fn a_stream_choice_waits_for_the_end_of_the_scan() {
    let (mut st, _) = scanning();
    let fx = update(&mut st, Msg::StreamChosen(device(), StreamId::Sub));
    assert!(fx.is_empty(), "{fx:?}");
    let fx = update(&mut st, Msg::Scan(ScanEvent::Shutdown));
    assert!(finished(&fx), "{fx:?}");
    assert_eq!(switches(&fx), vec![StreamId::Sub]);
}

#[test]
fn closing_the_app_parks_without_waiting() {
    let (mut st, _) = scanning();
    let fx = update(&mut st, Msg::Scan(ScanEvent::Shutdown));
    assert!(
        fx.iter().any(|e| matches!(
            e,
            Effect::Scan(ScanEffect::Park {
                fire_and_forget: true,
                ..
            })
        )),
        "{fx:?}"
    );
    assert!(finished(&fx));
}

#[test]
fn a_tile_with_no_choice_already_plays_main_and_is_left_alone() {
    let mut st = state_with(&device());
    make_scannable(&mut st, &device());
    update(&mut st, Msg::Scan(ScanEvent::Approve));
    let fx = start(&mut st);
    assert!(st.scan.is_scanning(&device()), "{fx:?}");
    assert!(switches(&fx).is_empty(), "{fx:?}");
    let fx = update(&mut st, Msg::Scan(ScanEvent::Shutdown));
    assert!(
        switches(&fx).is_empty(),
        "never left on another stream: {fx:?}"
    );
}

#[test]
fn preset_edits_elsewhere_or_renames_leave_the_scan_running() {
    let (mut st, _) = scanning();
    let preset = camdeck_core::ids::PresetId::new("2");
    let other = DeviceId::new("cam-b");
    update(&mut st, Msg::Ptz(other.clone(), PtzCmd::SavePreset(None)));
    update(
        &mut st,
        Msg::Ptz(other, PtzCmd::DeletePreset(preset.clone())),
    );
    let rename = PtzCmd::RenamePreset {
        preset,
        name: "Gate".into(),
    };
    update(&mut st, Msg::Ptz(device(), rename));
    runner(&mut st, ScanInput::MoveDone, Instant::now());
    let phase = st.scan.controller.status().map(|s| s.phase);
    assert_eq!(phase, Some(ScanPhase::Capturing), "not winding down");
}

#[test]
fn deleting_a_preset_of_the_scanned_camera_stops_its_scan() {
    let (mut st, _) = scanning();
    let preset = camdeck_core::ids::PresetId::new("2");
    let fx = update(&mut st, Msg::Ptz(device(), PtzCmd::DeletePreset(preset)));
    assert!(finished(&fx), "the user's edit wins like a move: {fx:?}");
}

#[test]
fn the_main_stream_stays_until_the_check_has_ended() {
    let (mut st, _) = scanning();
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[2, 3]));
    let stitch = sim.run_until(|a| matches!(a, ScanAction::Stitch));
    stitch.expect_err("stops before the end");
    let now = sim.now();
    st.scan.controller = sim.ctl;

    let fx = runner(&mut st, ScanInput::StitchDone(stitch_result()), now);
    let check = |e: &Effect| matches!(e, Effect::Scan(ScanEffect::CheckHome { seq: 1, .. }));
    assert!(fx.iter().any(check), "{fx:?}");
    assert_eq!(switches(&fx), []);

    let fx = runner(&mut st, ScanInput::HomeChecked(HomeCheck::Home), now);
    assert!(finished(&fx), "{fx:?}");
    assert_eq!(switches(&fx), [StreamId::Sub]);
}
