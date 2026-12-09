//! UI: record button of one tile.
//!
//! The button sends `Msg::ToggleRecord(id)`; the reducer picks the folder and wiring starts or
//! stops the tile's recorder. Progress and the result come back as `Msg::Recording`.

use eframe::egui;

use camdeck_core::ids::DeviceId;

use super::icons::{self, Icon};
use super::snapshot::snapshot_enabled;
use super::theme::size;
use crate::i18n;
use crate::state::{AppState, Msg};

/// What the record button of a tile shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordButton {
    /// Recording: the button stops it.
    Stop,
    /// Live: the button starts recording.
    Start,
    /// Not live: nothing to record.
    Disabled,
}

pub fn record_button(state: &AppState, id: &DeviceId) -> RecordButton {
    if state.recordings.contains_key(id) {
        RecordButton::Stop
    } else if snapshot_enabled(state.tiles.get(id)) {
        RecordButton::Start
    } else {
        RecordButton::Disabled
    }
}

pub fn show(ui: &mut egui::Ui, state: &AppState, id: &DeviceId) -> Vec<Msg> {
    show_sized(ui, state, id, size::ICON_BUTTON)
}

pub fn show_sized(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, side: f32) -> Vec<Msg> {
    show_inner(ui, state, id, side, false)
}

/// Record icon button drawn on top of a dark video tile.
pub fn show_on_dark(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, side: f32) -> Vec<Msg> {
    show_inner(ui, state, id, side, true)
}

fn show_inner(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    side: f32,
    on_dark: bool,
) -> Vec<Msg> {
    let b = record_button(state, id);
    let (tip, enabled, active) = match b {
        RecordButton::Stop => (i18n::record_stop(), true, true),
        RecordButton::Start => (i18n::record(), true, false),
        RecordButton::Disabled => (i18n::record_needs_live(), false, false),
    };
    let resp = if on_dark {
        icons::button_on_dark(ui, Icon::Record, tip, enabled, active, side)
    } else {
        icons::button_sized(ui, Icon::Record, tip, enabled, active, side)
    };
    if resp.clicked() {
        vec![Msg::ToggleRecord(id.clone())]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Instant;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::StreamId;
    use camdeck_core::ids::{PresetKey, ProviderId};
    use camdeck_media::path::TileView;
    use camdeck_media::session::StateKind;

    use super::*;

    fn state(id: &DeviceId) -> AppState {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        AppState::new(&dir, &cfg, Layout::default())
    }

    fn view(state: StateKind) -> TileView {
        TileView {
            state,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Sub,
            retry: None,
        }
    }

    #[test]
    fn button_starts_only_when_live_and_always_stops() {
        let id = DeviceId::lan("a");
        let mut st = state(&id);
        assert_eq!(record_button(&st, &id), RecordButton::Disabled);
        st.tiles.insert(id.clone(), view(StateKind::Opening));
        assert_eq!(record_button(&st, &id), RecordButton::Disabled);
        st.tiles.insert(id.clone(), view(StateKind::Paused));
        assert_eq!(record_button(&st, &id), RecordButton::Disabled);
        st.tiles.insert(id.clone(), view(StateKind::Live));
        assert_eq!(record_button(&st, &id), RecordButton::Start);
        st.recordings.insert(id.clone(), Instant::now());
        assert_eq!(record_button(&st, &id), RecordButton::Stop);
        st.tiles.insert(id.clone(), view(StateKind::Paused));
        assert_eq!(record_button(&st, &id), RecordButton::Stop);
        st.tiles.insert(id.clone(), view(StateKind::Reconnecting));
        assert_eq!(record_button(&st, &id), RecordButton::Stop);
    }
}
