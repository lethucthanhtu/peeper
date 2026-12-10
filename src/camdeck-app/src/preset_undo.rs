//! A preset delete that waits for its Undo toast (audit UX-05).
//!
//! The camera cannot put a deleted preset back: its PTZ API can go to or save a preset, never move
//! to an absolute position. So a confirmed delete is not sent at once. The preset leaves the list
//! and Peeper holds the delete while the Undo toast is up; Undo puts the preset back as it was,
//! and the camera never hears of it. When the toast runs out or is closed, the delete goes to the
//! camera ([`Msg::CommitPresetDelete`](crate::state::Msg::CommitPresetDelete)), and
//! [`Msg::PresetDeleted`](crate::state::Msg::PresetDeleted) clears the name, area and picture as
//! before. A second delete on the same camera sends the held one first. A delete still held when
//! Peeper quits is never sent, so the preset is still there next time.

use std::collections::HashMap;

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::Preset;

use crate::state::{AppState, Effect, PtzCmd};

/// One delete that was confirmed but not sent yet.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    preset: PresetId,
    /// The list entry taken out, and where it was, so Undo puts it back in place.
    entry: Option<(usize, Preset)>,
    /// What the Undo toast calls the preset: its stored name, the camera's name, or its number.
    label: String,
    /// The tile showed the Undo toast for this delete.
    told: bool,
}

/// The held delete of each camera.
#[derive(Clone, Debug, Default)]
pub struct PresetUndo(HashMap<DeviceId, Held>);

impl PresetUndo {
    /// Drops a held delete of `device` without sending it, for a camera that was removed.
    pub fn forget(&mut self, device: &DeviceId) {
        self.0.remove(device);
    }

    /// What to call the held preset in the Undo toast, while that toast was not shown yet.
    pub fn due(&self, device: &DeviceId) -> Option<&str> {
        let held = self.0.get(device).filter(|h| !h.told)?;
        Some(&held.label)
    }
}

/// [`Msg::DeletePreset`](crate::state::Msg::DeletePreset): takes the preset out of the list and
/// holds the delete. A delete already held on this camera is sent now.
pub(crate) fn hold(state: &mut AppState, device: DeviceId, preset: PresetId) -> Vec<Effect> {
    if state.camera(&device).is_none() {
        return Vec::new();
    }
    let fx = commit(state, &device);
    let entry = state.presets.get_mut(&device).and_then(|list| {
        let at = list.iter().position(|p| p.id == preset)?;
        Some((at, list.remove(at)))
    });
    let label = state
        .preset_names_for(&device)
        .and_then(|m| m.get(preset.as_str()).cloned())
        .or_else(|| entry.as_ref().map(|(_, p)| p.name.clone()))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| preset.as_str().to_owned());
    let held = Held {
        preset,
        entry,
        label,
        told: false,
    };
    state.preset_undo.0.insert(device, held);
    fx
}

/// A preset list that just came from the camera: the held preset stays out of it until its delete
/// is sent or undone.
pub(crate) fn hide_held(state: &mut AppState, device: &DeviceId) {
    let Some(held) = state.preset_undo.0.get(device) else {
        return;
    };
    if let Some(list) = state.presets.get_mut(device) {
        list.retain(|p| p.id != held.preset);
    }
}

/// [`Msg::PresetSaved`](crate::state::Msg::PresetSaved): a preset saved under the held number is a
/// new one, so the held delete must not remove it. Any other save keeps the held preset hidden.
pub(crate) fn saved(state: &mut AppState, device: &DeviceId, preset: &PresetId) {
    if state
        .preset_undo
        .0
        .get(device)
        .is_some_and(|h| h.preset == *preset)
    {
        state.preset_undo.0.remove(device);
    } else {
        hide_held(state, device);
    }
}

/// [`Msg::PresetUndoAnnounced`](crate::state::Msg::PresetUndoAnnounced): the Undo toast is shown,
/// so it is not raised again.
pub(crate) fn announced(state: &mut AppState, device: &DeviceId) -> Vec<Effect> {
    if let Some(held) = state.preset_undo.0.get_mut(device) {
        held.told = true;
    }
    Vec::new()
}

/// [`Msg::UndoDeletePreset`](crate::state::Msg::UndoDeletePreset): drops the held delete and puts
/// the preset back where it was in the list. Nothing was sent, so nothing else changed.
pub(crate) fn undo(state: &mut AppState, device: &DeviceId) -> Vec<Effect> {
    let Some(held) = state.preset_undo.0.remove(device) else {
        return Vec::new();
    };
    if let Some((at, preset)) = held.entry {
        let list = state.presets.entry(device.clone()).or_default();
        if !list.iter().any(|p| p.id == preset.id) {
            list.insert(at.min(list.len()), preset);
        }
    }
    Vec::new()
}

/// [`Msg::CommitPresetDelete`](crate::state::Msg::CommitPresetDelete): the Undo toast is gone, so
/// the held delete goes to the camera.
pub(crate) fn commit(state: &mut AppState, device: &DeviceId) -> Vec<Effect> {
    match state.preset_undo.0.remove(device) {
        Some(held) => vec![Effect::Ptz(
            device.clone(),
            PtzCmd::DeletePreset(held.preset),
        )],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetKey, ProviderId};

    use super::*;
    use crate::state::{Msg, update};

    fn cam() -> DeviceId {
        DeviceId::new("lan:fake-ptz")
    }

    fn preset(n: &str) -> PresetId {
        PresetId::new(n)
    }

    fn entry(n: &str) -> Preset {
        Preset {
            id: preset(n),
            name: format!("Spot {n}"),
            position: None,
        }
    }

    fn state() -> AppState {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            cam(),
            "Porch",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let mut st = AppState::new(&dir, &cfg, Layout::default());
        st.presets
            .insert(cam(), vec![entry("1"), entry("2"), entry("3")]);
        st
    }

    fn delete(st: &mut AppState, n: &str) -> Vec<Effect> {
        update(
            st,
            Msg::DeletePreset {
                device: cam(),
                preset: preset(n),
            },
        )
    }

    fn ids(st: &AppState) -> Vec<String> {
        st.presets[&cam()]
            .iter()
            .map(|p| p.id.as_str().to_owned())
            .collect()
    }

    fn sends_delete_of(fx: &[Effect], n: &str) -> bool {
        fx.iter().any(|e| {
            matches!(e, Effect::Ptz(d, PtzCmd::DeletePreset(p)) if *d == cam() && p.as_str() == n)
        })
    }

    #[test]
    fn a_confirmed_delete_hides_the_preset_and_sends_nothing_yet() {
        let mut st = state();
        let fx = delete(&mut st, "2");
        assert!(fx.is_empty(), "{fx:?}");
        assert_eq!(ids(&st), ["1", "3"]);
    }

    #[test]
    fn undo_puts_the_preset_back_in_place_and_sends_nothing() {
        let mut st = state();
        st.settings
            .preset_names
            .entry(cam().as_str().to_owned())
            .or_default()
            .insert("2".to_owned(), "Door".to_owned());
        delete(&mut st, "2");
        let fx = update(&mut st, Msg::UndoDeletePreset(cam()));
        assert!(fx.is_empty(), "{fx:?}");
        assert_eq!(ids(&st), ["1", "2", "3"]);
        assert_eq!(st.presets[&cam()][1], entry("2"), "the entry is the same");
        assert_eq!(
            st.preset_names_for(&cam())
                .and_then(|m| m.get("2"))
                .cloned(),
            Some("Door".to_owned()),
            "the name was never cleared"
        );
        assert!(update(&mut st, Msg::CommitPresetDelete(cam())).is_empty());
    }

    #[test]
    fn the_delete_goes_to_the_camera_when_the_toast_is_gone() {
        let mut st = state();
        delete(&mut st, "2");
        let fx = update(&mut st, Msg::CommitPresetDelete(cam()));
        assert!(sends_delete_of(&fx, "2"), "{fx:?}");
        assert!(update(&mut st, Msg::UndoDeletePreset(cam())).is_empty());
        assert_eq!(ids(&st), ["1", "3"], "undo after the send does nothing");
    }

    #[test]
    fn a_second_delete_sends_the_held_one_first() {
        let mut st = state();
        delete(&mut st, "1");
        let fx = delete(&mut st, "3");
        assert!(sends_delete_of(&fx, "1"), "{fx:?}");
        assert!(!sends_delete_of(&fx, "3"), "{fx:?}");
        update(&mut st, Msg::UndoDeletePreset(cam()));
        assert_eq!(ids(&st), ["2", "3"], "undo brings back only the last one");
    }

    #[test]
    fn a_delete_is_due_for_its_toast_once_under_its_name() {
        let mut st = state();
        delete(&mut st, "1");
        assert_eq!(st.preset_undo.due(&cam()), Some("Spot 1"));
        update(&mut st, Msg::PresetUndoAnnounced(cam()));
        assert_eq!(st.preset_undo.due(&cam()), None);
    }

    #[test]
    fn a_stored_name_wins_and_a_bare_preset_is_called_by_its_number() {
        let mut st = state();
        st.settings
            .preset_names
            .entry(cam().as_str().to_owned())
            .or_default()
            .insert("1".to_owned(), "Gate".to_owned());
        delete(&mut st, "1");
        assert_eq!(st.preset_undo.due(&cam()), Some("Gate"));
        update(&mut st, Msg::UndoDeletePreset(cam()));
        st.presets.insert(cam(), Vec::new());
        delete(&mut st, "7");
        assert_eq!(st.preset_undo.due(&cam()), Some("7"));
    }

    #[test]
    fn a_list_reloaded_from_the_camera_keeps_the_held_preset_out() {
        let mut st = state();
        delete(&mut st, "2");
        update(
            &mut st,
            Msg::PresetsLoaded(cam(), vec![entry("1"), entry("2"), entry("3")]),
        );
        assert_eq!(ids(&st), ["1", "3"]);
    }

    #[test]
    fn saving_a_preset_under_the_held_number_drops_the_held_delete() {
        let mut st = state();
        delete(&mut st, "2");
        update(
            &mut st,
            Msg::PresetSaved {
                device: cam(),
                preset: preset("2"),
                name: None,
                list: Some(vec![entry("1"), entry("2"), entry("3")]),
            },
        );
        assert!(update(&mut st, Msg::CommitPresetDelete(cam())).is_empty());
        assert_eq!(ids(&st), ["1", "2", "3"]);
    }

    #[test]
    fn deleting_on_one_camera_does_not_touch_another() {
        let mut st = state();
        delete(&mut st, "3");
        let other = DeviceId::new("lan:other");
        assert!(update(&mut st, Msg::UndoDeletePreset(other.clone())).is_empty());
        assert!(update(&mut st, Msg::CommitPresetDelete(other)).is_empty());
        assert!(st.preset_undo.0.contains_key(&cam()));
    }

    #[test]
    fn an_unknown_camera_holds_nothing() {
        let mut st = state();
        let fx = update(
            &mut st,
            Msg::DeletePreset {
                device: DeviceId::new("lan:other"),
                preset: preset("1"),
            },
        );
        assert!(fx.is_empty());
        assert!(st.preset_undo.0.is_empty());
    }
}
