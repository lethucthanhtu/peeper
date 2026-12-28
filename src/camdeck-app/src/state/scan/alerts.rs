//! What a scan does to alarms (ADR-0046 section 7).
//!
//! While a camera is scanned, and for [`ALERT_QUIET`](super::feature::ALERT_QUIET) after,
//! its alarms are still filed in the notification centre but tagged "during scan" and
//! never toasted or sounded. Other cameras are not affected. A camera alarm the sweep cannot
//! have caused stops the scan.

use std::time::Instant;

use camdeck_core::caps::EventKind;
use camdeck_core::ids::DeviceId;

use super::super::AppState;
use super::super::effect::Effect;
use super::reduce::abort;
use super::types::AbortReason;

/// How a scan treats one new alarm.
#[derive(Debug, Default)]
pub(in crate::state) struct AlarmHold {
    /// File it tagged "during scan", with no toast and no sound.
    pub quiet: bool,
    /// The scan's own effects: the abort, when the alarm stops it.
    pub effects: Vec<Effect>,
}

/// A new alarm of `kind` on camera `id` at `now`. `from_camera` is true for the camera's
/// own detector, false for Peeper's local detection.
pub(in crate::state) fn on_alarm(
    state: &mut AppState,
    id: &DeviceId,
    kind: &EventKind,
    from_camera: bool,
    now: Instant,
) -> AlarmHold {
    if !state.scan.holds_alerts(id, now) {
        return AlarmHold::default();
    }
    let effects = if from_camera && state.scan.is_scanning(id) && sweep_cannot_cause(kind) {
        abort(state, AbortReason::DetectorEvent, now)
    } else {
        Vec::new()
    };
    AlarmHold {
        quiet: true,
        effects,
    }
}

/// The camera's detector saw something real that the sweep cannot have caused: a person,
/// a sensor, a button. A turning picture raises motion, scene change and tamper alarms, may
/// cross a line or enter a zone, and the motor is loud; status alarms (battery, storage,
/// online) are not detections at all.
fn sweep_cannot_cause(kind: &EventKind) -> bool {
    match kind {
        EventKind::Person
        | EventKind::Vehicle
        | EventKind::Pet
        | EventKind::Face
        | EventKind::Pir
        | EventKind::BabyCry
        | EventKind::Doorbell
        | EventKind::DoorContact
        | EventKind::Emergency
        | EventKind::Smoke
        | EventKind::Gas
        | EventKind::WaterLeak => true,
        EventKind::Motion
        | EventKind::LineCrossing
        | EventKind::Intrusion
        | EventKind::Sound
        | EventKind::Speech
        | EventKind::Tamper
        | EventKind::SceneChange
        | EventKind::VideoLoss
        | EventKind::LowBattery
        | EventKind::Storage
        | EventKind::Offline
        | EventKind::Online
        | EventKind::Privacy
        | EventKind::Defence
        | EventKind::Other(_) => false,
    }
}
