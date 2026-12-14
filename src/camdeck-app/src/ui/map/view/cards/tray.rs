//! The card that lists the cameras not on the map yet (ADR-0078 M2D-06), each with its reason.
//! A row wraps a long reason instead of widening the column; Enter or a click opens the camera.

use eframe::egui::{self, accesskit::Role};

use super::{card, note, title};
use crate::i18n::map::badge::{self as say, Word};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, radius, space, text};

/// The shortest a row gets, so it is easy to hit.
const ROW_MIN_H: f32 = 32.0;

/// Draws the card for `lines` ("name: reason"); nothing when there are none. Returns the index
/// of the row opened this frame.
pub(crate) fn show(ui: &mut egui::Ui, lines: &[String]) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let mut opened = None;
    card(ui, |ui| {
        title(ui, say::t(Word::Tray));
        for (i, line) in lines.iter().enumerate() {
            if row(ui, i, line) {
                opened = Some(i);
            }
        }
        note(ui, say::t(Word::TrayHint));
    });
    opened
}

/// One focusable row with a wrapped line, painted so a screen reader hears it once. Returns
/// whether it was opened.
fn row(ui: &mut egui::Ui, i: usize, line: &str) -> bool {
    let pal = theme::palette();
    let pad = egui::vec2(space::S10, space::S6);
    let width = ui.available_width();
    let galley = ui.painter().layout(
        line.to_owned(),
        theme::font(text::BODY_SM),
        pal.text,
        (width - pad.x * 2.0).max(1.0),
    );
    let height = (galley.size().y + pad.y * 2.0).max(ROW_MIN_H);
    let id = ui.scope_id().with(("map2d", "tray", i));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let resp = ui.interact(rect, id, egui::Sense::click());
    set_a11y(ui, &resp, Role::Button, line, Some(say::t(Word::TrayHint)));
    let fill = if resp.hovered() {
        pal.bg_hover
    } else {
        pal.bg_raised
    };
    let paint = ui.painter();
    paint.rect_filled(rect, radius::CONTROL, fill);
    if resp.has_focus() {
        let ring = egui::Stroke::new(2.0, pal.accent);
        paint.rect_stroke(rect, radius::CONTROL, ring, egui::StrokeKind::Inside);
    }
    let top = rect.left_center() + egui::vec2(pad.x, -galley.size().y / 2.0);
    paint.galley(top, galley, pal.text);
    resp.on_hover_text(say::t(Word::TrayHint)).clicked()
}
