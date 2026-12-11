//! The measurement's reducer and its hooks into the other reducers.

use std::time::Instant;

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{PanRange, SiteFile};

use super::super::effect::Effect;
use super::super::msg::Msg;
use super::super::scan::ScanEffect;
use super::super::{AppState, PtzCmd, unrouted};
use super::log;
use super::{Ending, MeasureEffect, MeasureMsg, Outcome, Refusal, Running};
use crate::pan_measure::Request;
use crate::sitemap::SitemapEffect;

/// Handles `Msg::PanMeasure`.
pub(in crate::state) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    let Msg::PanMeasure(event) = msg else {
        return unrouted(msg);
    };
    match event {
        MeasureMsg::Ask(id) => {
            state.pan_measure.asking = Some(id);
            Vec::new()
        }
        MeasureMsg::Dismiss => {
            state.pan_measure.asking = None;
            Vec::new()
        }
        MeasureMsg::Start(id) => start(state, id),
        MeasureMsg::Cancel => cancel(state, Ending::Return),
        MeasureMsg::Progress { seq, phase } => {
            let Some(run) = current(state, seq) else {
                return Vec::new();
            };
            run.phase = Some(phase);
            log::phase(seq, phase);
            let device = run.device.clone();
            hold_schedule(state, &device);
            Vec::new()
        }
        MeasureMsg::Done { seq, result } => {
            if current(state, seq).is_none() {
                return Vec::new();
            }
            let Some(run) = state.pan_measure.running.take() else {
                return Vec::new();
            };
            log::done(seq, &result);
            match result {
                Ok(range) => keep(state, run.device, range),
                Err(failure) => {
                    state.pan_measure.last = Some(Outcome::Failed {
                        device: run.device,
                        failure,
                    });
                    Vec::new()
                }
            }
        }
    }
}

/// The app is closing: a running measurement stops and recalls home within a short budget.
pub(in crate::state) fn on_quit(state: &mut AppState) -> Vec<Effect> {
    cancel(state, Ending::Quit)
}

/// Camera `id` left the list: its measurement ends, and the camera is stopped and brought back
/// as far as it still answers.
pub(in crate::state) fn on_removed(state: &mut AppState, id: &DeviceId) -> Vec<Effect> {
    if !state.pan_measure.is_measuring(id) {
        return Vec::new();
    }
    cancel(state, Ending::Removed)
}

/// Runs every effect of one message past the measurement's takeover check. A PTZ command for
/// the measured camera from anyone else (the panel, a gamepad, MCP, a preset schedule, an
/// alarm), or a panorama scan of it, ends the measurement first: the camera is stopped, then
/// left to them. A preset rename, save or delete does not move it and lets the measurement go on.
pub(in crate::state) fn take_over(state: &mut AppState, fx: Vec<Effect>) -> Vec<Effect> {
    let Some(measured) = state.pan_measure.running.as_ref().map(|r| r.device.clone()) else {
        return fx;
    };
    let mut out = Vec::with_capacity(fx.len());
    for effect in fx {
        let moves = match &effect {
            Effect::Ptz(id, cmd) => id == &measured && moves_camera(cmd),
            Effect::Scan(ScanEffect::Begin { device, .. }) => device == &measured,
            _ => false,
        };
        if moves {
            out.extend(cancel(state, Ending::TakeOver));
        }
        out.push(effect);
    }
    out
}

fn moves_camera(cmd: &PtzCmd) -> bool {
    match cmd {
        PtzCmd::Move(_) | PtzCmd::Point { .. } | PtzCmd::Goto(_) | PtzCmd::Stop => true,
        PtzCmd::SavePreset(_) | PtzCmd::DeletePreset(_) | PtzCmd::RenamePreset { .. } => false,
    }
}

/// Starts measuring `id` when nothing else moves it, or says why not.
fn start(state: &mut AppState, id: DeviceId) -> Vec<Effect> {
    state.pan_measure.asking = None;
    let request = match may_start(state, &id) {
        Ok(request) => request,
        Err(why) => {
            log::refused(&id, why);
            state.pan_measure.last = Some(Outcome::Refused(why));
            return Vec::new();
        }
    };
    state.pan_measure.seq += 1;
    let seq = state.pan_measure.seq;
    state.pan_measure.running = Some(Running {
        device: id.clone(),
        seq,
        phase: None,
    });
    state.pan_measure.last = None;
    hold_schedule(state, &id);
    log::started(seq, &id, &request);
    vec![Effect::PanMeasure(MeasureEffect::Start {
        seq,
        device: id,
        request,
    })]
}

/// The start checks: one camera at a time, no scan, no event recording, not on its way to a
/// preset, and a camera on a map that can be written.
fn may_start(state: &AppState, id: &DeviceId) -> Result<Request, Refusal> {
    if state.pan_measure.running.is_some() {
        return Err(Refusal::Busy);
    }
    if state.scan.controller.is_active() {
        return Err(Refusal::Scanning);
    }
    if state.camera(id).is_none() || state.sitemap.read_only {
        return Err(Refusal::Unavailable);
    }
    if state.recordings.contains_key(id) {
        return Err(Refusal::Recording);
    }
    if state.travelling(id) {
        return Err(Refusal::Moving);
    }
    let key = crate::sitemap::key_of(state, id);
    let site = state.sitemap.site.as_ref().ok_or(Refusal::NotOnMap)?;
    let hfov_deg = hfov_of(site, &key).ok_or(Refusal::NotOnMap)?;
    Ok(Request {
        home: state.active_preset.get(id).cloned(),
        hfov_deg,
    })
}

/// The field of view of `camera` from its first view on the map: `None` when the camera has no
/// view there, `Some(None)` when the view has no usable field of view.
fn hfov_of(site: &SiteFile, camera: &CameraKey) -> Option<Option<f32>> {
    let (_, pose) = site.cameras.iter().find(|(v, _)| &v.camera == camera)?;
    let hfov = pose.hfov_deg.value;
    Some((hfov.is_finite() && hfov > 0.0).then_some(hfov))
}

/// Cuts the running measurement short the way `ending` says. On [`Ending::Return`] it stays
/// running while the camera comes back, and its `Done` closes it.
fn cancel(state: &mut AppState, ending: Ending) -> Vec<Effect> {
    if ending == Ending::Return {
        let Some(run) = state.pan_measure.running.as_mut() else {
            return Vec::new();
        };
        run.phase = Some(crate::pan_measure::Phase::Returning);
        let seq = run.seq;
        log::cut_short(seq, ending);
        return vec![Effect::PanMeasure(MeasureEffect::Cancel { seq, ending })];
    }
    let Some(run) = state.pan_measure.running.take() else {
        return Vec::new();
    };
    log::cut_short(run.seq, ending);
    let failure = match ending {
        Ending::TakeOver => crate::pan_measure::Failure::TakenOver,
        _ => crate::pan_measure::Failure::Cancelled,
    };
    state.pan_measure.last = Some(Outcome::Failed {
        device: run.device,
        failure,
    });
    vec![Effect::PanMeasure(MeasureEffect::Cancel {
        seq: run.seq,
        ending,
    })]
}

/// Keeps the measured `range` of `device` on the map and saves it.
fn keep(state: &mut AppState, device: DeviceId, range: PanRange) -> Vec<Effect> {
    let key = crate::sitemap::key_of(state, &device);
    let writable = !state.sitemap.read_only;
    let Some(site) = state.sitemap.site.as_mut().filter(|_| writable) else {
        state.pan_measure.last = Some(Outcome::Refused(Refusal::NotOnMap));
        return Vec::new();
    };
    if !site.set_range(key, range) {
        state.pan_measure.last = Some(Outcome::Refused(Refusal::NotOnMap));
        return Vec::new();
    }
    let save = Effect::Sitemap(SitemapEffect::Save(Box::new(site.clone())));
    state.pan_measure.last = Some(Outcome::Measured { device, range });
    vec![save]
}

/// The running measurement when it is number `seq`.
fn current(state: &mut AppState, seq: u64) -> Option<&mut Running> {
    state.pan_measure.running.as_mut().filter(|r| r.seq == seq)
}

/// The measurement's moves count as Peeper's own: they hold scheduled moves of the camera back
/// and tell the observer it is moving.
fn hold_schedule(state: &mut AppState, id: &DeviceId) {
    state.preset_scheduler.note_manual(id);
    state.ptz_activity.insert(id.clone(), Instant::now());
}
