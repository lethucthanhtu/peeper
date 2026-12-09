//! The close button of a toast (UX-31).
//!
//! The icon is drawn in a `size::TOAST_CLOSE` square so the toast stays compact, but the
//! part of the toast that reacts to the pointer is `size::MIN_HIT` wide and tall. The extra
//! reach is taken from the toast's own padding, so it never covers a neighbouring control.

use eframe::egui::{self, Sense, Stroke};

use super::icons::{self, Icon};
use super::theme::{self, radius, size};
use crate::i18n;

/// How far the hit area reaches past the drawn square on every side.
fn reach() -> f32 {
    ((size::MIN_HIT - size::TOAST_CLOSE) / 2.0).max(0.0)
}

/// Draws the close button at the cursor and returns its response.
///
/// It takes `size::TOAST_CLOSE` of room in the layout. `salt` tells the buttons of different
/// toasts apart.
pub fn button(ui: &mut egui::Ui, salt: u64) -> egui::Response {
    let p = theme::palette();
    let (drawn, _) = ui.allocate_exact_size(
        egui::vec2(size::TOAST_CLOSE, size::TOAST_CLOSE),
        Sense::hover(),
    );
    let id = ui.scope_id().with(("camdeck.toast.close", salt));
    let resp = ui
        .interact(drawn.expand(reach()), id, Sense::click())
        .on_hover_text(i18n::dismiss());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::dismiss()));
    if ui.is_rect_visible(drawn) {
        let bg = if resp.is_pointer_button_down_on() {
            p.border_strong
        } else if resp.hovered() {
            p.bg_hover
        } else {
            p.transparent
        };
        let corner = egui::CornerRadius::same(radius::MD);
        ui.painter().rect_filled(drawn, corner, bg);
        if resp.has_focus() {
            ui.painter().rect_stroke(
                drawn,
                corner,
                Stroke::new(2.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if resp.hovered() { p.text } else { p.text_muted };
        icons::paint(
            ui.painter(),
            drawn.shrink(size::TOAST_CLOSE * 0.24),
            Icon::Close,
            fg,
        );
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hit_area_is_the_minimum_and_the_drawn_square_is_smaller() {
        const { assert!(size::TOAST_CLOSE < size::MIN_HIT) };
        assert_eq!(size::TOAST_CLOSE + 2.0 * reach(), size::MIN_HIT);
    }

    #[test]
    fn a_click_just_outside_the_drawn_square_still_hits_the_button() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(theme::ThemeMode::Dark);
        let origin = egui::pos2(50.0, 50.0);
        // Inside the 32 px area, outside the 24 px square.
        let at = origin + egui::vec2(-2.0, size::TOAST_CLOSE / 2.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 200.0));
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut clicked = false;
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
        ] {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..egui::RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let rect = egui::Rect::from_min_size(origin, egui::Vec2::splat(size::TOAST_CLOSE));
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    clicked |= button(ui, 1).clicked();
                });
            });
            out.textures_delta.clear();
        }
        assert!(clicked, "the click in the extra reach closes the toast");
    }
}
