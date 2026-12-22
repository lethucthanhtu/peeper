//! The camera glyph on the flat map: a ring round a camera icon, a rounded square for a camera
//! inside, and two more rings (one dashed) when the camera is selected. Shape and rings carry the
//! meaning, so colour is never the only sign.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

use crate::ui::icons::{self, Icon};
use crate::ui::theme;

/// The width of the glyph, pixels.
pub const SIDE_PX: f32 = 24.0;
/// The width of the glyph with its selection rings, pixels.
pub const SELECTED_PX: f32 = 42.0;
/// Rounding of the square of a camera inside, pixels.
const SQUARE_ROUND: u8 = 6;
/// The side of the camera icon, pixels.
const ICON_PX: f32 = 14.0;
/// Radius of the dashed ring of the selected camera, and its dash and gap, pixels.
pub const DASHED_R: f32 = 17.0;
const DASH_PX: f32 = 3.0;
/// Straight pieces the dashed ring is made of.
const RING_STEPS: usize = 48;

/// The box a glyph at `centre` fills, with its rings when `selected`.
pub fn rect(centre: Pos2, selected: bool) -> Rect {
    let side = if selected { SELECTED_PX } else { SIDE_PX };
    Rect::from_center_size(centre, Vec2::splat(side))
}

/// Paints the glyph at `centre` in `colour`.
pub fn paint(painter: &Painter, centre: Pos2, square: bool, colour: Color32, selected: bool) {
    let p = theme::palette();
    let edge = Stroke::new(2.0, colour);
    if square {
        let body = rect(centre, false);
        painter.rect(body, SQUARE_ROUND, p.bg_card, edge, StrokeKind::Inside);
    } else {
        painter.circle(centre, SIDE_PX * 0.5, p.bg_card, edge);
    }
    let icon = Rect::from_center_size(centre, Vec2::splat(ICON_PX));
    icons::paint(painter, icon, Icon::Camera, colour);
    if selected {
        let dashes = Stroke::new(1.5, colour);
        painter.extend(Shape::dashed_line(
            &circle(centre, DASHED_R),
            dashes,
            DASH_PX,
            DASH_PX,
        ));
        painter.circle_stroke(centre, SELECTED_PX * 0.5, Stroke::new(2.0, p.white));
    }
}

/// A closed circle of straight pieces, for a dashed line.
fn circle(centre: Pos2, radius: f32) -> Vec<Pos2> {
    (0..=RING_STEPS)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / RING_STEPS as f32;
            centre + Vec2::angled(a) * radius
        })
        .collect()
}
