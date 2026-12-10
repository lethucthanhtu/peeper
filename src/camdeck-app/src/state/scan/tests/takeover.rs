//! Every PTZ command a feature sends takes the camera over from a running scan, not only the
//! panel's moves: a retry, a preset save and a held preset delete go through the same check.

use camdeck_core::ids::PresetId;
use camdeck_core::traits::PtzVelocity;

use super::super::{AbortReason, ScanEffect};
use super::reducer::{finished, scanning};
use super::sim::device;
use crate::ptz_failure::PtzFailReason;
use crate::state::{Effect, Msg, PtzCmd, update};

/// The scan's end comes before the command that took the camera over.
fn ends_before_the_command(fx: &[Effect]) -> bool {
    let end = fx.iter().position(|e| finished(std::slice::from_ref(e)));
    let cmd = fx.iter().position(|e| matches!(e, Effect::Ptz(..)));
    matches!((end, cmd), (Some(end), Some(cmd)) if end < cmd)
}

#[test]
fn a_retried_command_takes_the_camera_over() {
    let (mut st, _) = scanning();
    let failed = PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0));
    update(
        &mut st,
        Msg::PtzFailed(device(), failed, PtzFailReason::Unreachable),
    );
    let fx = update(&mut st, Msg::RetryPtz(device()));
    assert!(ends_before_the_command(&fx), "{fx:?}");
    assert!(!st.scan.is_scanning(&device()));
}

#[test]
fn saving_a_preset_of_the_scanned_camera_takes_it_over() {
    let (mut st, _) = scanning();
    let fx = update(
        &mut st,
        Msg::SavePreset {
            device: device(),
            name: Some("Gate".into()),
        },
    );
    assert!(ends_before_the_command(&fx), "{fx:?}");
    assert!(!st.scan.is_scanning(&device()));
}

#[test]
fn a_held_preset_delete_takes_the_camera_over_when_it_is_sent() {
    let (mut st, _) = scanning();
    let held = update(
        &mut st,
        Msg::DeletePreset {
            device: device(),
            preset: PresetId::new("2"),
        },
    );
    assert!(
        held.is_empty(),
        "nothing is sent while Undo is up: {held:?}"
    );
    assert!(st.scan.is_scanning(&device()));
    let fx = update(&mut st, Msg::CommitPresetDelete(device()));
    assert!(ends_before_the_command(&fx), "{fx:?}");
    assert!(!st.scan.is_scanning(&device()));
}

/// Why the scan ended, as its final report says.
fn end_reason(fx: &[Effect]) -> Option<AbortReason> {
    fx.iter().find_map(|e| match e {
        Effect::Scan(ScanEffect::Finish { report, .. }) => report.abort_reason,
        _ => None,
    })
}

#[test]
fn a_preset_save_ends_the_scan_but_leaves_the_pulse_its_stop() {
    let (mut st, _) = scanning();
    let fx = update(&mut st, Msg::Ptz(device(), PtzCmd::SavePreset(None)));
    let reason = end_reason(&fx);
    assert!(reason.is_some_and(AbortReason::skips_park), "{reason:?}");
    assert!(
        !reason.is_some_and(AbortReason::hands_over),
        "a save does not move the camera: {reason:?}"
    );
}

#[test]
fn a_preset_delete_ends_the_scan_but_leaves_the_pulse_its_stop() {
    let (mut st, _) = scanning();
    let cmd = PtzCmd::DeletePreset(PresetId::new("2"));
    let reason = end_reason(&update(&mut st, Msg::Ptz(device(), cmd)));
    assert!(reason.is_some(), "the scan ended");
    assert!(!reason.is_some_and(AbortReason::hands_over), "{reason:?}");
}

#[test]
fn a_user_move_or_goto_takes_the_controls_from_the_pulse() {
    let moves = [
        PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
        PtzCmd::Goto(PresetId::new("2")),
    ];
    for cmd in moves {
        let (mut st, _) = scanning();
        let reason = end_reason(&update(&mut st, Msg::Ptz(device(), cmd.clone())));
        assert!(reason.is_some_and(AbortReason::hands_over), "{cmd:?}");
    }
}

#[test]
fn a_move_of_another_camera_leaves_the_pulse_its_stop() {
    // That scan still parks before it ends, so the reason is checked on its own.
    let elsewhere = AbortReason::UserMove {
        same_camera: false,
        moves_camera: true,
    };
    assert!(!elsewhere.hands_over());
    assert!(!elsewhere.skips_park());
}
