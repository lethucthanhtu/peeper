//! Keeps the heading of cameras without a position report current (ADR-0078, T6): while the Map
//! is open it has the live picture of one camera at a time placed on that camera's last scan, on
//! a scene jump, after a move by Peeper, and about once a minute.
//!
//! This module decides which camera is next, when, and how long an answer counts. It never moves
//! a camera: the work it asks for ([`SitemapEffect::LocateLive`]) reads pictures only.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::facing::Facing;

pub use self::ledger::{Found, StopSignal};
pub(super) use self::ledger::{LiveHeadings, Turned};
use super::facing::{after_scan, home_view};
use super::{SitemapEffect, SitemapState, Visit, facing, key_of};
use crate::build3d::Build3dState;
use crate::state::{AppState, Effect};

mod ledger;

/// The longest sleep between two looks at what is due: a move, or the end of Eco or a scan,
/// sends no message of its own to the map.
const TICK: Duration = Duration::from_secs(5);

/// Nothing else uses the cameras or the scan folders, and the owner can see the Map if it is
/// open. Leaving the Map ends everything in [`follow`].
fn may_run(state: &AppState) -> bool {
    let map = &state.sitemap;
    !state.window_away
        && !state.map_hidden
        && !state.settings.eco
        && !map.build.is_busy()
        && !matches!(
            map.build3d.state,
            Build3dState::Starting | Build3dState::Running { .. } | Build3dState::Installing
        )
        && !map.sweep.is_active()
        && !map.recovery.is_busy()
        && !state.scan.controller.is_active()
        && state.pan_measure.running.is_none()
}

/// Ends the running job once it may not run any more.
pub(super) fn enforce(state: &mut AppState) {
    if state.sitemap.live.looks_at().is_some() && !may_run(state) {
        state.sitemap.live.stop_job();
    }
}

/// Camera `id` says, or can say, where it points.
fn reports_position(state: &AppState, id: &DeviceId, cam: &CameraKey) -> bool {
    let map = &state.sitemap;
    map.pans.contains_key(cam)
        || state.ptz_observing.contains(id)
        || map.ptz_caps.get(id).is_some_and(|c| c.absolute)
        || state
            .presets
            .get(id)
            .is_some_and(|all| all.iter().any(|p| p.position.is_some()))
}

/// Drops what the pictures said about cameras that report their position by now; an old fix must
/// not hide the report.
fn forget_reporting(state: &mut AppState) {
    let reporting: Vec<CameraKey> = state
        .sitemap
        .ptz_caps
        .keys()
        .map(|id| (key_of(state, id), id))
        .filter(|(cam, id)| reports_position(state, id, cam))
        .map(|(cam, _)| cam)
        .collect();
    for cam in &reporting {
        state.sitemap.live.forget(cam);
    }
}

/// The cameras to follow: PTZ, no position report, a home view on the map, and a scan that is
/// not known to be of no use. Whether there is a usable scan only the runner can see.
fn eligible(state: &AppState) -> BTreeMap<CameraKey, DeviceId> {
    let map = &state.sitemap;
    let Some(site) = map.site.as_ref() else {
        return BTreeMap::new();
    };
    let cams = map
        .ptz_caps
        .iter()
        .filter(|(_, caps)| caps.continuous || caps.presets)
        .map(|(id, _)| (key_of(state, id), id.clone()));
    cams.filter(|(cam, id)| {
        site.cameras.contains_key(&home_view(cam))
            && map.live.may_answer(cam)
            && !reports_position(state, id, cam)
    })
    .collect()
}

/// The due camera to look at first: one whose return after a scan is not confirmed, then one
/// whose heading is unknown, then the one with the oldest fix.
fn next_due(
    s: &SitemapState,
    cams: &BTreeMap<CameraKey, DeviceId>,
    now: Instant,
) -> Option<(CameraKey, DeviceId)> {
    let due: Vec<_> = cams
        .iter()
        .filter_map(|(cam, id)| Some((s.live.due(cam, now)?, cam, id)))
        .collect();
    if due.is_empty() {
        return None;
    }
    let drawn = facing::facings_at(s, now);
    due.into_iter()
        .map(|(turn, cam, id)| {
            let rank = if after_scan::return_is_open(s, cam) {
                0
            } else if drawn
                .get(&home_view(cam))
                .is_none_or(|f| matches!(f, Facing::Unknown))
            {
                1
            } else {
                2
            };
            (rank, turn, cam, id)
        })
        .min()
        .map(|(_, _, cam, id)| (cam.clone(), id.clone()))
}

/// Runs after every message to the map: ends what may not run, starts the next look, and keeps
/// one wake-up under way while there is a camera to follow.
pub(super) fn follow(state: &mut AppState, now: Instant) -> Vec<SitemapEffect> {
    if state.sitemap.visit == Visit::Away {
        state.sitemap.live.leave();
        return Vec::new();
    }
    forget_reporting(state);
    let cams = eligible(state);
    let may_run = may_run(state);
    let s = &mut state.sitemap;
    if !may_run || s.live.looks_at().is_some_and(|cam| !cams.contains_key(cam)) {
        s.live.stop_job();
    }
    if cams.is_empty() {
        s.live.drop_wake();
        return Vec::new();
    }
    let mut effects = Vec::new();
    if may_run
        && s.live.looks_at().is_none()
        && let Some((cam, device)) = next_due(s, &cams, now)
    {
        let (ticket, stop) = s.live.start(cam, now);
        effects.push(SitemapEffect::LocateLive {
            device,
            ticket,
            stop,
        });
    }
    if let Some(ticket) = s.live.arm_wake() {
        effects.push(SitemapEffect::WakeLive {
            ticket,
            after: TICK,
        });
    }
    effects
}

/// The answer `found` of job `ticket`: a camera that stands at home has come back from its scan.
pub(super) fn located(
    s: &mut SitemapState,
    ticket: u64,
    found: Found,
    now: Instant,
) -> Option<SitemapEffect> {
    let home = s.live.answered(ticket, found, now)?;
    after_scan::confirm_home(s, &home)
}

/// The picture of camera `id` changed at once: somebody else may have turned it. That ends a look
/// at this camera, so the next one that is due gets its turn at once.
pub(crate) fn jumped(state: &mut AppState, id: &DeviceId, now: Instant) -> Vec<Effect> {
    let cam = key_of(state, id);
    state.sitemap.live.disturbed(&cam, now);
    let effects = follow(state, now).into_iter();
    effects.map(Effect::Sitemap).collect()
}
