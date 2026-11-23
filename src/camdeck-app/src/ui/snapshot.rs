//! Owner: T22. UI: snapshot button of one tile.
//!
//! The button sends `Msg::Snapshot(id)`; the reducer picks the folder and wiring saves the
//! file and reports the path or the error as a banner (the toast).

use eframe::egui;

use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;

use crate::state::{AppState, Msg};

/// A snapshot needs a picture: only while the tile is live.
pub fn snapshot_enabled(view: Option<&TileView>) -> bool {
    view.is_some_and(|v| matches!(v.state, StateKind::Live | StateKind::Refreshing))
}

/// Snapshot button of one tile, drawn in the tile's top-right corner.
pub fn show(ui: &mut egui::Ui, state: &AppState, id: &DeviceId) -> Vec<Msg> {
    let enabled = snapshot_enabled(state.tiles.get(id));
    let button = egui::Button::new("📷").min_size(egui::vec2(28.0, 24.0));
    let resp = ui
        .add_enabled(enabled, button)
        .on_hover_text("Chụp ảnh")
        .on_disabled_hover_text("Chỉ chụp được khi đang xem trực tiếp");
    if resp.clicked() {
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
