//! The UI-thread half of a record round (ADR-0063, "Applying pulled changes").
//!
//! Pulled changes go through the app's own messages ([`Msg::AddCamera`], [`Msg::SetTheme`], …),
//! so tiles, the layout and the saved config react exactly as they do to a local edit. Then the
//! round goes on with [`Effect::SyncPushRecords`].

use std::fmt;

use camdeck_config::model::{CameraConfig, Config};
use camdeck_sync::records::merge::Change;

use super::guard::Base;
use super::mapper;
use crate::state::{AppState, Effect, Msg, clean_group, update};
use crate::sync_flow::{SyncError, SyncReport, SyncStatus};

/// Changes pulled by phase one, and how the items looked when the pull began (see
/// [`Base`]). Its `Debug` shows only the count: payloads are plaintext.
pub struct Pulled(pub Vec<Change>, pub Base);

impl fmt::Debug for Pulled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pulled({} changes)", self.0.len())
    }
}

/// Whether a round result still belongs to the running round (not to a signed-out account).
fn live(state: &AppState) -> bool {
    state.sync.account.is_some() && state.sync.status == SyncStatus::Syncing
}

/// Phase one answered: apply the changes and go on to phase two, or end the round.
pub fn pulled(state: &mut AppState, result: Result<Pulled, SyncError>) -> Vec<Effect> {
    if !live(state) || stale(&result) {
        return Vec::new();
    }
    match result {
        Ok(Pulled(changes, base)) => {
            // The user may have edited while the pull ran; their version stays and goes out next.
            let changes = base.keep_edits(&mapper::edit_items(&state.to_config()), changes);
            let mut fx = apply_changes(state, &changes);
            fx.push(Effect::SyncPushRecords);
            fx
        }
        Err(e) => round_finished(state, Err(e)),
    }
}

/// A round ended: show the result and plan the next automatic round. Cameras whose password
/// came from another device stop asking for one, and reopen with it (ADR-0081); so does a cloud
/// camera, which never asks (ADR-0084).
pub fn round_finished(state: &mut AppState, result: Result<SyncReport, SyncError>) -> Vec<Effect> {
    if stale(&result) {
        return Vec::new();
    }
    let mut fx = Vec::new();
    if live(state) {
        state.sync_auto.finished(&result);
        if let Ok(r) = &result {
            let unsynced = super::status::unsynced_of(state);
            state.sync_anomaly.round(r.pushed, &unsynced);
        }
        let ids = result.as_ref().map_or(&[][..], |r| &r.passwords);
        // A cloud camera never waits for a password (ADR-0084), so one stuck from before stops.
        let stuck = state
            .cameras
            .iter()
            .any(|c| c.needs_secret && !c.provider.is_lan());
        let waiting = (!ids.is_empty() || stuck).then(|| state.to_config().camera);
        for cam in waiting.into_iter().flatten() {
            let synced = ids.iter().any(|i| i == cam.id.as_str());
            if cam.needs_secret && (synced || !cam.provider.is_lan()) {
                let cam = CameraConfig {
                    needs_secret: false,
                    ..cam
                };
                fx.extend(update(state, Msg::EditCamera(cam)));
            }
        }
    }
    state.sync.finished(result);
    fx
}

/// A phase that a sign-out cut short: it belongs to a round that is gone, so it must not end
/// the round that runs now.
fn stale<T>(result: &Result<T, SyncError>) -> bool {
    matches!(result, Err(SyncError::Cancelled))
}

/// One timer tick: start a round when one is due and none runs.
pub fn tick(state: &mut AppState) -> Option<Effect> {
    if !state.sync_auto.tick() {
        return None;
    }
    let account = state.sync.begin_sync()?;
    Some(if state.sync.needs_keys() {
        Effect::SyncKeys(account)
    } else {
        Effect::SyncRun(account)
    })
}

/// The camera without the fields that change in place, to tell them from an edit that reopens
/// the stream: the group and the display name.
fn without_light_fields(c: &CameraConfig) -> CameraConfig {
    CameraConfig {
        group: String::new(),
        name: String::new(),
        ..c.clone()
    }
}

/// Applies `changes` to the app through its messages. Returns their effects, with one
/// [`Effect::SaveConfig`] at most.
fn apply_changes(state: &mut AppState, changes: &[Change]) -> Vec<Effect> {
    let before = state.to_config();
    let mut after = before.clone();
    if mapper::apply(&mut after, changes) == 0 {
        return Vec::new();
    }
    let mut fx = Vec::new();
    for old in &before.camera {
        if !after.camera.iter().any(|c| c.id == old.id) {
            fx.extend(update(state, Msg::RemoveCamera(old.id.clone())));
        }
    }
    let mut in_place = false;
    for cam in &after.camera {
        match before.camera.iter().find(|c| c.id == cam.id) {
            None => fx.extend(update(state, Msg::AddCamera(cam.clone()))),
            Some(old) if old == cam => {}
            Some(old) => {
                if old.provider.is_lan() && !mapper::same_login(old, cam) {
                    // The old password was typed for the old login, whatever the flags say now.
                    // Before the save and the restart below, so the tile never sends it.
                    fx.push(Effect::ForgetLanSecret(cam.id.clone()));
                }
                if without_light_fields(old) != without_light_fields(cam) {
                    fx.extend(update(state, Msg::EditCamera(cam.clone())));
                } else if old.name != cam.name {
                    // Not `Msg::EditCamera`: it restarts the stream and drops the camera's
                    // state, and a name changes neither.
                    if let Some(view) = state.cameras.iter_mut().find(|c| c.id == cam.id) {
                        view.name.clone_from(&cam.name);
                    }
                    in_place = true;
                }
                if old.group != cam.group {
                    // Not `Msg::SetCameraGroup`: that one closes the group dialog.
                    match clean_group(&cam.group) {
                        Some(g) => state.groups.insert(cam.id.clone(), g),
                        None => state.groups.remove(&cam.id),
                    };
                    in_place = true;
                }
            }
        }
    }
    fx.extend(apply_prefs(state, &before, &after));
    let mut saved = false;
    fx.retain(|e| !matches!(e, Effect::SaveConfig) || !std::mem::replace(&mut saved, true));
    if in_place && !saved {
        fx.push(Effect::SaveConfig);
    }
    fx
}

fn apply_prefs(state: &mut AppState, before: &Config, after: &Config) -> Vec<Effect> {
    let (b, a) = (&before.ui, &after.ui);
    let mut msgs = Vec::new();
    if b.language != a.language {
        msgs.push(Msg::SetLanguage(a.language));
    }
    if b.theme != a.theme {
        msgs.push(Msg::SetTheme(a.theme));
    }
    if b.accent != a.accent {
        msgs.push(Msg::SetAccent(a.accent));
    }
    if b.list_mode != a.list_mode {
        msgs.push(Msg::SetListMode(a.list_mode));
    }
    if b.preset_view_mode != a.preset_view_mode {
        msgs.push(Msg::SetPresetViewMode(a.preset_view_mode));
    }
    if before.notifications != after.notifications {
        msgs.push(Msg::SetNotificationConfig(after.notifications.clone()));
    }
    if before.detection != after.detection {
        msgs.push(Msg::SetDetectionConfig(after.detection.clone()));
    }
    msgs.into_iter().flat_map(|m| update(state, m)).collect()
}

#[cfg(test)]
#[path = "apply_tests.rs"]
mod tests;
