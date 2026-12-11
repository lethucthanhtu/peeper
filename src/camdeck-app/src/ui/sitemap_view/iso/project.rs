//! The isometric projection of the 3D view: site metres (+x east, +y north, z up) to screen
//! pixels, fitted so the whole scene shows inside the canvas.

use eframe::egui::{Pos2, Rect, Vec2};

/// cos 30°, the horizontal share of a ground axis in an isometric view.
const COS30: f32 = 0.866_025_4;
/// sin 30°, the vertical share of a ground axis.
const SIN30: f32 = 0.5;
/// Space kept free around the scene, pixels.
const MARGIN_PX: f32 = 24.0;

/// Maps site points (metres) to screen pixels in an isometric view from the south.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Iso {
    offset: Vec2,
    scale: f32,
}

impl Iso {
    /// The projection that shows every point of `points` inside `rect`, with a margin.
    pub fn fit(rect: Rect, points: impl IntoIterator<Item = [f32; 3]>) -> Self {
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for p in points {
            let v = plane(p);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if !lo.x.is_finite() || !hi.x.is_finite() {
            lo = Vec2::splat(-1.0);
            hi = Vec2::splat(1.0);
        }
        let room = (rect.size() - Vec2::splat(2.0 * MARGIN_PX)).max(Vec2::splat(1.0));
        let span = (hi - lo).max(Vec2::splat(1.0));
        let scale = (room.x / span.x).min(room.y / span.y);
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let centre = (lo + hi) * 0.5;
        Iso {
            offset: rect.center().to_vec2() - centre * scale,
            scale,
        }
    }

    /// Where site point `p` (metres, z up) is on the screen.
    pub fn at(&self, p: [f32; 3]) -> Pos2 {
        (self.offset + plane(p) * self.scale).to_pos2()
    }

    /// Where ground point `xy` (z = 0) is on the screen.
    pub fn ground(&self, xy: [f32; 2]) -> Pos2 {
        self.at([xy[0], xy[1], 0.0])
    }
}

/// How far a ground point is from the viewer: draw the larger values first.
pub fn depth(xy: [f32; 2]) -> f32 {
    xy[0] + xy[1]
}

/// The point on the unscaled picture plane, metres.
fn plane(p: [f32; 3]) -> Vec2 {
    Vec2::new((p[0] - p[1]) * COS30, -(p[0] + p[1]) * SIN30 - p[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))
    }

    #[test]
    fn the_scene_fits_inside_the_canvas() {
        let pts = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [5.0, 5.0, 4.0],
        ];
        let iso = Iso::fit(rect(), pts);
        for p in pts {
            assert!(rect().shrink(MARGIN_PX - 0.5).contains(iso.at(p)), "{p:?}");
        }
    }

    #[test]
    fn up_is_up_and_north_east_is_farther() {
        let iso = Iso::fit(rect(), [[0.0, 0.0, 0.0], [10.0, 10.0, 3.0]]);
        assert!(iso.at([0.0, 0.0, 3.0]).y < iso.ground([0.0, 0.0]).y);
        assert!(iso.ground([5.0, 5.0]).y < iso.ground([0.0, 0.0]).y);
        assert!(depth([5.0, 5.0]) > depth([0.0, 0.0]));
        assert!(iso.ground([5.0, 0.0]).x > iso.ground([0.0, 5.0]).x);
    }

    #[test]
    fn an_empty_scene_still_has_a_finite_projection() {
        let iso = Iso::fit(rect(), []);
        assert!(iso.at([0.0, 0.0, 0.0]).is_finite());
    }
}
