//! The panorama scans the map runs before a build: "Sweep PTZ cameras first" (ADR-0064 P1), and
//! the pass over the cameras that are due while the Map is open (ADR-0078 section 4,
//! [`super::due_plans`]).
//!
//! This module gets a list of ready plans and scans each camera one after another, through the
//! scan feature and nothing else: every move belongs to a scan started with
//! [`ScanOrigin::Map`], which needs no session approval but passes every other start check. No
//! agent or MCP tool can begin a sweep. When a scan finishes, its pan range becomes a
//! [`PanReach`] for the camera; when the list is empty the normal still-based build starts.
//!
//! A scan that is refused or fails is noted (without a camera name) and the next camera gets its
//! turn. When the owner stops a scan or moves a camera by hand, the sweep ends and the build
//! runs. The map's own pass also keeps a [`ScanRecord`] of each scan, and a camera moves only
//! after its `Started` record is on the disk.

use std::collections::{BTreeMap, VecDeque};

use camdeck_core::ids::DeviceId;
use camdeck_pano::manifest::{Anchor, Outcome, StitchResult, StitchStatus};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::PanReach;

use super::Now;
use super::analysis::{CameraAnalysis, fill_fov};
use super::facing::after_scan::{self, Turned};
use super::scan_record::{ScanRecord, ScanState};
use super::update::{key_of, start, wrap};
use crate::state::scan::{
    AbortReason, ScanEvent, ScanOrigin, ScanPlan, ScanReport, StartError, reduce_at,
};
use crate::state::{AppState, Effect};

/// Why a camera of the sweep gave no pan range; the last reason counts. Never names a camera.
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

/// A camera about to be scanned, once its `Started` record is on the disk.
#[derive(Clone, Debug)]
struct Waiting {
    device: DeviceId,
    plan: ScanPlan,
    /// The record it had before.
    previous: Option<ScanRecord>,
    /// The save to wait for.
    ticket: u64,
}

/// Where the sweep is: the cameras still to scan, the one scanning now and what was learned.
#[derive(Clone, Debug, Default)]
pub struct Sweep {
    /// Cameras still to scan, with the plan for each.
    pending: VecDeque<(DeviceId, ScanPlan)>,
    /// The camera whose `Started` record is being written; it has not moved yet.
    waiting: Option<Waiting>,
    /// The camera being scanned now.
    current: Option<DeviceId>,
    /// The open Map began this by itself: every scan is recorded before and after.
    by_map: bool,
    /// The owner pressed Cancel; the running scan is on its way home.
    stopping: bool,
    /// How many cameras the sweep started with.
    total: usize,
    /// How many scans have finished.
    done: usize,
    /// Pan ranges learned so far, waiting for the build to put them on the map.
    reaches: BTreeMap<CameraKey, PanReach>,
    /// Why a camera was not swept, until the next build starts.
    note: Option<Fallback>,
    /// What this session did to the direction of each camera. It outlives the sweep.
    pub(super) turned: BTreeMap<CameraKey, Turned>,
}

impl Sweep {
    /// A sweep is running: a scan is going or one is waiting its turn.
    pub fn is_active(&self) -> bool {
        self.current.is_some() || self.waiting.is_some() || !self.pending.is_empty()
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

    /// Why the last sweep missed a camera; `None` when it went through or none ran.
    pub fn note(&self) -> Option<Fallback> {
        self.note
    }

    /// A new build begins: forget the last sweep's reason and any ranges it did not use.
    pub(super) fn reset(&mut self) {
        *self = Self {
            turned: std::mem::take(&mut self.turned),
            ..Self::default()
        };
    }

    /// `analyses` with the fields of view this sweep's scans measured, for the build that
    /// follows it.
    pub(super) fn with_fov<'a>(
        &self,
        analyses: impl Iterator<Item = &'a CameraAnalysis>,
    ) -> Vec<CameraAnalysis> {
        analyses
            .cloned()
            .map(|mut a| {
                fill_fov(&mut a.hfov_deg, self.reaches.get(&a.cam));
                a
            })
            .collect()
    }

    /// Hands the pan ranges learned in this sweep to the map that was just solved.
    pub(super) fn take_reaches(&mut self) -> BTreeMap<CameraKey, PanReach> {
        std::mem::take(&mut self.reaches)
    }
}

/// A new sweep may begin: the map can be written and no build or sweep is going.
pub(super) fn may_begin(state: &AppState) -> bool {
    let s = &state.sitemap;
    !(s.read_only || s.build.is_busy() || s.sweep.is_active())
}

/// The owner asked to sweep `plans` (one per scannable PTZ camera) and then build.
///
/// Nothing runs unless [`may_begin`]. With no plan the build runs on stills alone and the note
/// says why. No session approval is needed, and the sweep never grants one for later dialog
/// scans.
pub(super) fn begin(
    state: &mut AppState,
    plans: Vec<(DeviceId, ScanPlan)>,
    now: Now,
) -> Vec<Effect> {
    if !may_begin(state) {
        return Vec::new();
    }
    if plans.is_empty() {
        state.sitemap.sweep.reset();
        state.sitemap.sweep.note = Some(Fallback::NoCamera);
        return start(state);
    }
    run(state, plans, false, now)
}

/// The open Map scans the cameras that are due, then builds. The caller checked [`may_begin`]
/// and that `plans` is not empty.
pub(super) fn begin_due(
    state: &mut AppState,
    plans: Vec<(DeviceId, ScanPlan)>,
    now: Now,
) -> Vec<Effect> {
    run(state, plans, true, now)
}

fn run(
    state: &mut AppState,
    plans: Vec<(DeviceId, ScanPlan)>,
    by_map: bool,
    now: Now,
) -> Vec<Effect> {
    let sweep = &mut state.sitemap.sweep;
    sweep.reset();
    sweep.total = plans.len();
    sweep.pending = plans.into();
    sweep.by_map = by_map;
    next(state, now)
}

/// The scan feature finished a scan. When it is the sweep's own, notes how it went and moves on
/// to the next camera or the still build. A scan the owner started elsewhere only leaves a
/// record, and only when it went through.
pub(crate) fn scan_finished(state: &mut AppState, report: &ScanReport, now: Now) -> Vec<Effect> {
    let cam = key_of(state, &report.device);
    after_scan::scan_ended(&mut state.sitemap, &cam, report.parked == Some(true));
    if state.sitemap.sweep.current.as_ref() != Some(&report.device) {
        return other_scan_finished(state, report, now);
    }
    let sweep = &mut state.sitemap.sweep;
    sweep.current = None;
    sweep.done += 1;
    let (went, then) = verdict(report, sweep.stopping);
    let mut fx = if sweep.by_map || went == ScanState::Done {
        record_end(state, report, went, now)
    } else {
        Vec::new()
    };
    match then {
        Then::Next => {}
        Then::Build => state.sitemap.sweep.pending.clear(),
        Then::Quit => {
            state.sitemap.sweep.reset();
            return fx;
        }
    }
    learn(state, report);
    fx.extend(next(state, now));
    fx
}

/// A scan the sweep did not start is over. If it went through while the same camera waited for
/// its turn to begin, that camera is done.
fn other_scan_finished(state: &mut AppState, report: &ScanReport, now: Now) -> Vec<Effect> {
    if report.outcome != Outcome::Done {
        return Vec::new();
    }
    let mut fx = record_end(state, report, ScanState::Done, now);
    let sweep = &mut state.sitemap.sweep;
    if sweep
        .waiting
        .take_if(|w| w.device == report.device)
        .is_some()
    {
        sweep.done += 1;
        fx.extend(next(state, now));
    }
    fx
}

/// What follows the end of a scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// The next camera, or the build when none is left.
    Next,
    /// The build; the cameras not yet scanned are left alone.
    Build,
    /// Nothing: the app is closing.
    Quit,
}

/// The record and the next step for a scan that ended. `stopping`: the owner pressed Cancel on
/// the map, whatever the scan itself gives as its reason.
fn verdict(report: &ScanReport, stopping: bool) -> (ScanState, Then) {
    let why = report.abort_reason;
    match (report.outcome, why) {
        (Outcome::Done, _) => (ScanState::Done, Then::Next),
        (_, Some(AbortReason::Shutdown)) if stopping => (ScanState::Declined, Then::Quit),
        (_, Some(AbortReason::Shutdown)) => (ScanState::Interrupted, Then::Quit),
        _ if stopping || why == Some(AbortReason::Stopped) => (ScanState::Declined, Then::Build),
        (
            _,
            Some(AbortReason::UserMove {
                same_camera: true, ..
            }),
        ) => (ScanState::Declined, Then::Build),
        (_, Some(AbortReason::UserMove { .. })) => (ScanState::Failed, Then::Build),
        _ => (ScanState::Failed, Then::Next),
    }
}

/// Keeps the pan range of a finished scan, or the reason there is none.
fn learn(state: &mut AppState, report: &ScanReport) {
    let why = match (report.outcome, reach_of(report)) {
        (Outcome::Done, Some(reach)) => {
            let cam = key_of(state, &report.device);
            state.sitemap.sweep.reaches.insert(cam, reach);
            return;
        }
        (Outcome::Aborted, _) => report
            .abort_reason
            .map_or(Fallback::Failed, Fallback::Aborted),
        (Outcome::Done | Outcome::Failed, _) => Fallback::Failed,
    };
    state.sitemap.sweep.note = Some(why);
}

/// Writes how a scan went.
fn record_end(state: &mut AppState, report: &ScanReport, went: ScanState, now: Now) -> Vec<Effect> {
    let cam = key_of(state, &report.device);
    wrap(state.sitemap.scans.ended(cam, report, went, now.unix))
}

/// The owner pressed Cancel while the sweep runs: no further camera starts, the running scan
/// stops (the camera goes back to its start position) and then the still build runs.
pub(super) fn cancel(state: &mut AppState, now: Now) -> Vec<Effect> {
    if state.sitemap.sweep.waiting.is_some() {
        return abandon(state);
    }
    state.sitemap.sweep.pending.clear();
    state.sitemap.sweep.stopping = true;
    reduce_at(state, ScanEvent::Stop, now.tick)
}

/// [`cancel`] for the pass the open Map began by itself. Any other scan goes on.
pub(super) fn cancel_by_map(state: &mut AppState, now: Now) -> Vec<Effect> {
    let sweep = &state.sitemap.sweep;
    // `by_map` outlives the pass, and a stop without one would reach a scan of the dialog.
    if !(sweep.by_map && sweep.is_active()) {
        return Vec::new();
    }
    cancel(state, now)
}

/// The Map screen was left: no further camera starts, in a sweep the owner asked for too
/// (ADR-0078 section 4). The running scan goes on, and the still build follows it.
pub(super) fn leave(state: &mut AppState) -> Vec<Effect> {
    state.sitemap.sweep.pending.clear();
    abandon(state)
}

/// Gives up the camera that waits for its `Started` record, puts its last record back and
/// builds. Does nothing when no camera waits.
fn abandon(state: &mut AppState) -> Vec<Effect> {
    let Some(waiting) = state.sitemap.sweep.waiting.take() else {
        return Vec::new();
    };
    state.sitemap.sweep.pending.clear();
    let mut fx = put_back(state, &waiting.device, waiting.previous);
    fx.extend(finish(state));
    fx
}

/// A camera that did not move keeps the record it had before.
fn put_back(state: &mut AppState, device: &DeviceId, last: Option<ScanRecord>) -> Vec<Effect> {
    let cam = key_of(state, device);
    wrap(state.sitemap.scans.set(cam, last))
}

/// A save of the records ended. The camera that waits for it starts now, or never when the
/// write failed: a camera must not move without a record of it.
pub(super) fn record_saved(state: &mut AppState, ticket: u64, ok: bool, now: Now) -> Vec<Effect> {
    if !ok {
        state.sitemap.scans.write_failed();
        return abandon(state);
    }
    // A later save holds the record of an earlier one too.
    let waiting = &mut state.sitemap.sweep.waiting;
    let Some(w) = waiting.take_if(|w| w.ticket <= ticket) else {
        return Vec::new();
    };
    start_scan(state, w.device, w.plan, w.previous, now)
}

/// Turns to the next camera, or to the build when none is left. The map's own pass first
/// writes that the scan started and waits for the answer ([`record_saved`]).
fn next(state: &mut AppState, now: Now) -> Vec<Effect> {
    let sweep = &mut state.sitemap.sweep;
    if sweep.by_map && state.sitemap.scans.trusted().is_none() {
        sweep.pending.clear();
    }
    let Some((device, plan)) = sweep.pending.pop_front() else {
        return finish(state);
    };
    if !sweep.by_map {
        return start_scan(state, device, plan, None, now);
    }
    let cam = key_of(state, &device);
    let scans = &mut state.sitemap.scans;
    let previous = scans.get(&cam);
    let fx = wrap(scans.started(cam, now.unix));
    state.sitemap.sweep.waiting = Some(Waiting {
        device,
        plan,
        previous,
        ticket: state.sitemap.scans.ticket(),
    });
    fx
}

/// Starts the scan of one camera. A refusal comes before the first move, so it leaves the
/// record the camera had (`previous`), and the next camera gets its turn.
fn start_scan(
    state: &mut AppState,
    device: DeviceId,
    plan: ScanPlan,
    previous: Option<ScanRecord>,
    now: Now,
) -> Vec<Effect> {
    state.sitemap.sweep.current = Some(device.clone());
    // The scan dialog shows this field, so a refusal here must not replace what it says.
    let in_dialog = state.scan.rejected.take();
    let mut fx = reduce_at(
        state,
        ScanEvent::Start {
            device: device.clone(),
            plan,
            origin: ScanOrigin::Map,
        },
        now.tick,
    );
    let refused = state.scan.rejected.take();
    let ended = state.sitemap.sweep.current.as_ref() != Some(&device);
    if ended || (refused.is_none() && state.scan.is_scanning(&device)) {
        return fx;
    }
    state.scan.rejected = in_dialog;
    let sweep = &mut state.sitemap.sweep;
    sweep.current = None;
    sweep.done += 1;
    sweep.note = Some(refused.map_or(Fallback::Failed, Fallback::Refused));
    if sweep.by_map {
        fx.extend(put_back(state, &device, previous));
    }
    fx.extend(next(state, now));
    fx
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
    .map(|reach| reach.with_hfov(stitch.hfov_deg))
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
