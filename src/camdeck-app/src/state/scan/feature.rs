//! The scan feature's messages, effects and state in the app (ADR-0046 sections 2 and 7).

use std::time::{Duration, Instant};

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_pano::manifest::ScanMode;

use super::controller::ScanController;
use super::plan::ScanPlan;
use super::types::{FrameMeta, ScanInput, ScanReport, ScanStep, StartError};

/// Who asked for a scan. It decides only whether the session's approval is needed; every
/// other start check is the same for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanOrigin {
    /// The user pressed Start in the scan dialog: the session's approval is needed.
    Dialog,
    /// The 2D map needs the scan: no approval is needed (ADR-0078 section 4).
    Map,
}

/// Messages of the scan feature. Only the scan dialog sends `Approve`; only the dialog and the
/// 2D map send `Start`. No agent or MCP tool can start a scan.
#[derive(Clone, Debug)]
pub enum ScanEvent {
    /// Open the scan dialog for a camera.
    OpenDialog(DeviceId),
    /// Close the scan dialog.
    CloseDialog,
    /// The user accepted the approval text; it lasts for this session.
    Approve,
    /// Start a scan. Refused when a start check fails; a [`ScanOrigin::Dialog`] start also
    /// needs the session's approval.
    Start {
        /// The camera to scan.
        device: DeviceId,
        /// The plan to run.
        plan: ScanPlan,
        /// Who asked for it.
        origin: ScanOrigin,
    },
    /// The Stop button.
    Stop,
    /// The app is closing: park without waiting.
    Shutdown,
    /// A reply from the runner for scan number `seq`.
    Runner {
        /// The scan the reply belongs to; replies of an earlier scan are dropped.
        seq: u64,
        /// What happened.
        input: ScanInput,
    },
}

/// Work for the composition layer. Every variant carries the scan number its reply must
/// carry back in [`ScanEvent::Runner`].
#[derive(Clone, Debug, PartialEq)]
pub enum ScanEffect {
    /// Open a scan folder and its manifest.
    Begin {
        /// Scan number.
        seq: u64,
        /// The scanned camera.
        device: DeviceId,
        /// The plan mode for the manifest.
        mode: ScanMode,
        /// The home preset number.
        home_preset: u32,
        /// Field of view prior in degrees.
        hfov_prior_deg: f64,
        /// Who asked for the scan, for the manifest.
        origin: ScanOrigin,
    },
    /// Send a positioning move.
    Move {
        /// Scan number.
        seq: u64,
        /// The scanned camera.
        device: DeviceId,
        /// The move.
        step: ScanStep,
    },
    /// Send the camera home.
    Park {
        /// Scan number.
        seq: u64,
        /// The scanned camera.
        device: DeviceId,
        /// The home preset.
        home: PresetId,
        /// Send it and do not answer (app shutdown).
        fire_and_forget: bool,
    },
    /// Grab a frame decoded no earlier than `not_before`.
    Capture {
        /// Scan number.
        seq: u64,
        /// The scanned camera.
        device: DeviceId,
        /// The earliest decode time.
        not_before: Instant,
    },
    /// Mask and write the last captured frame.
    Save {
        /// Scan number.
        seq: u64,
        /// What the manifest records about it.
        meta: FrameMeta,
    },
    /// Stitch the saved frames in the helper process.
    Stitch {
        /// Scan number.
        seq: u64,
    },
    /// Compare a live picture of the scanned camera with the panorama. The camera is not moved.
    CheckHome {
        /// Scan number.
        seq: u64,
        /// The scanned camera.
        device: DeviceId,
        /// The earliest decode time of the picture.
        not_before: Instant,
    },
    /// Kill the stitch helper, whether it stitches or looks for the camera's view.
    CancelHelper {
        /// Scan number.
        seq: u64,
    },
    /// Answer with [`ScanInput::Tick`] at `at`.
    WakeAt {
        /// Scan number.
        seq: u64,
        /// When.
        at: Instant,
    },
    /// Write the final manifest and close the scan folder.
    Finish {
        /// Scan number.
        seq: u64,
        /// How it ended.
        report: ScanReport,
    },
}

/// The scan feature's part of the app state.
#[derive(Clone, Debug, Default)]
pub struct ScanState {
    /// The pure state machine and the session's move ledger.
    pub controller: ScanController,
    /// The current scan number; replies of earlier scans are dropped.
    pub(crate) seq: u64,
    /// The user accepted the approval text in this session.
    pub approved: bool,
    /// The camera whose scan dialog is open.
    pub dialog: Option<DeviceId>,
    /// The camera whose tile must go back to its chosen stream.
    pub(crate) restore_stream: Option<DeviceId>,
    /// The last start that was refused.
    pub rejected: Option<StartError>,
    /// How the last scan ended.
    pub last_report: Option<ScanReport>,
    /// The camera of the last scan and when that scan ended.
    pub(crate) ended: Option<(DeviceId, Instant)>,
}

/// After a scan, local detection on its camera stays off this long and then starts a new
/// motion reference (ADR-0046 section 7).
pub const DETECT_GRACE: Duration = Duration::from_secs(5);
/// After a scan, its camera's alarms stay quiet this long: filed and tagged, never toasted.
pub const ALERT_QUIET: Duration = Duration::from_secs(30);

impl ScanState {
    /// `id` is the camera being scanned.
    pub fn is_scanning(&self, id: &DeviceId) -> bool {
        self.controller.is_scanning(id)
    }

    /// Local detection on camera `id` waits at `now`: it is scanned, or its scan ended less
    /// than [`DETECT_GRACE`] ago.
    pub fn holds_detection(&self, id: &DeviceId, now: Instant) -> bool {
        self.is_scanning(id) || self.ended_within(id, now, DETECT_GRACE)
    }

    /// Alarms of camera `id` are quiet at `now`: it is scanned, or its scan ended less than
    /// [`ALERT_QUIET`] ago.
    pub fn holds_alerts(&self, id: &DeviceId, now: Instant) -> bool {
        self.is_scanning(id) || self.ended_within(id, now, ALERT_QUIET)
    }

    fn ended_within(&self, id: &DeviceId, now: Instant, span: Duration) -> bool {
        self.ended
            .as_ref()
            .is_some_and(|(d, at)| d == id && now.saturating_duration_since(*at) < span)
    }
}
