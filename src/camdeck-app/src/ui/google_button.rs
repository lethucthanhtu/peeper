//! UI: the "Sign in with Google" button of the Peeper account group (ADR-0061).
//!
//! Google's own button (white or near-black, a thin border, the four-colour G), painted here
//! because no theme button may carry another brand's colours.

use eframe::egui;

use super::theme::{self, text};
use crate::i18n::{self, Key};

/// "Sign in with Google": Google's own button (white or near-black, a thin border, the four-colour
/// G), painted here because no theme button may carry another brand's colours. A button to a
/// screen reader, with the same focus ring as every other control.
pub(super) fn google_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    let label = i18n::t(Key::SyncSignInGoogle);
    let (fill, border, ink) = theme::google_button_colors(theme::current_mode());
    let font = theme::font_semibold(text::BODY);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let logo = 18.0;
    let pad = 12.0;
    let width = pad + logo + 10.0 + galley.size().x + pad;
    let height = theme::size::DIALOG_BUTTON_H.max(40.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = egui::CornerRadius::same(theme::radius::CONTROL);
        let fill = if resp.hovered() && enabled {
            fill.lerp_to_gamma(ink, 0.06)
        } else {
            fill
        };
        let fade = |c: egui::Color32| if enabled { c } else { c.gamma_multiply(0.5) };
        painter.rect(
            rect,
            radius,
            fade(fill),
            egui::Stroke::new(1.0, fade(border)),
            egui::StrokeKind::Inside,
        );
        let logo_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + pad + logo / 2.0, rect.center().y),
            egui::vec2(logo, logo),
        );
        paint_google_g(painter, logo_rect, enabled);
        let text_pos = egui::pos2(
            logo_rect.right() + 10.0,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(text_pos, galley, fade(ink));
    }
    theme::paint_focus_ring(ui, &resp, theme::radius::CONTROL);
    resp.on_hover_cursor(if enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::NotAllowed
    })
}

/// The four-colour "G", drawn as four arcs of a ring and the crossbar.
fn paint_google_g(painter: &egui::Painter, rect: egui::Rect, enabled: bool) {
    use egui::Color32;
    use std::f32::consts::PI;
    let [blue, green, yellow, red] = theme::GOOGLE_G.map(|col| {
        if enabled {
            col
        } else {
            col.gamma_multiply(0.5)
        }
    });
    let center = rect.center();
    let stroke_w = rect.width() * 0.2;
    let r = rect.width() / 2.0 - stroke_w / 2.0;
    // Angles in screen space: 0 points right, positive turns clockwise (y grows down).
    let arc = |from: f32, to: f32, color: Color32| {
        let steps = 16;
        let points: Vec<egui::Pos2> = (0..=steps)
            .map(|i| {
                let a = from + (to - from) * i as f32 / steps as f32;
                center + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect();
        painter.add(egui::Shape::line(
            points,
            egui::Stroke::new(stroke_w, color),
        ));
    };
    arc(-0.25 * PI, -0.75 * PI, red); // top
    arc(-0.75 * PI, -1.25 * PI, yellow); // left
    arc(0.75 * PI, 0.25 * PI, green); // bottom
    arc(0.25 * PI, 0.0, blue); // lower right, up to the crossbar
    painter.line_segment(
        [center, egui::pos2(rect.right() - stroke_w * 0.1, center.y)],
        egui::Stroke::new(stroke_w, blue),
    );
}
