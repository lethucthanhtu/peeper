//! The last preset deleted on each camera, kept so the delete can be undone (audit UX-05).
//!
//! The camera's saved position is gone for good: the PTZ API can only go to or save a preset, never
//! move to an absolute position. So an undo brings back only what Peeper itself stored for the
//! preset: its name and its detection area.

use std::collections::{BTreeMap, HashMap};

use camdeck_config::model::PresetArea;
use camdeck_core::ids::{DeviceId, PresetId};

use crate::state::{AppState, Effect};

/// What Peeper stored for one deleted preset.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    preset: PresetId,
    name: Option<String>,
    area: Option<PresetArea>,
    /// The tile showed the Undo toast for this delete.
    told: bool,
}

/// The last deleted preset of each camera.
#[derive(Clone, Debug, Default)]
pub struct PresetUndo(HashMap<DeviceId, Held>);

impl PresetUndo {
    /// What to call the held preset in the Undo toast, while that toast was not shown yet: its
    /// stored name, or its number.
    pub fn due(&self, device: &DeviceId) -> Option<&str> {
        let held = self.0.get(device).filter(|h| !h.told)?;
        Some(held.name.as_deref().unwrap_or(held.preset.as_str()))
    }
}

/// [`Msg::PresetDeleted`](crate::state::Msg::PresetDeleted), before the name and area are cleared:
/// keeps them. Deleting another preset replaces the held one; a preset with nothing stored leaves
/// the held one alone, so its toast's Undo still works.
pub(crate) fn hold(state: &mut AppState, device: &DeviceId, preset: &PresetId) {
    let held = Held {
        preset: preset.clone(),
        name: stored(&state.settings.preset_names, device, preset),
        area: stored(&state.settings.preset_areas, device, preset),
        told: false,
    };
    if held.name.is_some() || held.area.is_some() {
        state.preset_undo.0.insert(device.clone(), held);
    }
}

/// What is stored for `preset` of `device` in a per-camera, per-preset map.
fn stored<V: Clone>(
    map: &BTreeMap<String, BTreeMap<String, V>>,
    device: &DeviceId,
    preset: &PresetId,
) -> Option<V> {
    map.get(device.as_str())?.get(preset.as_str()).cloned()
}

/// [`Msg::PresetUndoAnnounced`](crate::state::Msg::PresetUndoAnnounced): the Undo toast is shown,
/// so it is not raised again. The delete stays undoable.
pub(crate) fn announced(state: &mut AppState, device: &DeviceId) -> Vec<Effect> {
    if let Some(held) = state.preset_undo.0.get_mut(device) {
        held.told = true;
    }
    Vec::new()
}

/// [`Msg::UndoDeletePreset`](crate::state::Msg::UndoDeletePreset): puts back the name and area of
/// the last deleted preset. What the user stored under the same number since is kept.
pub(crate) fn undo(state: &mut AppState, device: &DeviceId) -> Vec<Effect> {
    let Some(held) = state.preset_undo.0.remove(device) else {
        return Vec::new();
    };
    let key = device.as_str().to_owned();
    let mut restored = false;
    if let Some(name) = held.name {
        let names = state.settings.preset_names.entry(key.clone()).or_default();
        restored |= !names.contains_key(held.preset.as_str());
        names.entry(held.preset.as_str().to_owned()).or_insert(name);
    }
    if let Some(area) = held.area {
        let areas = state.settings.preset_areas.entry(key).or_default();
        restored |= !areas.contains_key(held.preset.as_str());
        areas.entry(held.preset.as_str().to_owned()).or_insert(area);
    }
    if restored {
        vec![Effect::SaveConfig]
    } else {
        Vec::new()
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
        AppState::new(&dir, &cfg, Layout::default())
    }

    fn area() -> PresetArea {
        PresetArea {
            kind: "motion".to_owned(),
            rows: 2,
            cols: 2,
            cells: "0110".to_owned(),
        }
    }

    fn name_and_area(st: &mut AppState, n: &str) {
        st.settings
            .preset_names
            .entry(cam().as_str().to_owned())
            .or_default()
            .insert(n.to_owned(), "Door".to_owned());
        st.settings
            .preset_areas
            .entry(cam().as_str().to_owned())
            .or_default()
            .insert(n.to_owned(), area());
    }

    fn delete(st: &mut AppState, n: &str) -> Vec<Effect> {
        update(
            st,
            Msg::PresetDeleted {
                device: cam(),
                preset: preset(n),
                list: None,
            },
        )
    }

    fn name_of(st: &AppState, n: &str) -> Option<String> {
        st.preset_names_for(&cam()).and_then(|m| m.get(n)).cloned()
    }

    #[test]
    fn a_deleted_preset_is_gone_until_undone() {
        let mut st = state();
        name_and_area(&mut st, "3");
        delete(&mut st, "3");
        assert_eq!(name_of(&st, "3"), None);
        assert!(st.settings.preset_areas.is_empty());

        let fx = update(&mut st, Msg::UndoDeletePreset(cam()));
        assert!(fx.iter().any(|e| matches!(e, Effect::SaveConfig)), "{fx:?}");
        assert_eq!(name_of(&st, "3").as_deref(), Some("Door"));
        assert_eq!(
            st.settings.preset_areas[cam().as_str()]["3"],
            area(),
            "the area comes back too"
        );
    }

    #[test]
    fn a_delete_is_due_for_its_toast_once_under_its_name() {
        let mut st = state();
        name_and_area(&mut st, "1");
        delete(&mut st, "1");
        assert_eq!(st.preset_undo.due(&cam()), Some("Door"));
        update(&mut st, Msg::PresetUndoAnnounced(cam()));
        assert_eq!(st.preset_undo.due(&cam()), None);
        assert!(!update(&mut st, Msg::UndoDeletePreset(cam())).is_empty());
    }

    #[test]
    fn undo_works_once() {
        let mut st = state();
        name_and_area(&mut st, "3");
        delete(&mut st, "3");
        update(&mut st, Msg::UndoDeletePreset(cam()));
        assert!(update(&mut st, Msg::UndoDeletePreset(cam())).is_empty());
    }

    #[test]
    fn undo_with_nothing_deleted_does_nothing() {
        let mut st = state();
        assert!(update(&mut st, Msg::UndoDeletePreset(cam())).is_empty());
    }

    #[test]
    fn a_preset_with_nothing_stored_keeps_the_earlier_undo() {
        let mut st = state();
        name_and_area(&mut st, "3");
        delete(&mut st, "3");
        delete(&mut st, "4");
        assert!(!update(&mut st, Msg::UndoDeletePreset(cam())).is_empty());
        assert_eq!(
            name_of(&st, "3").as_deref(),
            Some("Door"),
            "the toast of 3 still undoes 3"
        );
    }

    #[test]
    fn only_the_last_delete_of_a_camera_is_kept() {
        let mut st = state();
        name_and_area(&mut st, "3");
        name_and_area(&mut st, "4");
        delete(&mut st, "3");
        delete(&mut st, "4");
        update(&mut st, Msg::UndoDeletePreset(cam()));
        assert_eq!(name_of(&st, "4").as_deref(), Some("Door"));
        assert_eq!(name_of(&st, "3"), None);
    }

    #[test]
    fn a_name_saved_since_is_not_overwritten() {
        let mut st = state();
        name_and_area(&mut st, "3");
        delete(&mut st, "3");
        st.settings
            .preset_names
            .entry(cam().as_str().to_owned())
            .or_default()
            .insert("3".to_owned(), "Gate".to_owned());
        update(&mut st, Msg::UndoDeletePreset(cam()));
        assert_eq!(name_of(&st, "3").as_deref(), Some("Gate"));
    }

    #[test]
    fn deleting_on_one_camera_does_not_touch_another() {
        let mut st = state();
        name_and_area(&mut st, "3");
        delete(&mut st, "3");
        assert!(update(&mut st, Msg::UndoDeletePreset(DeviceId::new("lan:other"))).is_empty());
        assert!(st.preset_undo.0.contains_key(&cam()));
    }
}
