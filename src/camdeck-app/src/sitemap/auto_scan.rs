//! Which PTZ cameras the map scans by itself, and when (ADR-0078 section 4).
//!
//! [`due_plans`] is the rule. Only the open Map screen ([`super::SitemapMsg::MapShown`]) starts
//! a pass; the pass itself is the same queue as the owner's sweep ([`sweep`]).

use std::time::Instant;

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::DeviceId;
use camdeck_media::session::StateKind;

use super::scan_record::{ScanRecord, ScanRecords, ScanState};
use super::update::{key_of, wrap};
use super::{recovery, sweep};
use crate::state::scan::{
    ConfigMode, DEFAULT_HFOV_DEG, MAX_STOPS, ScanConfig, ScanPlan, can_scan, plan,
};
use crate::state::{AppState, Effect};

/// How many scans of a camera are tried before the map leaves it alone.
const MAX_ATTEMPTS: u32 = 3;
/// How long after a failed scan the next try waits.
const RETRY_AFTER_SECS: u64 = 20 * 60 * 60;

/// The moment a message is handled: a monotonic time for the scan and the wall time for the
/// records. Passed in, so tests choose both.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// For the scan feature's waits.
    pub tick: Instant,
    /// UTC seconds since 1970, for the records.
    pub unix: u64,
}

impl Now {
    /// `tick` with the wall time of the system clock.
    pub fn at(tick: Instant) -> Self {
        Self {
            tick,
            unix: unix_now(),
        }
    }
}

/// UTC seconds since 1970; 0 when the clock stands before that.
pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whether the Map screen is open. One opening gets one automatic pass, so a camera the owner
/// stopped or the scan feature refused is not tried again while the owner looks at the map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Visit {
    /// The Map screen is not open.
    #[default]
    Away,
    /// It is open and no pass ran yet.
    Open,
    /// It is open and its pass has begun.
    Served,
}

/// The cameras to scan now, each with its plan, in list order. Empty until the records were
/// read, and for the rest of the session once they could not be read or written.
///
/// Eco, a recording, a busy scan feature and the move budget are not looked at here: [`start_due`]
/// waits for the end of Eco, the scan feature refuses the rest itself, and a refusal leaves no
/// record.
pub fn due_plans(state: &AppState, now_unix: u64) -> Vec<(DeviceId, ScanPlan)> {
    let Some(records) = state.sitemap.scans.trusted() else {
        return Vec::new();
    };
    let cameras = state.canonical_cameras().into_iter();
    cameras
        .filter_map(|id| plan_for(state, &id).map(|plan| (id, plan)))
        .filter(|(id, _)| may_try(records.0.get(&key_of(state, id)), now_unix))
        .collect()
}

/// Whether the last scan of a camera allows another try. A clock that went backwards allows
/// none.
fn may_try(last: Option<&ScanRecord>, now_unix: u64) -> bool {
    let Some(last) = last else { return true };
    match last.state {
        ScanState::Done | ScanState::Declined => false,
        ScanState::Started | ScanState::Failed | ScanState::Interrupted => {
            last.attempts < MAX_ATTEMPTS
                && now_unix
                    .checked_sub(last.at)
                    .is_some_and(|passed| passed >= RETRY_AFTER_SECS)
        }
    }
}

/// The scan of one camera, or `None` when it shows no picture, is not known to move or has no
/// usable preset to go home to.
fn plan_for(state: &AppState, id: &DeviceId) -> Option<ScanPlan> {
    let live = state.tiles.get(id).map(|tile| tile.state) == Some(StateKind::Live);
    let caps = state.sitemap.ptz_caps.get(id)?;
    let saved = state.presets.get(id)?;
    if !live || !can_scan(caps, saved.len()) {
        return None;
    }
    let presets: Vec<_> = saved.iter().map(|p| p.id.clone()).collect();
    let mode = if caps.continuous {
        ConfigMode::Relative {
            rows: 1,
            skip_steps: Vec::new(),
        }
    } else {
        ConfigMode::Presets {
            stops: presets.iter().take(MAX_STOPS).cloned().collect(),
        }
    };
    let config = ScanConfig {
        home: presets.first()?.clone(),
        presets,
        mode,
        hfov_prior_deg: DEFAULT_HFOV_DEG,
    };
    plan(caps, &config).ok()
}

/// The Map screen is open: remembers what the cameras can do and scans those that are due. The
/// records are read first when they were not yet. A camera that a crash left turned away goes home
/// before any scan ([`recovery`]).
pub(super) fn shown(state: &mut AppState, caps: Vec<(DeviceId, PtzCaps)>, now: Now) -> Vec<Effect> {
    let map = &mut state.sitemap;
    map.ptz_caps = caps.into_iter().collect();
    if map.visit == Visit::Away {
        map.visit = Visit::Open;
    }
    let mut fx = wrap(map.scans.request());
    fx.extend(proceed(state, now));
    fx
}

/// The owner flipped "Auto-turn to scan" (ADR-0088), or Eco mode ended. Off ends the Map's own pass
/// the way Stop does; on begins one when the Map is open and had none yet.
pub(super) fn switched(state: &mut AppState, now: Now) -> Vec<Effect> {
    if state.settings.map.auto_scan {
        proceed(state, now)
    } else {
        sweep::cancel_by_map(state, now)
    }
}

/// The Map screen was left.
pub(super) fn hidden(state: &mut AppState) -> Vec<Effect> {
    state.sitemap.visit = Visit::Away;
    let mut fx = recovery::leave(state);
    fx.extend(sweep::leave(state));
    fx
}

/// The records were read: the Map may have been waiting for them.
pub(super) fn loaded(state: &mut AppState, file: ScanRecords, now: Now) -> Vec<Effect> {
    let mut fx = wrap(state.sitemap.scans.loaded(file));
    fx.extend(recovery::loaded(state));
    fx.extend(proceed(state, now));
    fx
}

/// The next step while the Map is open: first the cameras that still have to go home, one after
/// another, then the pass over the cameras that are due.
pub(super) fn proceed(state: &mut AppState, now: Now) -> Vec<Effect> {
    if state.sitemap.visit != Visit::Open {
        return Vec::new();
    }
    let mut fx = recovery::next(state);
    if !state.sitemap.recovery.is_busy() {
        fx.extend(start_due(state, now));
    }
    fx
}

/// Starts the one pass of this opening of the Map when a camera is due and nothing else runs.
/// Never while the owner has the automatic scan off; going home after a crash is not held back.
/// Eco mode only holds the pass back: the visit stays open for it until Eco ends.
fn start_due(state: &mut AppState, now: Now) -> Vec<Effect> {
    if !state.settings.map.auto_scan || state.settings.eco {
        return Vec::new();
    }
    if state.sitemap.visit != Visit::Open || !sweep::may_begin(state) {
        return Vec::new();
    }
    let due = due_plans(state, now.unix);
    if due.is_empty() {
        return Vec::new();
    }
    state.sitemap.visit = Visit::Served;
    plan_homes(state, &due);
    sweep::begin_due(state, due, now)
}

/// Notes where the scans of `plans` go home to, for their records.
pub(super) fn plan_homes(state: &mut AppState, plans: &[(DeviceId, ScanPlan)]) {
    let homes = plans.iter();
    let homes = homes.map(|(id, plan)| (key_of(state, id), plan.home.id.clone()));
    let homes = homes.collect();
    state.sitemap.scans.plan_homes(homes);
}
