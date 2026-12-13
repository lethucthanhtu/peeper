//! The scale bar of the flat map (ADR-0078 "Scale text"): a bar of a round length, marked "~"
//! when the scale is only Fair, and "Scale unknown" with no bar when it is Rough.

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2};

use camdeck_geo::{ConfidenceLabel, Estimate};

use super::label::{HALO_PX, paint_halo};
use crate::i18n::map::scale as say;
use crate::ui::sitemap_view::canvas::Frame;
use crate::ui::sitemap_view::words::num;
use crate::ui::theme;

/// Round bar lengths, metres.
const NICE_M: [f32; 13] = [
    0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0,
];
/// The longest bar, pixels.
const MAX_BAR_PX: f32 = 120.0;
/// Height of the end ticks, pixels.
const TICK_PX: f32 = 5.0;
/// Gap between the bar and its text, pixels.
const TEXT_GAP_PX: f32 = 3.0;

/// A scale bar to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// The length it stands for, metres.
    pub metres: f32,
    /// Its length on screen, pixels.
    pub px: f32,
    /// The scale is only Fair: the text starts with "~".
    pub approx: bool,
    /// The scale error at one sigma, percent: Good 10, Fair 30 (the top of the Fair range, so
    /// the bar never claims less than it may be off).
    pub percent: u32,
}

impl Bar {
    /// The bar for a map drawn at `px_per_m` whose scale is `level`; `None` when the scale is
    /// Rough, so no length is claimed.
    pub fn new(px_per_m: f32, level: ConfidenceLabel) -> Option<Self> {
        let (approx, percent) = match level {
            ConfidenceLabel::Rough => return None,
            ConfidenceLabel::Fair => (true, 30),
            ConfidenceLabel::Good => (false, 10),
        };
        let metres = NICE_M
            .iter()
            .copied()
            .rev()
            .find(|m| m * px_per_m <= MAX_BAR_PX)
            .unwrap_or(NICE_M[0]);
        Some(Bar {
            metres,
            px: metres * px_per_m,
            approx,
            percent,
        })
    }

    /// "5 m", or "~5 m" for a Fair scale.
    pub fn text(&self) -> String {
        let tilde = if self.approx { "~" } else { "" };
        format!("{tilde}{} m", num(self.metres))
    }
}

/// Draws the scale bar of `frame` at the bottom left of `rect` for a map whose scale is
/// `scale`, with its name and error for a screen reader and in a tooltip.
pub fn paint(ui: &mut egui::Ui, rect: Rect, frame: &Frame, scale: &Estimate<f32>) {
    let p = theme::palette();
    let font = theme::font(theme::text::CAPTION);
    let pad = theme::space::SM;
    let foot = Pos2::new(rect.left() + pad, rect.bottom() - pad);
    let painter = ui.painter_at(rect);
    let bar = Bar::new(frame.px(1.0), scale.label());
    let (text, name) = match &bar {
        Some(bar) => (bar.text(), say::bar(&bar.text(), bar.percent)),
        None => (say::unknown().to_owned(), say::unknown().to_owned()),
    };
    let galley = painter.layout_no_wrap(text, font, p.text_muted);
    let bar_px = bar.map_or(0.0, |b| b.px);
    let width = bar_px.max(galley.size().x);
    let text_at = foot
        - Vec2::new(
            0.0,
            if bar.is_some() {
                TICK_PX + TEXT_GAP_PX
            } else {
                0.0
            },
        );
    let text_rect = Align2::LEFT_BOTTOM.anchor_size(text_at, galley.size());
    let whole = Rect::from_min_max(text_rect.min, foot + Vec2::new(width, 0.0)).expand(HALO_PX);
    paint_halo(&painter, whole);
    painter.galley(text_rect.min, galley, p.text_muted);
    if bar.is_some() {
        let stroke = Stroke::new(1.0, p.text_muted);
        let end = foot + Vec2::new(bar_px, 0.0);
        painter.line_segment([foot, end], stroke);
        for x in [foot, end] {
            painter.line_segment([x, x - Vec2::new(0.0, TICK_PX)], stroke);
        }
    }
    let resp = ui.interact(whole, ui.scope_id().with("sitemap.scale"), Sense::hover());
    // Read like a plain label: AccessKit keeps a label's text in its value.
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
    resp.on_hover_text(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rough_scale_draws_no_bar() {
        assert_eq!(Bar::new(20.0, ConfidenceLabel::Rough), None);
    }

    #[test]
    fn the_bar_is_a_round_length_no_longer_than_its_limit() {
        let Some(bar) = Bar::new(20.0, ConfidenceLabel::Good) else {
            panic!("a Good scale draws a bar");
        };
        assert_eq!(bar.metres, 5.0);
        assert_eq!(bar.px, 100.0);
        assert_eq!(bar.text(), "5 m");
        assert_eq!(bar.percent, 10);
    }

    #[test]
    fn a_fair_scale_is_marked_approximate() {
        let Some(bar) = Bar::new(3.0, ConfidenceLabel::Fair) else {
            panic!("a Fair scale draws a bar");
        };
        assert_eq!(bar.metres, 20.0);
        assert_eq!(bar.text(), "~20 m");
        // Fair runs up to a 30% sigma: the bar never claims less.
        assert_eq!(bar.percent, 30);
    }

    #[test]
    fn a_close_zoom_still_draws_the_shortest_bar() {
        let Some(bar) = Bar::new(5000.0, ConfidenceLabel::Good) else {
            panic!("a Good scale draws a bar");
        };
        assert_eq!(bar.metres, 0.1);
    }
}
