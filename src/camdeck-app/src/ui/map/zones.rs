//! The areas drawn on the built map (ADR-0070): one translucent, named, focusable zone per area.
//!
//! The geometry comes from [`crate::sitemap::zones`]; this file only paints it and reports which
//! zone the owner picked. Zones are drawn under the cameras, so a camera inside a zone still
//! takes the click.

use eframe::egui::{self, CornerRadius, Pos2, Rect, Sense, Stroke, accesskit::Role};

use crate::i18n;
use crate::sitemap::zones::Zone;
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, radius, space, text};

/// How transparent a zone's fill is, so the ground and the cones show through.
const FILL_ALPHA: f32 = 0.45;

/// Paints `zones` with `to_screen` (site metres to screen pixels). `selected` is the area whose
/// zone is outlined; returns the zone the owner clicked or activated.
pub(crate) fn draw<'z>(
    ui: &mut egui::Ui,
    zones: &'z [Zone],
    to_screen: impl Fn([f32; 2]) -> Pos2,
    selected: Option<&str>,
) -> Option<&'z Zone> {
    let pal = theme::palette();
    let mut picked = None;
    for zone in zones {
        let rect = Rect::from_two_pos(to_screen(zone.min), to_screen(zone.max));
        let id = ui.make_persistent_id(("map.zone", &zone.area_id));
        let resp = ui.interact(rect, id, Sense::click());
        set_a11y(
            ui,
            &resp,
            Role::Button,
            &i18n::map_area_a11y(&zone.name, zone.placed),
            None,
        );
        let active = selected == Some(zone.area_id.as_str()) || resp.has_focus();
        let stroke = if active {
            Stroke::new(2.0, pal.accent)
        } else {
            Stroke::new(1.0, pal.border_strong)
        };
        let cr = CornerRadius::same(radius::MODAL);
        ui.painter().rect(
            rect,
            cr,
            pal.accent_soft.gamma_multiply(FILL_ALPHA),
            stroke,
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            rect.left_top() + egui::vec2(space::SM, space::XS),
            egui::Align2::LEFT_TOP,
            &zone.name,
            theme::font_semibold(text::BODY_SM),
            pal.text,
        );
        theme::paint_focus_ring(ui, &resp, radius::MODAL);
        if resp.clicked() {
            picked = Some(zone);
        }
    }
    picked
}
