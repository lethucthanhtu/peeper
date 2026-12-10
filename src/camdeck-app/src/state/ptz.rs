//! Pan, tilt and zoom: moves, observed positions and failed moves.

use std::time::{Duration, Instant};

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{Preset, PtzVelocity};

use super::effect::Effect;
use super::msg::Msg;
use super::{
    AppState, PRESET_THUMB_GOTO_SETTLE, PRESET_THUMB_OBSERVED_SETTLE, area_sync_schedule, unrouted,
};

/// How long after Peeper's own move a large scene change is taken as that move settling.
/// Matches the observer's fast-poll window.
pub(crate) const OWN_MOVE_WINDOW: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq)]
pub enum PtzCmd {
    Move(PtzVelocity),
    Stop,
    /// Centre the camera on normalized frame coordinates `(x, y)` in `0.0..=1.0`.
    Point {
        x: f32,
        y: f32,
    },
    Goto(PresetId),
    SavePreset(Option<String>),
    RenamePreset {
        preset: PresetId,
        name: String,
    },
    DeletePreset(PresetId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtzObservation {
    Preset(PresetId),
    Elsewhere,
    Unknown,
}

impl AppState {
    /// Whether Peeper moved camera `id` within the observer's fast-poll window.
    fn recent_own_move(&self, id: &DeviceId) -> bool {
        self.ptz_activity
            .get(id)
            .is_some_and(|at| at.elapsed() < OWN_MOVE_WINDOW)
    }

    /// Whether camera `id` is on an own trip to a preset, not seen there yet. Bounded by the
    /// fast-poll window, so a goto the camera never completes cannot hold the camera forever.
    pub(super) fn travelling(&self, id: &DeviceId) -> bool {
        self.arrivals.travelling(id) && self.recent_own_move(id)
    }

    /// Camera `id` starts a trip to `preset`, when the observer can confirm the arrival: it polls
    /// the camera and the preset's position is stored. Otherwise waiting would stall detection.
    pub(super) fn depart(&mut self, id: &DeviceId, preset: &PresetId) {
        let stored = |l: &Vec<Preset>| l.iter().any(|p| &p.id == preset && p.position.is_some());
        if self.ptz_observing.contains(id) && self.presets.get(id).is_some_and(stored) {
            self.arrivals.depart(id);
        }
    }

    /// Records that camera `id` moved, to `preset` or (with `None`) somewhere unknown.
    pub(super) fn note_move(&mut self, id: &DeviceId, preset: Option<PresetId>) {
        self.arrivals.forget(id);
        *self.ptz_moves.entry(id.clone()).or_default() += 1;
        match preset {
            Some(p) => self.active_preset.insert(id.clone(), p),
            None => self.active_preset.remove(id),
        };
    }

    /// When Peeper last moved camera `id` by hand (move, point or goto), if it did.
    pub fn last_own_move(&self, id: &DeviceId) -> Option<Instant> {
        self.ptz_activity.get(id).copied()
    }
}

/// Sends PTZ moves and tracks where each camera is heading.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::Ptz(id, cmd) => {
            // A manual move takes the camera over from a running scan first.
            let mut fx = super::scan::on_manual_ptz(state, &id, &cmd);
            // A manual move, pointer-aim or preset goto holds this camera's scheduled moves back.
            if matches!(
                cmd,
                PtzCmd::Move(_) | PtzCmd::Point { .. } | PtzCmd::Goto(_)
            ) {
                state.preset_scheduler.note_manual(&id);
                for twin in state.linked_twins(&id) {
                    state.preset_scheduler.note_manual(&twin);
                }
                state.ptz_activity.insert(id.clone(), Instant::now());
            }
            let mut settle_thumb = None;
            match &cmd {
                PtzCmd::Goto(p) => {
                    state.note_move(&id, Some(p.clone()));
                    state.depart(&id, p);
                    let moves = state.ptz_moves.get(&id).copied().unwrap_or(0);
                    settle_thumb = Some(Effect::CapturePresetThumbAfter {
                        device: id.clone(),
                        preset: p.clone(),
                        moves,
                        delay: PRESET_THUMB_GOTO_SETTLE,
                    });
                }
                PtzCmd::Move(_) | PtzCmd::Point { .. } => state.note_move(&id, None),
                PtzCmd::Stop
                | PtzCmd::SavePreset(_)
                | PtzCmd::RenamePreset { .. }
                | PtzCmd::DeletePreset(_) => {}
            }
            fx.extend(area_sync_schedule(state, &id));
            fx.push(Effect::Ptz(id, cmd));
            if let Some(thumb) = settle_thumb {
                fx.push(thumb);
            }
            fx
        }
        Msg::PtzObserved(id, observed) => {
            // Repeats of what is already known change nothing, so they bump no counter and
            // schedule no area sync.
            match observed {
                // A newer own move is on its way: this read is from before it, or the camera
                // passing another preset, and must never overwrite the newer target.
                PtzObservation::Preset(preset) if state.active_preset.get(&id) != Some(&preset) => {
                    if state.travelling(&id) {
                        return Vec::new();
                    }
                    state.note_move(&id, Some(preset.clone()));
                    // Two equal reads on the preset: the camera already rests there.
                    state.arrivals.arrive(&id);
                    let moves = state.ptz_moves.get(&id).copied().unwrap_or(0);
                    let mut fx = area_sync_schedule(state, &id);
                    fx.push(Effect::CapturePresetThumbAfter {
                        device: id,
                        preset,
                        moves,
                        delay: PRESET_THUMB_OBSERVED_SETTLE,
                    });
                    fx
                }
                // Off the preset while an own trip travels is the trip itself, not news.
                PtzObservation::Elsewhere
                    if state.active_preset.contains_key(&id) && !state.travelling(&id) =>
                {
                    state.note_move(&id, None);
                    area_sync_schedule(state, &id)
                }
                PtzObservation::Preset(_) => {
                    // On the preset it was sent to: detection starts again, a trip's end pushes the
                    // area. Not while a scheduled goto is still being sent: it has not left yet.
                    if state.pending_scheduled.contains_key(&id) || !state.arrivals.arrive(&id) {
                        return Vec::new();
                    }
                    area_sync_schedule(state, &id)
                }
                PtzObservation::Elsewhere | PtzObservation::Unknown => Vec::new(),
            }
        }
        Msg::PtzObserverActive(id, on) => {
            if on {
                state.ptz_observing.insert(id);
            } else {
                state.ptz_observing.remove(&id);
                state.arrivals.forget(&id);
            }
            Vec::new()
        }
        Msg::SceneJumped(id) => {
            // A large frame change may be a vendor-app move, but also an IR switch, an exposure
            // change or a slow camera still turning after Peeper's own goto. Clear the preset
            // only where polling can find it again, and not while an own move is still on its way.
            if state.ptz_observing.contains(&id)
                && (state.arrivals.arrived(&id) || !state.recent_own_move(&id))
                && !state.pending_scheduled.contains_key(&id)
            {
                state.note_move(&id, None);
            }
            Vec::new()
        }
        Msg::PtzGotoFailed(device, preset) => {
            // The goto was noted as reached when it was sent; a newer move keeps its preset.
            if state.active_preset.get(&device) == Some(&preset) {
                state.active_preset.remove(&device);
            }
            state.arrivals.forget(&device);
            *state.ptz_moves.entry(device).or_default() += 1;
            Vec::new()
        }
        Msg::PtzFailed(device, cmd, reason) => {
            crate::ptz_failure::failed(state, device, cmd, reason)
        }
        Msg::PtzOk(device) => crate::ptz_failure::succeeded(state, &device),
        Msg::PtzFailureAnnounced(device) => crate::ptz_failure::announced(state, &device),
        Msg::RetryPtz(device) => crate::ptz_failure::retry(state, device),
        other => unrouted(other),
    }
}
