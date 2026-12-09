//! PTZ presets: saving, renaming, deleting with undo, and their thumbnails.

use std::collections::BTreeMap;
use std::time::Duration;

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Preset;
use camdeck_media::session::StateKind;

use super::alarms::ThumbPixels;
use super::effect::Effect;
use super::msg::Msg;
use super::ptz::PtzCmd;
use super::shell::{Dialog, open};
use super::{AppState, unrouted};

/// How long after a preset goto before capturing a fresh thumbnail from the live stream,
/// giving the pan/tilt motor time to reach the target and the picture to settle (ADR-0056).
pub const PRESET_THUMB_GOTO_SETTLE: Duration = Duration::from_secs(4);
/// Shorter settle window after `PtzObserved` already confirmed arrival at a preset (ADR-0056).
pub const PRESET_THUMB_OBSERVED_SETTLE: Duration = Duration::from_millis(1500);

/// Most decoded preview pixels kept in memory across all cameras (8 MiB, about 35 pictures).
const PRESET_THUMB_MEM_CAP: usize = 8 * 1024 * 1024;

impl AppState {
    pub fn preset_names_for(&self, id: &DeviceId) -> Option<&BTreeMap<String, String>> {
        self.settings.preset_names.get(id.as_str())
    }

    /// Whether `preset`'s current display name on LAN device `id` was borrowed from its EZVIZ
    /// cloud twin (ADR-0059 addendum).
    pub fn is_cloud_named_preset(&self, id: &DeviceId, preset: &PresetId) -> bool {
        self.cloud_named_presets
            .get(id)
            .is_some_and(|set| set.contains(preset))
    }

    /// Keeps decoded preview pixels in memory, newest revision wins; the oldest pictures go first
    /// once the total passes [PRESET_THUMB_MEM_CAP] (they reload from disk when shown again).
    fn store_preset_thumb(&mut self, device: DeviceId, preset: PresetId, pixels: ThumbPixels) {
        if pixels.rgba.len() > PRESET_THUMB_MEM_CAP {
            return;
        }
        self.preset_thumb_rev = self.preset_thumb_rev.wrapping_add(1).max(1);
        self.preset_thumbs
            .insert((device, preset), (self.preset_thumb_rev, pixels));
        let mut total: usize = self.preset_thumbs.values().map(|(_, p)| p.rgba.len()).sum();
        while total > PRESET_THUMB_MEM_CAP {
            let Some(oldest) = self
                .preset_thumbs
                .iter()
                .min_by_key(|(_, (rev, _))| *rev)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some((_, gone)) = self.preset_thumbs.remove(&oldest) {
                total = total.saturating_sub(gone.rgba.len());
            }
        }
    }

    /// Cached preview thumbnail pixels and revision for `(id, preset)`, if available.
    pub fn preset_thumb(&self, id: &DeviceId, preset: &PresetId) -> Option<(u64, &ThumbPixels)> {
        self.preset_thumbs
            .get(&(id.clone(), preset.clone()))
            .map(|(rev, px)| (*rev, px))
    }
}

/// Saves, renames and deletes presets and keeps their thumbnails.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::PresetsLoaded(id, list) => {
            if state.camera(&id).is_some() {
                let keep: Vec<PresetId> = list.iter().map(|p| p.id.clone()).collect();
                state.presets.insert(id.clone(), list);
                crate::preset_undo::hide_held(state, &id);
                // An empty list is never trusted to prune pictures: a read that went to the
                // wrong route or failed looks the same. Deleting a preset removes its picture.
                if keep.is_empty() {
                    return Vec::new();
                }
                state
                    .preset_thumbs
                    .retain(|(d, p), _| d != &id || keep.iter().any(|k| k == p));
                return vec![Effect::SyncPresetThumbs { device: id, keep }];
            }
            Vec::new()
        }
        Msg::PresetCloudNames(id, cloud_ids) => {
            if state.camera(&id).is_some() {
                if cloud_ids.is_empty() {
                    state.cloud_named_presets.remove(&id);
                } else {
                    state.cloud_named_presets.insert(id, cloud_ids);
                }
            }
            Vec::new()
        }
        Msg::OpenSavePreset {
            device,
            default_index,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            state.notifications.open = false;
            open(
                state,
                Dialog::SavePreset {
                    device,
                    default_index,
                },
            )
        }
        Msg::OpenRenamePreset {
            device,
            preset,
            initial,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            state.notifications.open = false;
            open(
                state,
                Dialog::RenamePreset {
                    device,
                    preset,
                    initial,
                },
            )
        }
        Msg::RenamePreset {
            device,
            preset,
            name,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            let trimmed = name.trim();
            let mut fx = Vec::new();
            if trimmed.is_empty() {
                clear_preset_name(&mut state.settings.preset_names, &device, &preset);
            } else {
                state
                    .settings
                    .preset_names
                    .entry(device.as_str().to_owned())
                    .or_default()
                    .insert(preset.as_str().to_owned(), trimmed.to_owned());
                fx.push(Effect::Ptz(
                    device,
                    PtzCmd::RenamePreset {
                        preset,
                        name: trimmed.to_owned(),
                    },
                ));
            }
            if matches!(state.dialogs.open, Some(Dialog::RenamePreset { .. })) {
                state.dialogs.open = None;
            }
            fx.push(Effect::SaveConfig);
            fx
        }
        Msg::PresetRenamed { device, list } => {
            if let Some(list) = list
                && state.camera(&device).is_some()
            {
                state.presets.insert(device.clone(), list);
                crate::preset_undo::hide_held(state, &device);
            }
            Vec::new()
        }
        Msg::PresetThumbReady {
            device,
            preset,
            pixels,
        } => {
            let known_preset = state
                .presets
                .get(&device)
                .is_some_and(|list| list.iter().any(|p| p.id == preset))
                || state.active_preset.get(&device) == Some(&preset);
            if state.camera(&device).is_some() && known_preset {
                state.store_preset_thumb(device, preset, pixels);
            }
            Vec::new()
        }
        Msg::PresetThumbsRestored { device, thumbs } => {
            if state.camera(&device).is_some() {
                for (preset, pixels) in thumbs {
                    let known = state
                        .presets
                        .get(&device)
                        .is_some_and(|list| list.iter().any(|p| p.id == preset));
                    let key = (device.clone(), preset);
                    if known && !state.preset_thumbs.contains_key(&key) {
                        state.store_preset_thumb(key.0, key.1, pixels);
                    }
                }
            }
            Vec::new()
        }
        Msg::PresetThumbSettleDue {
            device,
            preset,
            moves,
        } => {
            let still_at_move = state.ptz_moves.get(&device).copied() == Some(moves);
            let still_active = state.active_preset.get(&device) == Some(&preset);
            let live = state
                .tiles
                .get(&device)
                .is_some_and(|t| t.state == StateKind::Live);
            let known = state
                .presets
                .get(&device)
                .is_some_and(|list| list.iter().any(|p| p.id == preset));
            if still_at_move && still_active && live && known {
                vec![Effect::CapturePresetThumb { device, preset }]
            } else {
                Vec::new()
            }
        }
        Msg::SavePreset { device, name } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            let clean = name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            if matches!(state.dialogs.open, Some(Dialog::SavePreset { .. })) {
                state.dialogs.open = None;
            }
            vec![Effect::Ptz(device, PtzCmd::SavePreset(clean))]
        }
        Msg::PresetSaved {
            device,
            preset,
            name,
            list,
        } => {
            if state.camera(&device).is_none() {
                return Vec::new();
            }
            let clean = name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            let mut save_config = false;
            if let Some(ref custom) = clean {
                state
                    .settings
                    .preset_names
                    .entry(device.as_str().to_owned())
                    .or_default()
                    .insert(preset.as_str().to_owned(), custom.clone());
                save_config = true;
            }
            let live = state
                .tiles
                .get(&device)
                .is_some_and(|t| t.state == StateKind::Live);
            match list {
                Some(list) => {
                    state.presets.insert(device.clone(), list);
                }
                None => {
                    let entry = state.presets.entry(device.clone()).or_default();
                    if !entry.iter().any(|p| p.id == preset) {
                        entry.push(Preset {
                            id: preset.clone(),
                            name: clean.unwrap_or_default(),
                            position: None,
                        });
                    }
                }
            }
            crate::preset_undo::saved(state, &device, &preset);
            let mut fx = Vec::new();
            if save_config {
                fx.push(Effect::SaveConfig);
            }
            if live {
                fx.push(Effect::CapturePresetThumb { device, preset });
            }
            fx
        }
        Msg::DeletePreset { device, preset } => crate::preset_undo::hold(state, device, preset),
        Msg::PresetDeleted {
            device,
            preset,
            list,
        } => {
            let had_name = clear_preset_name(&mut state.settings.preset_names, &device, &preset);
            let had_area = clear_preset_name(&mut state.settings.preset_areas, &device, &preset);
            state.area.forget_preset(&device, &preset);
            if state.active_preset.get(&device) == Some(&preset) {
                state.active_preset.remove(&device);
            }
            state
                .preset_thumbs
                .remove(&(device.clone(), preset.clone()));
            if let Some(set) = state.cloud_named_presets.get_mut(&device) {
                set.remove(&preset);
            }
            match list {
                Some(list) => {
                    state.presets.insert(device.clone(), list);
                }
                None => {
                    if let Some(entry) = state.presets.get_mut(&device) {
                        entry.retain(|p| p.id != preset);
                    }
                }
            }
            let mut fx = vec![Effect::DeletePresetThumb { device, preset }];
            if had_name || had_area {
                fx.push(Effect::SaveConfig);
            }
            fx
        }
        Msg::UndoDeletePreset(device) => crate::preset_undo::undo(state, &device),
        Msg::CommitPresetDelete(device) => crate::preset_undo::commit(state, &device),
        Msg::PresetUndoAnnounced(device) => crate::preset_undo::announced(state, &device),
        other => unrouted(other),
    }
}

pub(super) fn clear_preset_name<V>(
    map: &mut BTreeMap<String, BTreeMap<String, V>>,
    device: &DeviceId,
    preset: &PresetId,
) -> bool {
    let Some(per_dev) = map.get_mut(device.as_str()) else {
        return false;
    };
    let removed = per_dev.remove(preset.as_str()).is_some();
    if per_dev.is_empty() {
        map.remove(device.as_str());
    }
    removed
}
