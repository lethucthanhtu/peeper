//! App side of the map's facing marks (ADR-0068, notes of 2026-12-10): keeps the pan the PTZ
//! observer already reads, and works out which way each placed camera looks now with
//! [`camdeck_sitemap::facing`].
//!
//! Nothing here reads or moves a camera. Pans arrive only from the observer's existing
//! `position()` reads, at its own pace (one stable read every few seconds when idle, every second
//! while moving), and a repeat within the reading noise changes nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_sitemap::facing::{Clues, Facing, facing};
use camdeck_sitemap::model::SiteFile;
use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::pose_watch::MoveCause;
use camdeck_sitemap::{CameraKey, View, ViewKey};

use self::after_scan::{Aim, state_after_scan};
use super::live_heading::Turned;
use super::{SitemapMsg, SitemapState, key_of};
use crate::state::scan::{ScanEffect, ScanStep};
use crate::state::{AppState, Effect, Msg, PtzCmd, PtzObservation};
use crate::story::preset_slot;

pub(super) mod after_scan;

/// Sends what one stable observer read found: the preset, then the pan for the map.
pub(crate) fn observed(send: &impl Fn(Msg), device: &DeviceId, obs: PtzObservation, pan: f32) {
    send(Msg::PtzObserved(device.clone(), obs));
    send(Msg::Sitemap(SitemapMsg::Panned(device.clone(), pan)));
}

/// Records a pan the observer read from camera `id`. Cameras not on the map are ignored.
pub(super) fn on_pan(state: &mut AppState, id: &DeviceId, pan: f32) {
    let cam = key_of(state, id);
    let s = &mut state.sitemap;
    // Its own report is better than a comparison of pictures.
    s.live.forget(&cam);
    let Some(home) = s.site.as_ref().and_then(|site| drawn_view(site, &cam)) else {
        return;
    };
    after_scan::settle_anchor(s, &cam);
    let pose = s.poses.get(&home);
    let now = Instant::now();
    let lost = PoseState::Unknown { since: now };
    let home_applies = state_after_scan(s, &cam, pose, &lost, now)
        .is_none_or(|p| matches!(p, PoseState::Known { view, .. } if *view == home.view));
    if home_applies {
        after_scan::note_anchor(s, &cam);
    }
    s.pans.entry(cam).or_default().report(pan, home_applies);
}

/// Camera `id` is being removed: its pans and moves go too, so the same camera added again takes
/// a fresh anchor instead of facing the way it last looked. Call before it leaves the list.
pub(crate) fn forget(state: &mut AppState, id: &DeviceId) {
    let cam = key_of(state, id);
    state.sitemap.pans.remove(&cam);
    state.sitemap.live.forget(&cam);
    state.sitemap.sweep.turned.remove(&cam);
}

/// The move `effect` of camera `cam` is about to run: its last pan no longer says where it
/// looks.
pub(super) fn moving(state: &mut AppState, cam: &CameraKey, effect: &Effect, now: Instant) {
    let aim = aim_of(state, cam, effect);
    let scan_home = match effect {
        Effect::Scan(ScanEffect::Park { home, .. }) => Some(home),
        _ => None,
    };
    let s = &mut state.sitemap;
    after_scan::note_move(s, cam, aim, scan_home);
    let until_stop = matches!(effect, Effect::Ptz(_, PtzCmd::Move(_)));
    s.live.moved(cam, until_stop, now);
    if aim == Aim::Scan {
        s.live.scanned(cam);
    }
    if let Some(track) = s.pans.get_mut(cam) {
        track.moved();
    }
}

/// The command `cmd`, which starts no move, is about to run on camera `id` at `now`. A stop, or a
/// move without speed, may end a preset recall midway; the preset edits end nothing.
pub(super) fn not_moving(state: &mut AppState, id: &DeviceId, cmd: &PtzCmd, now: Instant) {
    if !matches!(cmd, PtzCmd::Stop | PtzCmd::Move(_)) {
        return;
    }
    let cam = key_of(state, id);
    let s = &mut state.sitemap;
    let view = s.site.as_ref().and_then(|site| drawn_view(site, &cam));
    let pose = view.and_then(|v| s.poses.get(&v));
    if after_scan::recall_under_way(pose, now) {
        after_scan::note_stop(s, &cam);
    }
    s.live.disturbed(&cam, now);
}

/// What the move `effect` of `cam` is for. Home is the preset the last scan went back to, or
/// else the first saved one, which is the one a scan would use.
fn aim_of(state: &AppState, cam: &CameraKey, effect: &Effect) -> Aim {
    let (id, preset) = match effect {
        Effect::Scan(_) => return Aim::Scan,
        Effect::Ptz(id, PtzCmd::Goto(preset)) => (id, preset.clone()),
        Effect::ScheduledGotoPreset {
            device,
            preset_number,
            ..
        } => (device, PresetId::new(preset_number.to_string())),
        _ => return Aim::Other,
    };
    let scan_home = state
        .sitemap
        .sweep
        .turned
        .get(cam)
        .and_then(|t| t.home.as_ref());
    let first = || Some(&state.presets.get(id)?.first()?.id);
    if scan_home.or_else(first) == Some(&preset) {
        Aim::Home
    } else {
        Aim::Other
    }
}

/// A scan move of a PTZ camera: a step to a stored preset or parking aims at that preset; a
/// timed pulse goes somewhere the scan does not know in degrees.
pub(super) fn scan_move(effect: &ScanEffect) -> Option<(&DeviceId, MoveCause)> {
    let preset = |p: &PresetId| MoveCause::ScheduledPreset(preset_slot(p.as_str()));
    match effect {
        ScanEffect::Move { device, step, .. } => Some((
            device,
            match step {
                ScanStep::Preset(p) => preset(p),
                ScanStep::Pulse { .. } | ScanStep::Absolute(_) => MoveCause::Manual,
            },
        )),
        ScanEffect::Park { device, home, .. } => Some((device, preset(home))),
        _ => None,
    }
}

/// The home view of `cam`.
pub(super) fn home_view(cam: &CameraKey) -> ViewKey {
    ViewKey {
        camera: cam.clone(),
        view: View::Home,
    }
}

/// The view of `cam` the map draws: its home view, or else its first one.
fn drawn_view(site: &SiteFile, cam: &CameraKey) -> Option<ViewKey> {
    let home = home_view(cam);
    if site.cameras.contains_key(&home) {
        return Some(home);
    }
    site.cameras.keys().find(|v| v.camera == *cam).cloned()
}

/// Which way each placed camera looks now, keyed by the one view of it the map draws a facing
/// mark on (its home view, else its first).
pub fn facings(s: &SitemapState) -> BTreeMap<ViewKey, Facing> {
    facings_at(s, Instant::now())
}

/// [`facings`] at `now`.
pub(super) fn facings_at(s: &SitemapState, now: Instant) -> BTreeMap<ViewKey, Facing> {
    let Some(site) = s.site.as_ref() else {
        return BTreeMap::new();
    };
    let guessed: BTreeSet<CameraKey> = site
        .guessed_headings()
        .into_iter()
        .map(|(cam, _)| cam)
        .collect();
    let lost = PoseState::Unknown { since: now };
    let mut out = BTreeMap::new();
    for cam in site.cameras.keys().map(|v| &v.camera) {
        let Some(view) = drawn_view(site, cam) else {
            continue;
        };
        if out.contains_key(&view) {
            continue;
        }
        let Some(pose) = site.cameras.get(&view) else {
            continue;
        };
        let state = s.poses.get(&view);
        let by_pan = || {
            s.pans
                .get(cam)
                .filter(|_| !after_scan::anchor_is_wrong(s, cam))
                .and_then(|t| t.turned_deg(site.deg_per_unit(cam)))
        };
        // The live picture is compared with the home frame, so it speaks for the home view only.
        let by_picture = match view.view {
            View::Home => s.live.turned(cam, now),
            _ => Turned::Rules,
        };
        let (state, turned_deg) = match by_picture {
            Turned::By(turned) => (None, Some(turned)),
            Turned::Lost => (Some(&lost), None),
            Turned::Rules => (state_after_scan(s, cam, state, &lost, now), by_pan()),
        };
        let clues = Clues {
            state,
            stored_yaw: pose.yaw_deg.value,
            turned_deg,
            guessed: guessed.contains(cam),
        };
        let view_yaw = |v: View| {
            let key = ViewKey {
                camera: cam.clone(),
                view: v,
            };
            site.cameras.get(&key).map(|p| p.yaw_deg.value)
        };
        out.insert(view, facing(&clues, view_yaw));
    }
    out
}
