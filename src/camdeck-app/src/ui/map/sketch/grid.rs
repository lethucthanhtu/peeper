//! The dot grid painted under the areas.

use camdeck_config::areas::{MAP_WORLD_H, MAP_WORLD_W, MapPoint};
use eframe::egui;

use super::transform::MapTransform;
use crate::ui::theme;

/// World-unit spacing for the subtle architectural dot grid.
const GRID_STEP_WORLD: f32 = 50.0;

pub(super) fn paint_grid(painter: &egui::Painter, xform: MapTransform) {
    let pal = theme::palette();
    let dot_minor = pal.border;
    let dot_major = pal.border_strong.gamma_multiply(0.35);
    let cols = (MAP_WORLD_W / GRID_STEP_WORLD) as i32;
    let rows = (MAP_WORLD_H / GRID_STEP_WORLD) as i32;
    for col in 0..=cols {
        let wx = col as f32 * GRID_STEP_WORLD;
        for row in 0..=rows {
            let wy = row as f32 * GRID_STEP_WORLD;
            let pos = xform.world_to_screen(MapPoint { x: wx, y: wy });
            let major = col % 4 == 0 && row % 4 == 0;
            painter.circle_filled(
                pos,
                if major { 1.6 } else { 1.0 },
                if major { dot_major } else { dot_minor },
            );
        }
    }
}
