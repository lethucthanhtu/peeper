//! The world-to-screen transform of the sketch canvas.

use camdeck_config::areas::{MAP_WORLD_H, MAP_WORLD_W, MapPoint, MapRect};
use eframe::egui::{Pos2, Rect, Vec2};

use crate::ui::theme::space;

/// Bidirectional aspect-preserving transform between logical world coordinates and screen pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct MapTransform {
    origin: Pos2,
    pub(super) scale: f32,
}

impl MapTransform {
    pub(super) fn fit(canvas: Rect) -> Self {
        let pad = space::MD;
        let inner = canvas.shrink(pad);
        let sx = (inner.width() / MAP_WORLD_W).max(0.1);
        let sy = (inner.height() / MAP_WORLD_H).max(0.1);
        let scale = sx.min(sy);
        let used_w = MAP_WORLD_W * scale;
        let used_h = MAP_WORLD_H * scale;
        let origin = Pos2::new(
            inner.left() + (inner.width() - used_w) * 0.5,
            inner.top() + (inner.height() - used_h) * 0.5,
        );
        MapTransform { origin, scale }
    }

    pub(super) fn world_to_screen(self, p: MapPoint) -> Pos2 {
        Pos2::new(
            self.origin.x + p.x * self.scale,
            self.origin.y + p.y * self.scale,
        )
    }

    pub(super) fn screen_to_world(self, p: Pos2) -> MapPoint {
        MapPoint {
            x: (p.x - self.origin.x) / self.scale,
            y: (p.y - self.origin.y) / self.scale,
        }
    }

    pub(super) fn rect_to_screen(self, r: MapRect) -> Rect {
        Rect::from_min_max(
            self.world_to_screen(MapPoint { x: r.x, y: r.y }),
            self.world_to_screen(MapPoint {
                x: r.right(),
                y: r.bottom(),
            }),
        )
    }

    pub(super) fn delta_to_world(self, d: Vec2) -> (f32, f32) {
        (d.x / self.scale, d.y / self.scale)
    }
}
