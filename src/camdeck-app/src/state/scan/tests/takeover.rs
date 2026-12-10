//! Every PTZ command a feature sends takes the camera over from a running scan, not only the
//! panel's moves: a retry, a preset save and a held preset delete go through the same check.

use camdeck_core::ids::PresetId;
use camdeck_core::traits::PtzVelocity;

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
