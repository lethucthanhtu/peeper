//! The scan feature's reducer and its hooks into the other reducers.
//!
//! Scan moves never go through `Msg::Ptz`: the controller's actions become
//! [`ScanEffect`]s here, and a manual move aborts the scan first.

use std::time::Instant;

use camdeck_core::caps::{PtzCaps, StreamId};
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_media::session::StateKind;

use super::super::effect::Effect;
use super::super::msg::Msg;
use super::super::{AppState, PtzCmd, unrouted};
use super::feature::{ScanEffect, ScanEvent, ScanOrigin};
use super::plan::{ScanPlan, can_scan};
use super::types::{AbortReason, ScanAction, ScanInput, ScanStep, StartError};

/// Handles `Msg::Scan`.
pub(in crate::state) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::Scan(event) => reduce_at(state, event, Instant::now()),
        other => unrouted(other),
    }
}

/// Handles one scan event at time `now`.
pub(crate) fn reduce_at(state: &mut AppState, event: ScanEvent, now: Instant) -> Vec<Effect> {
    match event {
        ScanEvent::OpenDialog(id) => {
            state.scan.dialog = Some(id);
            state.scan.rejected = None;
            Vec::new()
        }
        ScanEvent::CloseDialog => {
            state.scan.dialog = None;
            Vec::new()
        }
        ScanEvent::Approve => {
            state.scan.approved = true;
            Vec::new()
        }
        ScanEvent::Start {
            device,
            plan,
            origin,
        } => {
            if let Err(why) = may_start(state, &device, &plan, origin) {
                state.scan.rejected = Some(why);
                return Vec::new();
            }
            let begin = ScanEffect::Begin {
                seq: state.scan.seq + 1,
                device: device.clone(),
                mode: plan.mode(),
                home_preset: plan.home.number,
                hfov_prior_deg: plan.hfov_prior_deg,
                origin,
            };
            let actions = state.scan.controller.step(
                now,
                ScanInput::Start {
                    device: device.clone(),
                    plan,
                },
            );
            if !actions.contains(&ScanAction::Started) {
                return apply(state, Some(device), actions, now);
            }
            state.scan.seq += 1;
            state.scan.dialog = None;
            state.scan.rejected = None;
            let mut fx = vec![Effect::Scan(begin)];
            fx.extend(apply(state, Some(device), actions, now));
            fx
        }
        ScanEvent::Stop => abort(state, AbortReason::Stopped, now),
        ScanEvent::Shutdown => {
            // The app is closing: a turning-range measurement stops too (ADR-0074).
            let mut fx = super::super::pan_measure::on_quit(state);
            fx.extend(abort(state, AbortReason::Shutdown, now));
            fx
        }
        ScanEvent::Runner { seq, input } => {
            if seq != state.scan.seq || matches!(input, ScanInput::Start { .. }) {
                return Vec::new();
            }
            step(state, now, input)
        }
    }
}

/// Aborts the running scan for `reason`; nothing happens when no scan runs.
pub(crate) fn abort(state: &mut AppState, reason: AbortReason, now: Instant) -> Vec<Effect> {
    if !state.scan.controller.is_active() {
        return Vec::new();
    }
    step(state, now, ScanInput::Abort(reason))
}

/// Runs every PTZ command in `fx`, the effects of one message, past the takeover check of
/// [`on_manual_ptz`]. The scan's own moves are [`ScanEffect`]s, so each `Effect::Ptz` here
/// comes from someone else: the panel, a gamepad, MCP, a retry, a preset save or delete.
/// What the takeover answers runs just before the command that caused it.
///
/// The map hears of each command too, with or without a scan: it no longer sends that camera home
/// after a crash.
pub(in crate::state) fn take_over(state: &mut AppState, fx: Vec<Effect>) -> Vec<Effect> {
    if !fx.iter().any(|e| matches!(e, Effect::Ptz(..))) {
        return fx;
    }
    let mut out = Vec::with_capacity(fx.len());
    for effect in fx {
        if let Effect::Ptz(id, cmd) = &effect {
            out.extend(crate::sitemap::recovery::on_manual(state, id, cmd));
            if state.scan.controller.is_active() {
                out.extend(on_manual_ptz(state, id, cmd));
            }
        }
        out.push(effect);
    }
    out
}

/// A manual PTZ command `cmd` on camera `id`. A move, stop, aim or preset goto on any camera
/// takes over: the running scan stops first, and on the scanned camera itself the park is
/// skipped. Saving or deleting a preset of the scanned camera stops its scan too, since the
/// plan and the park rely on its presets; a rename never does.
///
/// Two decisions come out of it: whether the scan aborts and skips the park, and whether the
/// user takes the controls ([`AbortReason::hands_over`]). Only a command that moves the
/// camera takes them; after a preset save or delete a running pulse still sends its stop.
fn on_manual_ptz(state: &mut AppState, id: &DeviceId, cmd: &PtzCmd) -> Vec<Effect> {
    let same_camera = state.scan.is_scanning(id);
    let (takes_over, moves_camera) = match cmd {
        PtzCmd::Move(_) | PtzCmd::Point { .. } | PtzCmd::Goto(_) => (true, true),
        PtzCmd::Stop => (true, false),
        PtzCmd::SavePreset(_) | PtzCmd::DeletePreset(_) => (same_camera, false),
        PtzCmd::RenamePreset { .. } => (false, false),
    };
    if !takes_over {
        return Vec::new();
    }
    let reason = AbortReason::UserMove {
        same_camera,
        moves_camera,
    };
    abort(state, reason, Instant::now())
}

/// Eco mode came on: it stops streams while the window is away, so a scan stops now rather
/// than lose its frames later. A start is refused while Eco is on.
pub(in crate::state) fn on_eco(state: &mut AppState) -> Vec<Effect> {
    abort(state, AbortReason::EcoPaused, Instant::now())
}

/// Camera `id` started recording an event: a scan of it stops (ADR-0064 point 10).
pub(in crate::state) fn on_recording(state: &mut AppState, id: &DeviceId) -> Vec<Effect> {
    if !state.scan.is_scanning(id) {
        return Vec::new();
    }
    abort(state, AbortReason::RecordingStarted, Instant::now())
}

/// Camera `id` left the list: a scan of it stops.
pub(in crate::state) fn on_removed(state: &mut AppState, id: &DeviceId) -> Vec<Effect> {
    if !state.scan.is_scanning(id) {
        return Vec::new();
    }
    abort(state, AbortReason::DeviceGone, Instant::now())
}

/// Camera `id`'s stream went down (`failed`) or came back (`live`).
pub(in crate::state) fn on_stream(
    state: &mut AppState,
    id: &DeviceId,
    live: bool,
    failed: bool,
) -> Vec<Effect> {
    if !state.scan.is_scanning(id) || !(live || failed) {
        return Vec::new();
    }
    let input = if live {
        ScanInput::StreamUp
    } else {
        ScanInput::StreamDown
    };
    step(state, Instant::now(), input)
}

/// The tile of camera `id` asks for another stream. While it is scanned the tile stays on
/// the main stream and gets the chosen one back at the end. Returns `true` when the switch
/// must wait.
pub(in crate::state) fn hold_stream(state: &mut AppState, id: &DeviceId) -> bool {
    if !state.scan.is_scanning(id) {
        return false;
    }
    state.scan.restore_stream = Some(id.clone());
    true
}

/// The app-side start checks (ADR-0046 section 2, ADR-0064): the session's approval for a
/// [`ScanOrigin::Dialog`] start, and for every start a known camera with a live stream, Eco
/// off, no event recording, and a camera that passes [`can_scan`] with the presets the app
/// holds for it. The controller checks the busy flag and the move budget. A
/// [`ScanOrigin::Map`] start skips the approval and nothing else (ADR-0078 section 4); no
/// agent or MCP tool can start a scan.
fn may_start(
    state: &AppState,
    device: &DeviceId,
    plan: &ScanPlan,
    origin: ScanOrigin,
) -> Result<(), StartError> {
    if origin == ScanOrigin::Dialog && !state.scan.approved {
        return Err(StartError::NotApproved);
    }
    // The map is sending a camera home: no camera scans until that is over.
    if state.sitemap.recovery.is_busy() {
        return Err(StartError::Busy);
    }
    state.may_turn(device, &plan.caps)
}

impl AppState {
    /// The checks before the app turns camera `id` by itself, for a scan or to send it home
    /// after a crash: a known camera with a live stream, Eco off, no event recording, and one
    /// that passes [`can_scan`] with the presets the app holds for it.
    pub(crate) fn may_turn(&self, id: &DeviceId, caps: &PtzCaps) -> Result<(), StartError> {
        if self.camera(id).is_none() {
            return Err(StartError::UnknownCamera);
        }
        if self.settings.eco {
            return Err(StartError::Eco);
        }
        if self.recordings.contains_key(id) {
            return Err(StartError::Recording);
        }
        if self.tiles.get(id).map(|v| v.state) != Some(StateKind::Live) {
            return Err(StartError::NotLive);
        }
        let presets = self.presets.get(id).map_or(0, Vec::len);
        if !can_scan(caps, presets) {
            return Err(StartError::CannotScan);
        }
        Ok(())
    }

    /// The app turns camera `id` by itself, to `preset` when that is known. The move counts as
    /// Peeper's own: it holds scheduled moves back and tells the observer where the camera is
    /// heading.
    pub(crate) fn note_own_move(&mut self, id: &DeviceId, preset: Option<PresetId>) {
        self.preset_scheduler.note_manual(id);
        self.ptz_activity.insert(id.clone(), Instant::now());
        self.note_move(id, preset);
    }
}

/// Feeds `input` to the controller and applies what it answers.
fn step(state: &mut AppState, now: Instant, input: ScanInput) -> Vec<Effect> {
    // Taken first: an abort finishes the run, and its last park still needs the camera.
    let device = scanned(state);
    let actions = state.scan.controller.step(now, input);
    apply(state, device, actions, now)
}

/// Turns the controller's actions for the scan of `device` at `now` into effects and keeps
/// the rest of the state in step.
fn apply(
    state: &mut AppState,
    device: Option<DeviceId>,
    actions: Vec<ScanAction>,
    now: Instant,
) -> Vec<Effect> {
    let seq = state.scan.seq;
    let mut fx = Vec::new();
    let mut finished = None;
    for action in actions {
        match action {
            ScanAction::Started => fx.extend(use_main_stream(state, device.clone())),
            ScanAction::Rejected(why) => state.scan.rejected = Some(why),
            ScanAction::Move(step) => {
                let Some(device) = device.clone() else {
                    continue;
                };
                let preset = match &step {
                    ScanStep::Preset(p) => Some(p.clone()),
                    ScanStep::Absolute(_) | ScanStep::Pulse { .. } => None,
                };
                state.note_own_move(&device, preset);
                fx.push(Effect::Scan(ScanEffect::Move { seq, device, step }));
            }
            ScanAction::Park {
                home,
                fire_and_forget,
            } => {
                let Some(device) = device.clone() else {
                    continue;
                };
                state.note_own_move(&device, Some(home.clone()));
                fx.push(Effect::Scan(ScanEffect::Park {
                    seq,
                    device,
                    home,
                    fire_and_forget,
                }));
            }
            ScanAction::Capture { not_before } => {
                let Some(device) = device.clone() else {
                    continue;
                };
                fx.push(Effect::Scan(ScanEffect::Capture {
                    seq,
                    device,
                    not_before,
                }));
            }
            ScanAction::Save(meta) => fx.push(Effect::Scan(ScanEffect::Save { seq, meta })),
            // The tile keeps the main stream until the scan ends: the check needs its picture.
            ScanAction::Stitch => fx.push(Effect::Scan(ScanEffect::Stitch { seq })),
            ScanAction::CheckHome { not_before } => {
                let Some(device) = device.clone() else {
                    continue;
                };
                fx.push(Effect::Scan(ScanEffect::CheckHome {
                    seq,
                    device,
                    not_before,
                }));
            }
            ScanAction::CancelHelper => fx.push(Effect::Scan(ScanEffect::CancelHelper { seq })),
            ScanAction::WakeAt(at) => fx.push(Effect::Scan(ScanEffect::WakeAt { seq, at })),
            ScanAction::Finished(report) => {
                fx.extend(restore_stream(state));
                state.scan.last_report = Some(report.clone());
                state.scan.ended = device.clone().map(|d| (d, now));
                finished = Some(report.clone());
                fx.push(Effect::Scan(ScanEffect::Finish { seq, report }));
            }
        }
    }
    // A sweep from the site map goes on to its next camera, or to the build.
    if let Some(report) = finished {
        let now = crate::sitemap::Now::at(now);
        fx.extend(crate::sitemap::sweep::scan_finished(state, &report, now));
    }
    fx
}

fn scanned(state: &AppState) -> Option<DeviceId> {
    state.scan.controller.device().cloned()
}

/// Frames are taken from the main stream; the tile goes back to its own choice at the end.
/// A tile with no choice of its own plays the main stream already.
fn use_main_stream(state: &mut AppState, device: Option<DeviceId>) -> Option<Effect> {
    let id = device?;
    if state.chosen.get(&id).is_none_or(|s| *s == StreamId::Main) {
        return None;
    }
    state.scan.restore_stream = Some(id.clone());
    Some(Effect::SwitchStream(id, StreamId::Main))
}

fn restore_stream(state: &mut AppState) -> Option<Effect> {
    let id = state.scan.restore_stream.take()?;
    let stream = state.chosen.get(&id).cloned().unwrap_or(StreamId::Main);
    Some(Effect::SwitchStream(id, stream))
}
