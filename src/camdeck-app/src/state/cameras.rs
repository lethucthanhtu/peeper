//! Cameras: the camera list, list groups, import, and linked twins of one physical camera.

use std::collections::HashMap;

use camdeck_config::model::CameraConfig;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};

use super::effect::Effect;
use super::msg::Msg;
use super::playback::close_playback;
use super::rename;
use super::shell::{Dialog, open};
use super::{AppState, unrouted};

/// One camera as the UI sees it: the [`CameraConfig`] fields (none of them secret).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraView {
    pub id: DeviceId,
    pub name: String,
    pub provider: ProviderId,
    pub preset: PresetKey,
    pub host: String,
    pub rtsp_port: u16,
    pub onvif_port: u16,
    pub username: Option<String>,
    pub main_path: Option<String>,
    pub sub_path: Option<String>,
    pub needs_secret: bool,
}

/// Longest group name kept, in characters.
pub const GROUP_MAX_CHARS: usize = 32;

impl From<CameraConfig> for CameraView {
    fn from(c: CameraConfig) -> Self {
        CameraView {
            id: c.id,
            name: c.name,
            provider: c.provider,
            preset: c.preset,
            host: c.host,
            rtsp_port: c.rtsp_port,
            onvif_port: c.onvif_port,
            username: c.username,
            main_path: c.main_path,
            sub_path: c.sub_path,
            needs_secret: c.needs_secret,
        }
    }
}

impl From<&CameraView> for CameraConfig {
    fn from(v: &CameraView) -> Self {
        CameraConfig {
            id: v.id.clone(),
            name: v.name.clone(),
            provider: v.provider.clone(),
            preset: v.preset.clone(),
            host: v.host.clone(),
            rtsp_port: v.rtsp_port,
            onvif_port: v.onvif_port,
            username: v.username.clone(),
            main_path: v.main_path.clone(),
            sub_path: v.sub_path.clone(),
            needs_secret: v.needs_secret,
            // A view does not carry the group; `AppState::to_config` fills it in.
            group: String::new(),
        }
    }
}

impl AppState {
    /// The list group of a camera, if it has one.
    pub fn group(&self, id: &DeviceId) -> Option<&str> {
        self.groups.get(id).map(String::as_str)
    }

    /// Every group in use, each once, sorted for the group picker.
    pub fn group_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.groups.values().cloned().collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names
    }

    /// Physical camera groups across `self.cameras` matched unambiguously via `self.names`
    /// serials. Cameras without a known serial stay in their own singleton group.
    pub fn physical_camera_groups(&self) -> Vec<Vec<DeviceId>> {
        let entries: Vec<(DeviceId, Option<String>)> = self
            .cameras
            .iter()
            .map(|c| {
                let serial = self
                    .names
                    .get(&c.id)
                    .and_then(|v| crate::wiring::normalize_serial(v.serial.as_deref()));
                (c.id.clone(), serial)
            })
            .collect();
        crate::wiring::group_by_serial(&entries)
    }

    /// Other configured devices linked to the same physical camera as `id` (via `self.names`).
    pub fn linked_twins(&self, id: &DeviceId) -> Vec<DeviceId> {
        self.physical_camera_groups()
            .into_iter()
            .find(|g| g.contains(id))
            .map(|g| g.into_iter().filter(|d| d != id).collect())
            .unwrap_or_default()
    }

    /// The one canonical device of a physical camera group, shared by the schedule dialog, the
    /// ticker, the PTZ observer and save-time cleanup so they never disagree on which twin owns
    /// the schedule. Ranks, highest first:
    /// 1. a member with loaded presets (the device "Run now" and the ticker move),
    /// 2. a LAN camera over a cloud bridge device,
    /// 3. a member that already holds a saved schedule,
    /// 4. list order.
    pub fn schedule_canonical(&self, members: &[DeviceId]) -> Option<DeviceId> {
        members
            .iter()
            .enumerate()
            .max_by_key(|(idx, id)| {
                (
                    self.presets.get(*id).is_some_and(|p| !p.is_empty()),
                    !id.is_bridge(),
                    self.settings.preset_schedules.contains_key(id.as_str()),
                    std::cmp::Reverse(*idx),
                )
            })
            .map(|(_, id)| id.clone())
    }

    /// The physical camera group holding `id` (just `id` when it has no linked twin) and its
    /// canonical device.
    pub fn schedule_group(&self, id: &DeviceId) -> (DeviceId, Vec<DeviceId>) {
        let members = self
            .physical_camera_groups()
            .into_iter()
            .find(|g| g.contains(id))
            .unwrap_or_else(|| vec![id.clone()]);
        let canonical = self
            .schedule_canonical(&members)
            .unwrap_or_else(|| id.clone());
        (canonical, members)
    }

    /// The canonical device id for a physical camera group when grouping into areas (ADR-0060):
    /// prefers a LAN (non-bridge) camera over its cloud bridge twin, then earliest list order.
    pub fn area_canonical(&self, members: &[DeviceId]) -> Option<DeviceId> {
        members
            .iter()
            .enumerate()
            .max_by_key(|(idx, id)| (!id.is_bridge(), std::cmp::Reverse(*idx)))
            .map(|(_, id)| id.clone())
    }

    /// The physical camera group holding `id` (just `id` when it has no linked twin) and its
    /// canonical device id for areas.
    pub fn area_group(&self, id: &DeviceId) -> (DeviceId, Vec<DeviceId>) {
        let members = self
            .physical_camera_groups()
            .into_iter()
            .find(|g| g.contains(id))
            .unwrap_or_else(|| vec![id.clone()]);
        let canonical = self.area_canonical(&members).unwrap_or_else(|| id.clone());
        (canonical, members)
    }

    /// One canonical `DeviceId` per physical camera currently configured, in list order.
    /// Linked twin cameras (e.g. LAN + cloud bridge sharing a hardware serial) appear once.
    pub fn canonical_cameras(&self) -> Vec<DeviceId> {
        self.physical_camera_groups()
            .into_iter()
            .filter_map(|g| self.area_canonical(&g))
            .collect()
    }

    pub fn camera(&self, id: &DeviceId) -> Option<&CameraView> {
        self.cameras.iter().find(|c| &c.id == id)
    }

    /// The name shown for `id` everywhere: see [`crate::names::display_name`].
    pub fn display_name(&self, id: &DeviceId) -> String {
        let alias = self.camera(id).map(|c| c.name.as_str());
        crate::names::display_name(id, alias, &self.names)
    }
}

/// Adds, edits, groups, imports and removes cameras.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::AddCamera(cam) => {
            let id = cam.id.clone();
            if let Some(g) = clean_group(&cam.group) {
                state.groups.insert(id.clone(), g);
            }
            // The id exists: replace in place like EditCamera (the paved road; Import skips known
            // ids), so the camera keeps its list position and forgets the old connection.
            let existed = if let Some(slot) = state.cameras.iter_mut().find(|c| c.id == id) {
                *slot = cam.into();
                forget_connection(state, &id);
                true
            } else {
                state.cameras.push(cam.into());
                false
            };
            state.place(id.clone());
            let mut fx = vec![Effect::SaveConfig, Effect::SaveLayout];
            if existed {
                fx.push(Effect::StopTile(id.clone()));
            }
            fx.push(Effect::StartTile(id));
            fx
        }
        Msg::EditCamera(cam) => {
            let id = cam.id.clone();
            let Some(slot) = state.cameras.iter_mut().find(|c| c.id == id) else {
                return Vec::new();
            };
            *slot = cam.into();
            forget_connection(state, &id);
            vec![
                Effect::SaveConfig,
                Effect::StopTile(id.clone()),
                Effect::StartTile(id),
            ]
        }
        Msg::RenameCamera { device, name } => rename::rename(state, &device, &name),
        Msg::OpenCameraGroup(id) => {
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            state.notifications.open = false;
            open(state, Dialog::CameraGroup(id))
        }
        Msg::SetCameraGroup(id, group) => {
            if matches!(state.dialogs.open, Some(Dialog::CameraGroup(_))) {
                state.dialogs.open = None;
            }
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            // A group already in use under another case is joined as it is spelt.
            let group = clean_group(&group).map(|g| {
                let low = g.to_lowercase();
                state
                    .groups
                    .iter()
                    .find(|(other, name)| **other != id && name.to_lowercase() == low)
                    .map_or(g, |(_, name)| name.clone())
            });
            if state.groups.get(&id) == group.as_ref() {
                return Vec::new();
            }
            match group {
                Some(g) => state.groups.insert(id, g),
                None => state.groups.remove(&id),
            };
            vec![Effect::SaveConfig]
        }
        Msg::RemoveCamera(id) => {
            if state.camera(&id).is_none() {
                return Vec::new();
            }
            // If this camera has a surviving linked twin (for example removing a LAN camera whose
            // cloud twin stays configured), hand the area membership to the surviving twin so the
            // physical camera does not become unassigned.
            let mut scan_fx = super::scan::on_removed(state, &id);
            scan_fx.extend(super::pan_measure::on_removed(state, &id));
            let surviving_twins = state.linked_twins(&id);
            let area_replacement = state.area_canonical(&surviving_twins);
            if surviving_twins.is_empty() {
                crate::sitemap::forget(state, &id);
            }
            state.cameras.retain(|c| c.id != id);
            state.groups.remove(&id);
            for area in &mut state.settings.areas {
                if let Some(ref rep) = area_replacement {
                    if area.cameras.contains(rep) {
                        area.cameras.retain(|d| d != &id);
                    } else {
                        for slot in &mut area.cameras {
                            if slot == &id {
                                *slot = rep.clone();
                            }
                        }
                    }
                } else {
                    area.cameras.retain(|d| d != &id);
                }
            }
            if let Some(saved_pos) = state.settings.map_cameras.remove(id.as_str())
                && let Some(ref rep) = area_replacement
            {
                state
                    .settings
                    .map_cameras
                    .entry(rep.as_str().to_owned())
                    .or_insert(saved_pos);
            }
            for slot in state.layout.pages.iter_mut().flatten() {
                if slot.as_ref() == Some(&id) {
                    *slot = None;
                }
            }
            state.leave_fullscreen_if_empty();
            state.tiles.remove(&id);
            forget_connection(state, &id);
            state.settings.preset_names.remove(id.as_str());
            state.settings.preset_areas.remove(id.as_str());
            state.settings.preset_area_sync.remove(id.as_str());
            state.area_sync.forget(&id);
            state.active_preset.remove(&id);
            state.ptz_moves.remove(&id);
            state.ptz_activity.remove(&id);
            state.pending_scheduled.remove(&id);
            state.ptz_observing.remove(&id);
            state.arrivals.forget(&id);
            state.settings.live_quality.remove(id.as_str());
            state.settings.preset_schedules.remove(id.as_str());
            state.preset_scheduler.forget(&id);
            if matches!(
                &state.dialogs.open,
                Some(Dialog::PresetSchedule(d) | Dialog::CameraGroup(d)) if d == &id
            ) {
                state.dialogs.open = None;
            }
            state.recordings.remove(&id);
            state.audio.volumes.remove(&id);
            if state.audio.plays(&id) {
                state.audio.on = None;
            }
            if state.audio.talk_muted.as_ref() == Some(&id) {
                state.audio.talk_muted = None;
            }
            state.day_events.forget_device(&id);
            state.ptz_failures.forget(&id);
            state.preset_undo.forget(&id);
            let mut fx = vec![
                Effect::StopTile(id.clone()),
                Effect::DeleteCameraPresetThumbs(id.clone()),
                Effect::DeleteDeviceKey(id.clone()),
                Effect::SaveConfig,
                Effect::SaveLayout,
            ];
            fx.splice(0..0, scan_fx);
            if state.playback.as_ref().is_some_and(|p| p.device == id) {
                fx.extend(close_playback(state));
            }
            fx
        }
        Msg::ImportCameras(cams, done) => {
            let mut fx = Vec::new();
            for cam in cams {
                if state.camera(&cam.id).is_some() {
                    continue;
                }
                let id = cam.id.clone();
                if let Some(g) = clean_group(&cam.group) {
                    state.groups.insert(id.clone(), g);
                }
                state.cameras.push(cam.into());
                state.place(id.clone());
                fx.push(Effect::StartTile(id));
            }
            let mut out = vec![
                Effect::SaveConfig,
                Effect::SaveLayout,
                Effect::WriteImportDone(done),
            ];
            out.extend(fx);
            out
        }
        Msg::SkipImport(done) => vec![Effect::WriteImportDone(done)],
        other => unrouted(other),
    }
}

/// A group name as saved: inner runs of blanks folded to one space, trimmed, at most
/// [`GROUP_MAX_CHARS`] characters. `None` when nothing is left (no group).
pub fn clean_group(raw: &str) -> Option<String> {
    let g: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(GROUP_MAX_CHARS)
        .collect();
    let g = g.trim_end().to_owned();
    (!g.is_empty()).then_some(g)
}

/// The group of each camera as loaded from the config. Names that differ only in
/// case join one group, spelt the way the first camera in config order spells it.
pub(super) fn load_groups(cameras: &[CameraConfig]) -> HashMap<DeviceId, String> {
    let mut seen: Vec<String> = Vec::new();
    let mut groups = HashMap::new();
    for c in cameras {
        let Some(g) = clean_group(&c.group) else {
            continue;
        };
        let low = g.to_lowercase();
        let name = match seen.iter().find(|s| s.to_lowercase() == low) {
            Some(first) => first.clone(),
            None => {
                seen.push(g.clone());
                g
            }
        };
        groups.insert(c.id.clone(), name);
    }
    groups
}

/// Forgets what was learned from a camera's connection: its chosen stream, presets and their
/// thumbnails, and the per-camera dialogs and panels. Edit, replace-by-Add and Remove all use it.
fn forget_connection(state: &mut AppState, id: &DeviceId) {
    state.chosen.remove(id);
    state.presets.remove(id);
    state.cloud_named_presets.remove(id);
    state.preset_thumbs.retain(|(d, _), _| d != id);
    state.talk.forget(id);
    state.quick.forget(id);
    state.cam_settings.forget(id);
    state.area.forget(id);
    state.maint.forget(id);
}
