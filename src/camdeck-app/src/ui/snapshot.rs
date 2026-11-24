//! Owner: T22. UI: snapshot button of one tile.
//!
//! The button sends `Msg::Snapshot(id)`; the reducer picks the folder and wiring saves the
//! file and reports the path or the error as a banner (the toast).

use eframe::egui;

use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;

use super::icons::{self, Icon};
use super::theme::size;
use crate::i18n;
use crate::state::{AppState, Msg};

/// A snapshot needs a picture: only while the tile is live.
pub fn snapshot_enabled(view: Option<&TileView>) -> bool {
    view.is_some_and(|v| matches!(v.state, StateKind::Live | StateKind::Refreshing))
}

/// Snapshot button of one tile (toolbar size).
pub fn show(ui: &mut egui::Ui, state: &AppState, id: &DeviceId) -> Vec<Msg> {
    show_sized(ui, state, id, size::ICON_BUTTON)
}

/// Snapshot button with a given side, for the tile's hover bar.
pub fn show_sized(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, side: f32) -> Vec<Msg> {
    let enabled = snapshot_enabled(state.tiles.get(id));
    let tip = if enabled {
        i18n::snapshot()
    } else {
        i18n::snapshot_needs_live()
    };
    if icons::button_sized(ui, Icon::Camera, tip, enabled, false, side).clicked() {
        vec![Msg::Snapshot(id.clone())]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::caps::StreamId;

    fn view(state: StateKind) -> TileView {
        TileView {
            state,
            path: None,
            hint: None,
            stream: StreamId::Sub,
        }
    }

    #[test]
    fn snapshot_only_while_live() {
        assert!(!snapshot_enabled(None));
        assert!(snapshot_enabled(Some(&view(StateKind::Live))));
        assert!(snapshot_enabled(Some(&view(StateKind::Refreshing))));
        for s in [
            StateKind::Opening,
            StateKind::Reconnecting,
            StateKind::Paused,
            StateKind::Closed,
        ] {
            assert!(!snapshot_enabled(Some(&view(s))), "{s:?}");
        }
    }
}
