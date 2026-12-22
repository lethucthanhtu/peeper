//! The pills of a marker on the 2D map (its name, its confidence, the name of a drawn
//! blind spot). Drawing only; what each one says and in which colour is decided by the caller.

use std::sync::Arc;

use eframe::egui::{self, Color32, Galley, Rect, Stroke, StrokeKind, Vec2};

use crate::ui::theme::{self, text};

/// The height of a pill, pixels.
pub(crate) const H: f32 = 24.0;
/// Space at each side of a pill's text, pixels.
const PAD_X: f32 = 9.0;
/// Opacity of a pill's fill, so a cone under it still shows a little.
const FILL_ALPHA: f32 = 0.92;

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
