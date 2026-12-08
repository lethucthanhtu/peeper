//! UI: the "Sharp" chip of a zoomed tile.
//!
//! While a tile is zoomed in and Sharper zoom is Auto, a quiet chip under the zoom pill says the
//! picture is being sharpened (ADR-0053). A click turns Sharper zoom off; Settings or the zoom
//! pill's right-click menu turn it back on. When the sharpening shader could not be built the chip
//! says so instead of claiming a sharper picture.

use std::sync::Arc;

use eframe::egui;

use camdeck_config::model::SharperZoom;

use super::theme::{self, color, radius, space, text};
use crate::i18n;

/// Height of the chip (the UI DNA chip height).
pub const HEIGHT: f32 = 20.0;
/// Height of the click target, centred on the chip: the 24 px minimum target (WCAG 2.5.8).
const HIT_HEIGHT: f32 = 24.0;
/// Inner padding left and right of the chip content.
const PAD: f32 = 7.0;
/// Diameter of the state dot.
const DOT: f32 = 6.0;

/// What the chip shows on a zoomed tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SharpChip {
    /// The shader sharpens the zoomed picture (and the decoder crops when it can).
    On,
    /// The shader failed; only the crop-aware decode makes the picture sharper.
    DecodeOnly,
    /// The shader failed and local detection keeps the full-frame decode: nothing sharpens.
    Unavailable,
}

impl SharpChip {
    /// The chip for a tile, or `None` when it is hidden: not zoomed past the threshold
    /// ([`super::zoom::DecodeCrop::past_threshold`]) or Sharper zoom is Off.
    /// `shader_ok` is [`crate::gl_sharp::available`]; `detecting` is local detection on the
    /// camera, which keeps the full-frame decode.
    pub fn of(
        setting: SharperZoom,
        zoomed: bool,
        shader_ok: bool,
        detecting: bool,
    ) -> Option<Self> {
        if setting != SharperZoom::Auto || !zoomed {
            return None;
        }
        Some(if shader_ok {
            SharpChip::On
        } else if detecting {
            SharpChip::Unavailable
        } else {
            SharpChip::DecodeOnly
        })
    }

    /// The chip text.
    pub fn label(self) -> &'static str {
        match self {
            SharpChip::On => i18n::t(i18n::Key::SharpChipOn),
            SharpChip::DecodeOnly => i18n::t(i18n::Key::SharpChipDecodeOnly),
            SharpChip::Unavailable => i18n::t(i18n::Key::SharpChipUnavailable),
        }
    }

    /// The tooltip: what the chip means and that a click turns Sharper zoom off.
    pub fn tip(self) -> &'static str {
        match self {
            SharpChip::On => i18n::t(i18n::Key::SharpChipOnTip),
            SharpChip::DecodeOnly => i18n::t(i18n::Key::SharpChipDecodeOnlyTip),
            SharpChip::Unavailable => i18n::t(i18n::Key::SharpChipUnavailableTip),
        }
    }

    /// Colour of the state dot: the accent while sharpening, the warning colour on a fallback.
    fn dot(self) -> egui::Color32 {
        match self {
            SharpChip::On => theme::dark().accent,
            SharpChip::DecodeOnly | SharpChip::Unavailable => color::WARNING,
        }
    }

    /// Width of the chip with its text laid out by `painter`.
    pub fn width(self, painter: &egui::Painter) -> f32 {
        Self::width_of(&self.galley(painter))
    }

    fn width_of(galley: &egui::Galley) -> f32 {
        2.0 * PAD + DOT + space::XS + galley.size().x
    }

    /// The laid-out label. The tile badges and the chip both need it on every frame of a
    /// zoomed tile, so it is kept in the context's memory and laid out again (one `String`)
    /// only when the language, the font or the display scale changed.
    fn galley(self, painter: &egui::Painter) -> Arc<egui::Galley> {
        let label = self.label();
        let font = theme::font(text::CAPTION);
        let ppp = painter.pixels_per_point();
        let id = egui::Id::unique(("camdeck.sharp_chip.galley", self));
        let ctx = painter.ctx();
        let cached = ctx.data(|d| d.get_temp::<Arc<egui::Galley>>(id));
        if let Some(g) = cached.filter(|g| {
            g.text() == label
                && g.pixels_per_point == ppp
                && g.job
                    .sections
                    .first()
                    .is_some_and(|s| s.format.font_id == font)
        }) {
            return g;
        }
        let g = painter.layout_no_wrap(label.to_owned(), font, color::TEXT);
        ctx.data_mut(|d| d.insert_temp(id, g.clone()));
        g
    }
}

/// Draws `chip` with its right edge at `right` and its top at `top`, inside `clip`; the
/// click target reaches [`HIT_HEIGHT`], half of the extra above and half below. Returns the
/// chip's response: clicked (or activated from the keyboard), and whether it has the focus.
pub fn show(
    ui: &mut egui::Ui,
    clip: egui::Rect,
    right: f32,
    top: f32,
    id: egui::Id,
    chip: SharpChip,
) -> egui::Response {
    let painter = ui.painter_at(clip);
    let label = chip.label();
    let galley = chip.galley(&painter);
    let w = SharpChip::width_of(&galley);
    let rect = egui::Rect::from_min_size(egui::pos2(right - w, top), egui::vec2(w, HEIGHT));
    let hit = rect.expand2(egui::vec2(0.0, (HIT_HEIGHT - HEIGHT) * 0.5));
    let tip = chip.tip();
    let resp = ui
        .interact(hit, id, egui::Sense::click())
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let rr = egui::CornerRadius::same(radius::PILL);
    let bg = if resp.hovered() {
        color::SCRIM
    } else {
        color::SCRIM_SOFT
    };
    painter.rect_filled(rect, rr, bg);
    if resp.has_focus() {
        painter.rect_stroke(
            rect,
            rr,
            egui::Stroke::new(2.0, theme::dark().accent),
            egui::StrokeKind::Inside,
        );
    }
    let cy = rect.center().y;
    painter.circle_filled(
        egui::pos2(rect.min.x + PAD + DOT * 0.5, cy),
        DOT * 0.5,
        chip.dot(),
    );
    let gx = rect.min.x + PAD + DOT + space::XS;
    painter.galley(
        egui::pos2(gx, cy - galley.size().y * 0.5),
        galley,
        color::TEXT,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_unless_zoomed_with_auto() {
        assert_eq!(SharpChip::of(SharperZoom::Auto, false, true, false), None);
        assert_eq!(SharpChip::of(SharperZoom::Off, true, true, false), None);
        assert_eq!(SharpChip::of(SharperZoom::Off, false, false, true), None);
        assert_eq!(
            SharpChip::of(SharperZoom::Auto, true, true, false),
            Some(SharpChip::On)
        );
        // Detection does not matter while the shader works: the shader alone sharpens.
        assert_eq!(
            SharpChip::of(SharperZoom::Auto, true, true, true),
            Some(SharpChip::On)
        );
    }

    #[test]
    fn a_failed_shader_names_the_fallback() {
        assert_eq!(
            SharpChip::of(SharperZoom::Auto, true, false, false),
            Some(SharpChip::DecodeOnly)
        );
        assert_eq!(
            SharpChip::of(SharperZoom::Auto, true, false, true),
            Some(SharpChip::Unavailable)
        );
    }

    #[test]
    fn the_label_is_laid_out_once_and_reused() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter().clone();
            let a = SharpChip::On.galley(&painter);
            let b = SharpChip::On.galley(&painter);
            assert!(Arc::ptr_eq(&a, &b));
            assert!(!Arc::ptr_eq(&a, &SharpChip::DecodeOnly.galley(&painter)));
            assert_eq!(SharpChip::On.width(&painter), SharpChip::width_of(&a));
        });
        out.textures_delta.clear();
    }

    #[test]
    fn labels_and_tips_differ_per_state() {
        let all = [SharpChip::On, SharpChip::DecodeOnly, SharpChip::Unavailable];
        for (i, a) in all.iter().enumerate() {
            assert!(!a.label().is_empty() && !a.tip().is_empty());
            for b in &all[i + 1..] {
                assert_ne!(a.label(), b.label());
                assert_ne!(a.tip(), b.tip());
            }
        }
    }
}
