//! The pieces of a marker on the 2D map: the round or square icon chip of a camera and the pills
//! under it (its name, its confidence, the name of a drawn blind spot). Drawing only; what each
//! one says and in which colour is decided by the caller.

use std::sync::Arc;

use eframe::egui::{self, Color32, Galley, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, text};

/// The height of a pill and the side of a chip, pixels.
pub(crate) const H: f32 = 24.0;
/// Space at each side of a pill's text, pixels.
const PAD_X: f32 = 9.0;
/// Opacity of a pill's fill, so a cone under it still shows a little.
const FILL_ALPHA: f32 = 0.92;
/// The side of the glyph inside a chip, pixels.
const GLYPH_PX: f32 = 14.0;
/// Rounding of a square chip, pixels.
const SQUARE_ROUND: u8 = 7;

/// The text of a pill, laid out once so its size is known before it is placed.
pub(crate) fn galley(painter: &egui::Painter, words: &str, colour: Color32) -> Arc<Galley> {
    painter.layout_no_wrap(words.to_owned(), theme::font(text::BODY_SM), colour)
}

/// The size of a pill holding `galley`.
pub(crate) fn size(galley: &Galley) -> Vec2 {
    Vec2::new(galley.size().x + 2.0 * PAD_X, H)
}

/// Paints a pill in `rect`: a rounded box with a 1 px `edge` and `galley` in its middle.
pub(crate) fn paint(painter: &egui::Painter, rect: Rect, galley: Arc<Galley>, edge: Color32) {
    let p = theme::palette();
    painter.rect(
        rect,
        H * 0.5,
        p.bg_app.gamma_multiply(FILL_ALPHA),
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    let at = rect.center() - galley.size() * 0.5;
    painter.galley(at, galley, p.text);
}

/// Paints a camera chip at `centre`: a rounded square for a camera inside, a circle otherwise,
/// filled with `colour` and holding a camera glyph.
pub(crate) fn chip(painter: &egui::Painter, centre: Pos2, square: bool, colour: Color32) {
    let p = theme::palette();
    let rect = Rect::from_center_size(centre, Vec2::splat(H));
    let edge = Stroke::new(1.5, p.bg_app);
    if square {
        painter.rect(rect, SQUARE_ROUND, colour, edge, StrokeKind::Outside);
    } else {
        painter.circle(centre, H * 0.5, colour, edge);
    }
    let glyph = Rect::from_center_size(centre, Vec2::splat(GLYPH_PX));
    icons::paint(painter, glyph, Icon::Camera, p.white);
}
