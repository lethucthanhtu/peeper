//! The "Measure turning range" action in the app state (ADR-0074).
//!
//! The owner asks, confirms, and one camera turns to both ends while the runner reports each
//! phase. Its moves never go through `Msg::Ptz`: [`MeasureEffect`] is the only path, and any
//! other PTZ command for the measured camera hands it back to whoever sent it.

mod log;
mod reduce;

pub(in crate::state) use reduce::{on_quit, on_removed, reduce, take_over};

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::model::PanRange;

use crate::pan_measure::{Failure, Phase, Request};

/// What the owner and the runner tell the measurement.
#[derive(Clone, Debug, PartialEq)]
pub enum MeasureMsg {
    /// "Measure turning range" was pressed: show the confirm dialog for camera `0`.
    Ask(DeviceId),
    /// The confirm dialog was closed without starting.
    Dismiss,
    /// The owner confirmed: turn camera `0` to both ends.
    Start(DeviceId),
    /// The Cancel button: stop and bring the camera back.
    Cancel,
    /// The runner of measurement `seq` reached `phase`.
    Progress {
        /// The measurement the reply belongs to; a reply of an earlier one is dropped.
        seq: u64,
        /// Where it is now.
        phase: Phase,
    },
    /// Measurement `seq` ended; the camera is back.
    Done {
        /// The measurement the reply belongs to.
        seq: u64,
        /// The range learned, or why there is none.
        result: Result<PanRange, Failure>,
    },
}

/// How a measurement is to end when it is cut short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Stop and bring the camera back (the Cancel button).
    Return,
    /// Someone else moves the camera now: stop it, then leave it to them. Their command goes out
    /// only after the stop.
    TakeOver,
    /// The camera left the app: stop it and bring it back, as far as it still answers.
    Removed,
    /// The app is closing: stop and recall the home preset within a short budget.
    Quit,
}

/// The work the runner does for the measurement; the only way it moves a camera.
#[derive(Clone, Debug, PartialEq)]
pub enum MeasureEffect {
    /// Turn `device` to both ends and back, and report as measurement `seq`.
    Start {
        /// The measurement number.
        seq: u64,
        /// The camera to turn.
        device: DeviceId,
        /// Where home is and the field of view.
        request: Request,
    },
    /// Cut measurement `seq` short.
    Cancel {
        /// The measurement number.
        seq: u64,
        /// What to do with the camera.
        ending: Ending,
    },
}

/// Why a measurement could not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Another camera is being measured.
    Busy,
    /// A panorama scan is running.
    Scanning,
    /// The camera is recording an event.
    Recording,
    /// The camera is still on its way to a preset.
    Moving,
    /// The camera is not on the site map, so there is nowhere to keep the range.
    NotOnMap,
    /// The camera is not known, or the map came from a newer version and cannot be written.
    Unavailable,
}

/// How the last measurement ended, for the side panel.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// It could not start.
    Refused(Refusal),
    /// The range of `device` was measured and kept on the map.
    Measured {
        /// The measured camera.
        device: DeviceId,
        /// What was learned.
        range: PanRange,
    },
    /// The measurement of `device` gave no range.
    Failed {
        /// The measured camera.
        device: DeviceId,
        /// Why.
        failure: Failure,
    },
}

/// The measurement running now.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    /// The camera turning.
    pub device: DeviceId,
    /// Its measurement number.
    pub seq: u64,
    /// Where it is; `None` until the runner reports.
    pub phase: Option<Phase>,
}

/// The measurement's part of the app state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeasureState {
    /// The camera whose confirm dialog is open.
    pub asking: Option<DeviceId>,
    /// The measurement running now; at most one at a time.
    pub running: Option<Running>,
    /// How the last one ended.
    pub last: Option<Outcome>,
    seq: u64,
}

impl MeasureState {
    /// Whether camera `id` is being measured now.
    pub fn is_measuring(&self, id: &DeviceId) -> bool {
        self.running.as_ref().is_some_and(|r| &r.device == id)
    }
}
