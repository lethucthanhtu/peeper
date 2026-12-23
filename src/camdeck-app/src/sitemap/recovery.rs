//! Sends a camera home that a crash left turned away during a scan (ADR-0078 section 4).
//!
//! A scan whose record is interrupted and whose return home was not confirmed may have left its
//! camera looking anywhere. At the next opening of the Map the camera is sent home, once, before
//! any scan starts. The try is written to the disk first and the command waits for the answer
//! (as a scan does), so another crash never makes it a second one. A manual PTZ command on the
//! camera cancels it for good, also while the command still waits for the camera; only a command
//! that went out already cannot be called back.
//!
//! The camera's answer only acknowledges the command. It is no proof that the camera arrived, so
//! the record keeps the return as not confirmed.
//!
//! This is the only place that creates [`SitemapEffect::SendHome`].

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_sitemap::CameraKey;

use super::auto_scan::proceed;
use super::update::{key_of, wrap};
use super::{Now, SitemapEffect, Visit};
use crate::state::{AppState, Effect, PtzCmd};

/// Says that a command must not go out any more. Every clone is the same flag, so it also reaches
/// a command that waits for its camera already.
#[derive(Clone, Debug, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub(crate) fn set(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub(crate) fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Equal when it is the same flag, not when both are set.
impl PartialEq for CancelFlag {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Which camera is going home, and what was heard before the records were read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Recovery {
    current: Option<Homeward>,
    /// Cameras that got a manual command before the records were read.
    moved: BTreeSet<CameraKey>,
}

/// The camera that is going home.
#[derive(Clone, Debug)]
struct Homeward {
    cam: CameraKey,
    device: DeviceId,
    home: PresetId,
    /// The ticket of the save, and then of the command.
    ticket: u64,
    phase: Phase,
    /// A manual command came in between: the camera is the owner's now.
    cancelled: CancelFlag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The try is being written to the disk; nothing was sent yet.
    Saving,
    /// The command is on its way.
    Sending,
}

impl Recovery {
    /// Whether a camera is going home. No scan starts meanwhile.
    pub(crate) fn is_busy(&self) -> bool {
        self.current.is_some()
    }

    /// Takes the camera whose try was waiting for the save `ticket`. A later save holds the
    /// record of an earlier one too.
    fn take_saved(&mut self, ticket: u64) -> Option<Homeward> {
        self.current
            .take_if(|c| c.phase == Phase::Saving && c.ticket <= ticket)
    }
}

/// Picks the next camera that has to go home and writes that it is being tried. Nothing happens
/// while a camera is on its way or something else uses the cameras.
pub(super) fn next(state: &mut AppState) -> Vec<Effect> {
    let map = &state.sitemap;
    if map.recovery.is_busy() || !map.scans.any_needs_home() || !is_free(state) {
        return Vec::new();
    }
    let Some((cam, device, home)) = pick(state) else {
        return Vec::new();
    };
    let save = settle(state, &cam, true);
    state.sitemap.recovery.current = Some(Homeward {
        cam,
        device,
        home,
        ticket: state.sitemap.scans.ticket(),
        phase: Phase::Saving,
        cancelled: CancelFlag::default(),
    });
    wrap(save)
}

/// Writing the records ended. The camera whose try is on the disk now gets its command, unless
/// a manual command came first or it may not turn any more.
pub(super) fn record_saved(state: &mut AppState, ticket: u64, ok: bool, now: Now) -> Vec<Effect> {
    if !ok {
        return save_failed(state);
    }
    let Some(mut current) = state.sitemap.recovery.take_saved(ticket) else {
        return Vec::new();
    };
    if current.cancelled.is_set() {
        return proceed(state, now);
    }
    if !(is_free(state)
        && may_turn(state, &current.device)
        && may_exist(state, &current.device, &current.home))
    {
        let mut fx = wrap(settle(state, &current.cam, false));
        fx.extend(proceed(state, now));
        return fx;
    }
    state.note_own_move(&current.device, Some(current.home.clone()));
    let send = SitemapEffect::SendHome {
        device: current.device.clone(),
        preset: current.home.clone(),
        ticket: current.ticket,
        cancelled: current.cancelled.clone(),
    };
    current.phase = Phase::Sending;
    state.sitemap.recovery.current = Some(current);
    wrap([send])
}

/// The try is not on the disk, so nothing moves, now or later in this session. In memory the
/// camera still has to go home, as the file says.
fn save_failed(state: &mut AppState) -> Vec<Effect> {
    state.sitemap.scans.write_failed();
    // The save this returns is left out: writing just failed.
    put_back(state);
    Vec::new()
}

/// Sending the camera home ended, well or not: it is not tried again, and the record stays as it
/// is. Then the next camera has its turn, or the scans that are due.
pub(super) fn answered(state: &mut AppState, ticket: u64, now: Now) -> Vec<Effect> {
    let current = &mut state.sitemap.recovery.current;
    let sent = current.take_if(|c| c.phase == Phase::Sending && c.ticket == ticket);
    if sent.is_none() {
        return Vec::new();
    }
    proceed(state, now)
}

/// The Map was left. A camera that was not sent yet waits for the next opening; one that is on
/// its way goes on.
pub(super) fn leave(state: &mut AppState) -> Vec<Effect> {
    wrap(put_back(state))
}

/// Gives up the camera that was not sent yet; unless a manual command came first, it still has
/// to go home.
fn put_back(state: &mut AppState) -> Option<SitemapEffect> {
    let current = state.sitemap.recovery.take_saved(u64::MAX)?;
    if current.cancelled.is_set() {
        return None;
    }
    settle(state, &current.cam, false)
}

/// A PTZ command of someone else on camera `id`: from now on it stands where they want it.
///
/// Before the records were read this also asks for them, so that the camera is not sent home in
/// a later session either.
pub(crate) fn on_manual(state: &mut AppState, id: &DeviceId, cmd: &PtzCmd) -> Vec<Effect> {
    match cmd {
        PtzCmd::RenamePreset { .. } => return Vec::new(),
        PtzCmd::Move(_)
        | PtzCmd::Point { .. }
        | PtzCmd::Goto(_)
        | PtzCmd::Stop
        | PtzCmd::SavePreset(_)
        | PtzCmd::DeletePreset(_) => {}
    }
    // Runs for every PTZ command: nearly always there is nothing to cancel.
    let map = &state.sitemap;
    let known = map.scans.records().is_some();
    if known && !map.recovery.is_busy() && !map.scans.any_needs_home() {
        return Vec::new();
    }
    let cam = key_of(state, id);
    let map = &mut state.sitemap;
    if let Some(current) = map.recovery.current.as_ref().filter(|c| c.cam == cam) {
        current.cancelled.set();
        return Vec::new();
    }
    if !known {
        map.recovery.moved.insert(cam);
        return wrap(map.scans.request());
    }
    wrap(cancel(state, &cam))
}

/// The records were read: cancels the way home of every camera that was moved before.
pub(super) fn loaded(state: &mut AppState) -> Vec<Effect> {
    let moved = std::mem::take(&mut state.sitemap.recovery.moved);
    let mut save = None;
    for cam in &moved {
        // Each save holds all records, so the last one is enough.
        save = cancel(state, cam).or(save);
    }
    wrap(save)
}

/// Nobody sends `cam` home any more, if somebody was going to.
fn cancel(state: &mut AppState, cam: &CameraKey) -> Option<SitemapEffect> {
    if !state.sitemap.scans.get(cam)?.needs_home() {
        return None;
    }
    settle(state, cam, true)
}

/// Notes in the record of `cam` whether its way home is settled.
fn settle(state: &mut AppState, cam: &CameraKey, settled: bool) -> Option<SitemapEffect> {
    let scans = &mut state.sitemap.scans;
    let mut record = scans.get(cam)?;
    record.home_settled = settled;
    scans.set(cam.clone(), Some(record))
}

/// The first camera, in list order, that has to go home and may turn now, with its home.
fn pick(state: &AppState) -> Option<(CameraKey, DeviceId, PresetId)> {
    let records = state.sitemap.scans.trusted()?;
    state.canonical_cameras().into_iter().find_map(|id| {
        let cam = key_of(state, &id);
        let record = records.0.get(&cam).filter(|r| r.needs_home())?;
        if !may_turn(state, &id) {
            return None;
        }
        let first = || state.presets.get(&id)?.first().map(|p| p.id.clone());
        let home = record.home.clone().or_else(first)?;
        may_exist(state, &id, &home).then_some((cam, id, home))
    })
}

/// Whether camera `id` may still have the preset `home`. An empty list is no answer: a failed read
/// looks the same.
fn may_exist(state: &AppState, id: &DeviceId, home: &PresetId) -> bool {
    let known = state.presets.get(id).filter(|list| !list.is_empty());
    known.is_none_or(|list| list.iter().any(|p| p.id == *home))
}

/// Whether the Map is open and no build, scan or measurement uses the cameras.
fn is_free(state: &AppState) -> bool {
    let map = &state.sitemap;
    map.visit == Visit::Open
        && !map.build.is_busy()
        && !map.sweep.is_active()
        && !state.scan.controller.is_active()
        && state.pan_measure.running.is_none()
}

/// The start checks of a scan, with what the Map screen told about the camera.
fn may_turn(state: &AppState, id: &DeviceId) -> bool {
    let caps = state.sitemap.ptz_caps.get(id);
    caps.is_some_and(|caps| state.may_turn(id, caps).is_ok())
}
