//! The state of one running scan.

use std::time::Instant;

use camdeck_core::ids::DeviceId;
use camdeck_pano::geom::Thumb;
use camdeck_pano::manifest::{FrameRecord, Outcome, StitchResult};

use super::plan::ScanPlan;
use super::route::{Route, Stop};
use super::types::{AbortReason, ScanReport};

/// What follows a cooldown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// The next stop of the route.
    Next,
    /// The last stop again, after a move error.
    Retry,
    /// The park.
    Park,
}

/// Where a running scan is.
#[derive(Clone, Debug)]
pub(crate) enum Phase {
    /// A positioning move is running.
    Moving,
    /// The move is done; frames are probed until the picture is still.
    Settling {
        done_at: Instant,
        last: Option<Thumb>,
    },
    /// The frame is being masked and written.
    Saving,
    /// Waiting before the next move.
    Cooldown { until: Instant, then: Then },
    /// The park move is running.
    Parking,
    /// The stitcher is running.
    Stitching,
    /// A live picture is compared with the panorama, no longer than `until`.
    Checking { until: Instant },
}

/// One running scan.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub device: DeviceId,
    pub plan: ScanPlan,
    pub route: Route,
    pub started: Instant,
    pub phase: Phase,
    pub current: Option<Stop>,
    pub last_done: Option<Instant>,
    pub frames: Vec<FrameRecord>,
    pub skipped: Vec<u32>,
    /// Moves sent, the park included.
    pub moves: u32,
    /// Move errors in a row.
    pub errors: u32,
    /// Captures without a fresh frame in a row.
    pub capture_errors: u32,
    pub abort: Option<AbortReason>,
    pub stream_down: Option<Instant>,
    pub stitch_progress: Option<(u32, u32)>,
    pub stitch: Option<StitchResult>,
    pub budget_cut: bool,
    pub park_skipped: bool,
    /// When the camera answered that it goes home.
    pub home_answered: Option<Instant>,
    /// Someone moved the camera by hand after that answer.
    pub left_home: bool,
    /// Whether the camera is at home; see [`ScanReport::parked`].
    pub parked: Option<bool>,
}

impl Run {
    pub fn new(device: DeviceId, plan: ScanPlan, now: Instant) -> Self {
        Self {
            device,
            route: Route::new(&plan),
            plan,
            started: now,
            phase: Phase::Moving,
            current: None,
            last_done: None,
            frames: Vec::new(),
            skipped: Vec::new(),
            moves: 0,
            errors: 0,
            capture_errors: 0,
            abort: None,
            stream_down: None,
            stitch_progress: None,
            stitch: None,
            budget_cut: false,
            park_skipped: false,
            home_answered: None,
            left_home: false,
            parked: None,
        }
    }

    pub fn into_report(self, outcome: Outcome, failure: Option<String>) -> ScanReport {
        ScanReport {
            device: self.device,
            mode: self.plan.mode(),
            outcome,
            abort_reason: self.abort.filter(|_| outcome == Outcome::Aborted),
            failure,
            home_preset: self.plan.home.number,
            frames: self.frames,
            skipped_steps: self.skipped,
            stitch: self.stitch,
            moves: self.moves,
            park_skipped: self.park_skipped,
            home_answered: self.home_answered.is_some(),
            parked: self.parked,
            budget_cut: self.budget_cut,
        }
    }
}
