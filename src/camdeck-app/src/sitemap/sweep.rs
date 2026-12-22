//! "Sweep PTZ cameras first" before Build map (ADR-0064 P1, owner decision: the map uses PTZ to
//! sweep when the camera can).
//!
//! The owner ticks the option and presses Build map; the UI sends the approval and a list of
//! ready plans. This module runs a panorama scan on each camera one after another, through the
//! scan feature and nothing else: every move is the scan's own approved `Start`, so the map
//! still never commands a camera by itself and no agent or MCP tool can begin a sweep. When a
//! scan finishes, its pan range becomes a [`PanReach`] for the camera; when the list is empty
//! the normal still-based build starts. A scan that is refused, stopped or fails ends the sweep
//! early and the build still runs, with a short reason (no camera name) for the owner.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use camdeck_core::ids::DeviceId;
use camdeck_pano::manifest::{Anchor, Outcome, StitchResult, StitchStatus};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::PanReach;

use super::update::{key_of, start};
use crate::state::scan::{
    AbortReason, ScanEvent, ScanOrigin, ScanPlan, ScanReport, StartError, reduce_at,
};
use crate::state::{AppState, Effect};

/// Why the sweep ended before every camera was scanned. Never names a camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// No camera could be swept, so only stills were used.
    NoCamera,
    /// The scan feature would not start a scan.
    Refused(StartError),
    /// A scan was stopped or ended early.
    Aborted(AbortReason),
    /// A scan or its stitch did not work, or gave no usable range.
    Failed,
}

/// Where the sweep is: the cameras still to scan, the one scanning now and what was learned.
#[derive(Clone, Debug, Default)]
pub struct Sweep {
    /// Cameras still to scan, with the plan the owner approved for each.
    pending: VecDeque<(DeviceId, ScanPlan)>,
    /// The camera being scanned now.
    current: Option<DeviceId>,
    /// How many cameras the sweep started with.
    total: usize,
    /// How many scans have finished.
    done: usize,
    /// Pan ranges learned so far, waiting for the build to put them on the map.
    reaches: BTreeMap<CameraKey, PanReach>,
    /// Why the last sweep fell back to stills, until the next build starts.
    note: Option<Fallback>,
}

impl Sweep {
    /// A sweep is running: a scan is going or one is waiting its turn.
    pub fn is_active(&self) -> bool {
        self.current.is_some() || !self.pending.is_empty()
    }

    /// The camera being scanned now.
    pub fn current(&self) -> Option<&DeviceId> {
        self.current.as_ref()
    }

    /// Which camera of how many is being scanned, counting from 1; `None` when no sweep runs.
    pub fn position(&self) -> Option<(usize, usize)> {
        self.is_active()
            .then(|| ((self.done + 1).min(self.total), self.total))
    }

    /// Why the last sweep fell back to stills; `None` when it went through or none ran.
    pub fn note(&self) -> Option<Fallback> {
        self.note
    }

    /// A new build begins: forget the last sweep's reason and any ranges it did not use.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Hands the pan ranges learned in this sweep to the map that was just solved.
    pub(super) fn take_reaches(&mut self) -> BTreeMap<CameraKey, PanReach> {
        std::mem::take(&mut self.reaches)
    }
}

/// The owner asked to sweep `plans` (one per scannable PTZ camera) and then build.
///
/// Nothing runs when the map is read-only or a build or sweep is already going. With no plan
/// the build runs on stills alone and the note says why. The caller must have sent the session
/// approval first; without it the scan feature refuses the first start and the build falls back.
pub(super) fn begin(
    state: &mut AppState,
    plans: Vec<(DeviceId, ScanPlan)>,
    now: Instant,
) -> Vec<Effect> {
    let s = &state.sitemap;
    if s.read_only || s.build.is_busy() || s.sweep.is_active() {
        return Vec::new();
    }
    state.sitemap.sweep.reset();
    if plans.is_empty() {
        state.sitemap.sweep.note = Some(Fallback::NoCamera);
        return start(state);
    }
    let sweep = &mut state.sitemap.sweep;
    sweep.total = plans.len();
    sweep.pending = plans.into();
    next(state, now)
}

/// The scan feature finished a scan. Records the camera's reach and moves on to the next camera
/// or the still build; does nothing unless this is the scan the sweep started.
pub(crate) fn scan_finished(
    state: &mut AppState,
    report: &ScanReport,
    now: Instant,
) -> Vec<Effect> {
    if state.sitemap.sweep.current.as_ref() != Some(&report.device) {
        return Vec::new();
    }
    state.sitemap.sweep.current = None;
    state.sitemap.sweep.done += 1;
    match (report.outcome, reach_of(report)) {
        (Outcome::Done, Some(reach)) => {
            let cam = key_of(state, &report.device);
            state.sitemap.sweep.reaches.insert(cam, reach);
            next(state, now)
        }
        (Outcome::Aborted, _) if report.abort_reason == Some(AbortReason::Shutdown) => {
            // The app is closing: no build now.
            state.sitemap.sweep.reset();
            Vec::new()
        }
        (Outcome::Aborted, _) => {
            let why = report
                .abort_reason
                .map_or(Fallback::Failed, Fallback::Aborted);
            give_up(state, why)
        }
        (Outcome::Done | Outcome::Failed, _) => give_up(state, Fallback::Failed),
    }
}

/// The owner pressed Cancel while the sweep runs: the running scan stops (the camera goes
/// back to its start position) and no build follows.
pub(super) fn cancel(state: &mut AppState, now: Instant) -> Vec<Effect> {
    state.sitemap.sweep.reset();
    reduce_at(state, ScanEvent::Stop, now)
}

/// Starts the next scan, or the build when none is left.
fn next(state: &mut AppState, now: Instant) -> Vec<Effect> {
    let Some((device, plan)) = state.sitemap.sweep.pending.pop_front() else {
        return finish(state);
    };
    state.sitemap.sweep.current = Some(device.clone());
    state.scan.rejected = None;
    let mut fx = reduce_at(
        state,
        ScanEvent::Start {
            device: device.clone(),
            plan,
            origin: ScanOrigin::Map,
        },
        now,
    );
    if !state.scan.is_scanning(&device) {
        let why = state
            .scan
            .rejected
            .map_or(Fallback::Failed, Fallback::Refused);
        state.sitemap.sweep.current = None;
        fx.extend(give_up(state, why));
    }
    fx
}

/// Drops the cameras not yet scanned, notes why and builds from what there is.
fn give_up(state: &mut AppState, why: Fallback) -> Vec<Effect> {
    state.sitemap.sweep.pending.clear();
    state.sitemap.sweep.note = Some(why);
    finish(state)
}

/// The sweep is over: the still-based build starts.
fn finish(state: &mut AppState) -> Vec<Effect> {
    state.sitemap.sweep.current = None;
    start(state)
}

/// The pan range a finished scan gives, or `None` when the stitch is missing or not usable.
///
/// The range is the panorama's yaw extent, turned so that 0 is where the scan's home frame
/// points (the frame taken at the home preset), when that frame was placed. The share of
/// placed frames and a cut-short scan decide the confidence word.
fn reach_of(report: &ScanReport) -> Option<PanReach> {
    let stitch = report
        .stitch
        .as_ref()
        .filter(|s| s.status == StitchStatus::Ok)?;
    let placed = stitch.poses.len();
    if placed < 2 {
        return None;
    }
    let total = placed + stitch.unregistered.len();
    let share = placed as f32 / total as f32;
    let home = home_yaw(report, stitch);
    let [from, to] = stitch.yaw_range_deg;
    PanReach::from_scan(
        (from - home) as f32,
        (to - home) as f32,
        share,
        report.budget_cut,
    )
}

/// The yaw of the frame taken at the home preset, or 0 when that frame was not placed.
fn home_yaw(report: &ScanReport, stitch: &StitchResult) -> f64 {
    report
        .frames
        .iter()
        .find(|f| f.anchor == Anchor::Preset(report.home_preset))
        .and_then(|f| stitch.poses.iter().find(|p| p.index == f.index))
        .map_or(0.0, |p| p.yaw)
}
