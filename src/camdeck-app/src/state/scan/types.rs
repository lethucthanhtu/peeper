//! What goes in and out of the scan controller (ADR-0046 section 2).

use std::time::Instant;

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{PtzPosition, PtzVelocity};
use camdeck_pano::geom::Thumb;
use camdeck_pano::manifest::{
    Anchor, FrameRecord, Outcome, Pulse, ScanMode, ShiftPx, StitchResult,
};

use super::plan::ScanPlan;

/// One positioning move of a scan.
#[derive(Clone, Debug, PartialEq)]
pub enum ScanStep {
    /// Go to a stored preset.
    Preset(PresetId),
    /// Go to an absolute position. No adapter supports this yet; the type stays open for it.
    Absolute(PtzPosition),
    /// An open-loop continuous move held for `millis`, then stopped.
    Pulse {
        /// Speed and direction of the move.
        velocity: PtzVelocity,
        /// How long the move is held.
        millis: u32,
    },
}

/// Why a scan stops before its plan is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbortReason {
    /// Somebody sent a PTZ command. On the scanning camera the park is skipped; when the
    /// command also moves that camera, the user's move wins over a pulse still running.
    UserMove {
        /// The command was for the scanning camera.
        same_camera: bool,
        /// The command moves the camera (a move, point or preset goto), so it takes the
        /// controls; a preset save or delete does not.
        moves_camera: bool,
    },
    /// The user pressed Stop or closed the scan dialog.
    Stopped,
    /// The camera was removed or disabled.
    DeviceGone,
    /// The live stream stayed down too long, or no fresh frame came twice in a row.
    StreamLost,
    /// Eco mode came on; it would pause the tile while the window is away.
    EcoPaused,
    /// The app is closing; the park is sent without waiting.
    Shutdown,
    /// The scan ran past its deadline.
    Deadline,
    /// Two move commands in a row failed.
    MoveErrors,
    /// The people and vehicle mask could not run, so no frame may be saved.
    PrivacyUnavailable,
    /// A frame could not be written to disk.
    StorageFailed,
    /// The camera's own detector saw something the sweep did not cause.
    DetectorEvent,
    /// A recording started on the scanning camera.
    RecordingStarted,
}

impl AbortReason {
    /// The user took the camera over, so the scan must not move it back.
    pub fn skips_park(self) -> bool {
        matches!(
            self,
            Self::UserMove {
                same_camera: true,
                ..
            }
        )
    }

    /// The user's own command now moves the scanned camera, so a pulse still running leaves
    /// its stop out rather than cut into that move. Every other end still sends the stop.
    pub fn hands_over(self) -> bool {
        matches!(
            self,
            Self::UserMove {
                same_camera: true,
                moves_camera: true,
            }
        )
    }

    /// The stable code written to the manifest's `abort_reason`.
    pub fn code(self) -> &'static str {
        match self {
            Self::UserMove { .. } => "user_move",
            Self::Stopped => "stopped",
            Self::DeviceGone => "device_gone",
            Self::StreamLost => "stream_lost",
            Self::EcoPaused => "eco_paused",
            Self::Shutdown => "shutdown",
            Self::Deadline => "deadline",
            Self::MoveErrors => "move_errors",
            Self::PrivacyUnavailable => "privacy_unavailable",
            Self::StorageFailed => "storage_failed",
            Self::DetectorEvent => "detector_event",
            Self::RecordingStarted => "recording_started",
        }
    }
}

/// Why a frame could not be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveFailure {
    /// The mask model was missing, failed or ran past its deadline.
    Privacy,
    /// Writing the file failed.
    Storage,
}

/// Why a scan was not started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// Another scan is running; only one may run at a time.
    #[error("another scan is running")]
    Busy,
    /// The session's move ledger has no room for a useful scan.
    #[error("the camera has moved enough for now; try again later")]
    BudgetExhausted,
    /// The scan was not approved in this session.
    #[error("approve scanning first")]
    NotApproved,
    /// The camera is not in the list any more.
    #[error("the camera is gone")]
    UnknownCamera,
    /// The camera is recording an event.
    #[error("the camera is recording an event")]
    Recording,
    /// Eco mode is on; it would stop the stream while the window is away.
    #[error("Eco mode is on")]
    Eco,
    /// The camera's stream is not live, so there is no picture to save.
    #[error("the camera's stream is not live")]
    NotLive,
    /// The camera fails the capability check: no preset to park at, or too few presets and
    /// no continuous moves.
    #[error("this camera cannot be scanned")]
    CannotScan,
}

/// An event fed to [`super::ScanController::step`].
#[derive(Clone, Debug)]
pub enum ScanInput {
    /// Start a scan of `device`.
    Start {
        /// The camera to scan.
        device: DeviceId,
        /// What to visit.
        plan: ScanPlan,
    },
    /// The last [`ScanAction::Move`] finished.
    MoveDone,
    /// The last [`ScanAction::Move`] returned an error.
    MoveFailed,
    /// A frame decoded after the asked `not_before` is ready, as a small greyscale thumbnail.
    /// The full frame stays with the runner until [`ScanAction::Save`] or the next capture.
    FrameReady {
        /// The thumbnail of the captured frame.
        thumb: Thumb,
    },
    /// No fresh frame came in time.
    CaptureFailed,
    /// The captured frame was masked and written.
    Saved {
        /// What was written, for the manifest.
        record: FrameRecord,
    },
    /// The captured frame could not be masked or written.
    SaveFailed(SaveFailure),
    /// The park move finished.
    ParkDone,
    /// The park move returned an error.
    ParkFailed,
    /// The stitcher reported progress.
    StitchProgress {
        /// Units done.
        done: u32,
        /// Units in total.
        total: u32,
    },
    /// The stitcher finished.
    StitchDone(StitchResult),
    /// The stitcher failed; the text is a short reason for the user.
    StitchFailed(String),
    /// The check asked for by [`ScanAction::CheckHome`] ended.
    HomeChecked(HomeCheck),
    /// The scanning camera's live stream went down.
    StreamDown,
    /// The scanning camera's live stream is back.
    StreamUp,
    /// Time passed; timers are checked.
    Tick,
    /// Stop the scan.
    Abort(AbortReason),
}

/// What a live picture said about the camera being back at home.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeCheck {
    /// It shows the view of the home frame.
    Home,
    /// It shows another part of the panorama.
    Elsewhere,
    /// It could not be placed, so it proves nothing.
    Unknown,
}

/// The facts of one frame to save, filled in by the controller.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameMeta {
    /// Position in the manifest's frame list.
    pub index: u32,
    /// How to come back to this view.
    pub anchor: Anchor,
    /// Time from move done to the capture.
    pub settle_ms: u32,
    /// The picture was still changing when it was taken.
    pub unstable: bool,
    /// The pulse that led here (relative mode).
    pub pulse: Option<Pulse>,
    /// The image shift that pulse made (relative mode).
    pub measured_shift: Option<ShiftPx>,
}

/// What the controller asks the runner to do.
#[derive(Clone, Debug, PartialEq)]
pub enum ScanAction {
    /// The scan started.
    Started,
    /// The scan was not started.
    Rejected(StartError),
    /// Send a positioning move to the scanning camera.
    Move(ScanStep),
    /// Take a frame decoded no earlier than `not_before` and answer with
    /// [`ScanInput::FrameReady`] or [`ScanInput::CaptureFailed`].
    Capture {
        /// The earliest decode time the frame may have.
        not_before: Instant,
    },
    /// Mask the last captured frame and write it, then answer with [`ScanInput::Saved`] or
    /// [`ScanInput::SaveFailed`].
    Save(FrameMeta),
    /// Send the camera to its home preset.
    Park {
        /// The home preset.
        home: PresetId,
        /// Send it and do not wait (app shutdown).
        fire_and_forget: bool,
    },
    /// Stitch the saved frames.
    Stitch,
    /// Kill the stitch helper, whether it stitches or looks for the camera's view.
    CancelHelper,
    /// Compare a picture decoded no earlier than `not_before` with the panorama, without
    /// moving the camera, and answer with [`ScanInput::HomeChecked`].
    CheckHome {
        /// The earliest decode time the picture may have.
        not_before: Instant,
    },
    /// Send [`ScanInput::Tick`] at this time.
    WakeAt(Instant),
    /// The scan is over.
    Finished(ScanReport),
}

/// How a scan ended, for the manifest and the user.
#[derive(Clone, Debug, PartialEq)]
pub struct ScanReport {
    /// The scanned camera.
    pub device: DeviceId,
    /// The plan mode.
    pub mode: ScanMode,
    /// Done, aborted or failed.
    pub outcome: Outcome,
    /// Set when aborted.
    pub abort_reason: Option<AbortReason>,
    /// A short reason when failed.
    pub failure: Option<String>,
    /// The home preset number.
    pub home_preset: u32,
    /// Every frame written.
    pub frames: Vec<FrameRecord>,
    /// Plan steps that were not saved (skipped by the user or failed once).
    pub skipped_steps: Vec<u32>,
    /// The stitch result when stitching ran.
    pub stitch: Option<StitchResult>,
    /// Moves sent, the park included.
    pub moves: u32,
    /// The park was not sent because the user took the camera over.
    pub park_skipped: bool,
    /// The camera answered the park without an error. That is no proof that it arrived.
    pub home_answered: bool,
    /// Whether the camera is back at home: `Some(true)` when a picture taken after the park
    /// showed it there, `Some(false)` when the park returned an error or the picture showed it
    /// elsewhere, and `None` when nothing proved either.
    pub parked: Option<bool>,
    /// The move budget ended the plan early.
    pub budget_cut: bool,
}

/// What the scan is doing now, for the progress line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanPhase {
    /// A move is running.
    Moving,
    /// Waiting for the picture to settle, or taking it.
    Capturing,
    /// Masking and writing a frame.
    Saving,
    /// Waiting before the next move.
    CoolingDown,
    /// Going back to the home preset.
    Parking,
    /// Stitching the panorama.
    Stitching,
    /// Comparing a live picture with the panorama to see that the camera is back at home.
    Checking,
}

/// A snapshot of a running scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanStatus {
    /// The scanned camera.
    pub device: DeviceId,
    /// What it is doing.
    pub phase: ScanPhase,
    /// Moves sent so far, the park included.
    pub moves: u32,
    /// Frames written.
    pub frames: u32,
    /// Stitch progress `(done, total)` while stitching.
    pub stitch: Option<(u32, u32)>,
}
