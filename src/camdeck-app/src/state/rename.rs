//! Renaming a camera in place: only the display name changes, so the stream, presets and
//! quick settings stay as they are (unlike `Msg::EditCamera`, which restarts the tile).

use camdeck_core::ids::DeviceId;

use super::{AppState, Effect};

/// Renames camera `id` to `name` with surrounding whitespace trimmed. A blank or unchanged
/// name, or an unknown camera, changes nothing.
pub(super) fn rename(state: &mut AppState, id: &DeviceId, name: &str) -> Vec<Effect> {
    let name = name.trim();
    let Some(cam) = state.cameras.iter_mut().find(|c| &c.id == id) else {
        return Vec::new();
    };
    if name.is_empty() || cam.name == name {
        return Vec::new();
    }
    cam.name = name.to_owned();
    vec![Effect::SaveConfig]
}

#[cfg(test)]
mod tests {
    use super::super::tests::state_with;
    use super::super::{Msg, update};
    use super::*;

    fn rename_msg(id: &DeviceId, name: &str) -> Msg {
        Msg::RenameCamera {
            device: id.clone(),
            name: name.into(),
        }
    }

    #[test]
    fn rename_keeps_the_stream_and_presets() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        st.presets.insert(id.clone(), Vec::new());
        let fx = update(&mut st, rename_msg(&id, "  Back yard "));
        assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
        assert_eq!(st.camera(&id).map(|c| c.name.as_str()), Some("Back yard"));
        assert!(st.presets.contains_key(&id));
        assert_eq!(st.to_config().camera[0].name, "Back yard");
    }

    #[test]
    fn blank_or_unchanged_names_and_unknown_cameras_do_nothing() {
        let id = DeviceId::lan("cam-1");
        let mut st = state_with(&id);
        assert!(update(&mut st, rename_msg(&id, "   ")).is_empty());
        assert!(update(&mut st, rename_msg(&id, "Front")).is_empty());
        assert!(update(&mut st, rename_msg(&DeviceId::lan("other"), "X")).is_empty());
        assert_eq!(st.camera(&id).map(|c| c.name.as_str()), Some("Front"));
    }
}
