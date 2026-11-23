//! Owner: T20a (entry point), then T21. egui UI: `ui::draw` and the screens.

pub mod add_camera;
pub mod bridges;
pub mod grid;
pub mod import;
pub mod ptz;
pub mod settings;
pub mod snapshot;
pub mod tile;

use eframe::egui;

use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;

use crate::state::{AppState, Msg};

/// What the UI reads from the running tiles. Implemented by the composition root.
pub trait TileSource {
    fn view(&self, id: &DeviceId) -> Option<TileView>;
    fn take_frame(&self, id: &DeviceId) -> Option<DecodedFrame>;
    fn set_visible(&self, id: &DeviceId, visible: bool);
    fn set_target(&self, id: &DeviceId, size: TileSize);
    fn capabilities(&self, id: &DeviceId) -> Option<Capabilities>;
}

const GAP: f32 = 4.0;

/// Draws one frame of the UI and returns the user's messages.
/// For now it paints the empty grid skeleton of the current page.
pub fn draw(
    ui: &mut egui::Ui,
    _frame: &mut eframe::Frame,
    state: &AppState,
    _tiles: &dyn TileSource,
) -> Vec<Msg> {
    let n = state.layout.grid.tiles();
    let cols = (n as f32).sqrt().round().max(1.0) as usize;
    let rows = n.div_ceil(cols);
    let area = ui.available_rect_before_wrap();
    let w = ((area.width() - GAP * (cols as f32 - 1.0)) / cols as f32).max(0.0);
    let h = ((area.height() - GAP * (rows as f32 - 1.0)) / rows as f32).max(0.0);
    let painter = ui.painter();
    for i in 0..n {
        let (r, c) = (i / cols, i % cols);
        let min = area.min + egui::vec2(c as f32 * (w + GAP), r as f32 * (h + GAP));
        let rect = egui::Rect::from_min_size(min, egui::vec2(w, h));
        painter.rect_filled(rect, 2.0, egui::Color32::from_gray(24));
    }
    ui.allocate_rect(area, egui::Sense::hover());
    Vec::new()
}
