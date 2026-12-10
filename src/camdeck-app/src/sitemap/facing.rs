//! App side of the map's facing marks (ADR-0068, notes of 2026-12-10): keeps the pan the PTZ
//! observer already reads, and works out which way each placed camera looks now with
//! [`camdeck_sitemap::facing`].
//!
//! Nothing here reads or moves a camera. Pans arrive only from the observer's existing
//! `position()` reads, at its own pace (one stable read every few seconds when idle, every second
//! while moving), and a repeat within the reading noise changes nothing.

use std::collections::{BTreeMap, BTreeSet};

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_sitemap::facing::{Clues, Facing, facing};
use camdeck_sitemap::model::SiteFile;
use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::pose_watch::MoveCause;
use camdeck_sitemap::{CameraKey, View, ViewKey};

use super::{SitemapMsg, SitemapState, key_of};
use crate::state::scan::{ScanEffect, ScanStep};
use crate::state::{AppState, Msg, PtzObservation};
use crate::story::preset_slot;

/// Sends what one stable observer read found: the preset, then the pan for the map.
pub(crate) fn observed(send: &impl Fn(Msg), device: &DeviceId, obs: PtzObservation, pan: f32) {
    send(Msg::PtzObserved(device.clone(), obs));
    send(Msg::Sitemap(SitemapMsg::Panned(device.clone(), pan)));
}

/// Records a pan the observer read from camera `id`. Cameras not on the map are ignored.
pub(super) fn on_pan(state: &mut AppState, id: &DeviceId, pan: f32) {
    let cam = key_of(state, id);
    let s = &mut state.sitemap;
    let Some(home) = s.site.as_ref().and_then(|site| drawn_view(site, &cam)) else {
        return;
    };
    let home_applies = s
        .poses
        .get(&home)
        .is_none_or(|p| matches!(p, PoseState::Known { view, .. } if *view == home.view));
    s.pans.entry(cam).or_default().report(pan, home_applies);
}

/// Camera `id` is being removed: its pans go too, so the same camera added again takes a
/// fresh anchor instead of facing the way it last looked. Call before it leaves the list.
pub(crate) fn forget(state: &mut AppState, id: &DeviceId) {
    let cam = key_of(state, id);
    state.sitemap.pans.remove(&cam);
}

/// A move of camera `cam` is about to run: its last pan no longer says where it looks.
pub(super) fn moving(s: &mut SitemapState, cam: &CameraKey) {
    if let Some(track) = s.pans.get_mut(cam) {
        track.moved();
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

/// The view of `cam` the map draws: its home view, or else its first one.
fn drawn_view(site: &SiteFile, cam: &CameraKey) -> Option<ViewKey> {
    let home = ViewKey {
        camera: cam.clone(),
        view: View::Home,
    };
    if site.cameras.contains_key(&home) {
        return Some(home);
    }
    site.cameras.keys().find(|v| v.camera == *cam).cloned()
}

/// Which way each placed camera looks now, keyed by the one view of it the map draws a facing
/// mark on (its home view, else its first).
pub fn facings(s: &SitemapState) -> BTreeMap<ViewKey, Facing> {
    let Some(site) = s.site.as_ref() else {
        return BTreeMap::new();
    };
    let guessed: BTreeSet<CameraKey> = site
        .guessed_headings()
        .into_iter()
        .map(|(cam, _)| cam)
        .collect();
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
        let clues = Clues {
            state: s.poses.get(&view),
            stored_yaw: pose.yaw_deg.value,
            turned_deg: s
                .pans
                .get(cam)
                .and_then(|t| t.turned_deg(site.deg_per_unit(cam))),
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
