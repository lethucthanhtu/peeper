//! The areas drawn on the built map (ADR-0070): one focusable outline per area, dotted and faint
//! until the area is picked or has the focus.
//!
//! The geometry comes from [`crate::sitemap::zones`]; this file only paints it and reports which
//! zone the owner picked. Zones are drawn under the cameras, so a camera inside a zone still
//! takes the click. The names come after the cameras, where there is room for them (the map's
//! `label` module).

use eframe::egui::epaint::{CornerRadiusF32, RoundedRect, tessellator::path};
use eframe::egui::{self, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, accesskit::Role};

use crate::i18n;
use crate::sitemap::zones::Zone;
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, radius};

/// How transparent the fill of the picked zone is, so the ground and the cones show through.
const FILL_ALPHA: f32 = 0.45;
/// Opacity of the outline of a zone that is not picked, and its dots and gaps, pixels.
const DOTTED_ALPHA: f32 = 0.6;
const DOT_PX: f32 = 2.0;
const DOT_GAP_PX: f32 = 5.0;

/// Where the zone that should take the focus back is kept until it is drawn.
fn refocus_key() -> egui::Id {
    egui::Id::unique("map.zone.refocus")
}

/// Gives the focus to the zone widget `id` when it is next drawn. Asking after the zone's own
/// `interact` matters: a pointer click elsewhere (the bar's Close button) makes `interact` drop
/// a focus asked for earlier in the frame.
pub(crate) fn focus_later(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.insert_temp(refocus_key(), id));
}

/// Gives `resp` the focus when it is the widget [`focus_later`] asked for, once. The zones and
/// the area chips above the map both open the rename bar, so either takes the focus back.
pub(crate) fn take_refocus(ui: &egui::Ui, resp: &egui::Response) {
    if ui.data(|d| d.get_temp::<egui::Id>(refocus_key())) == Some(resp.id) {
        ui.data_mut(|d| d.remove::<egui::Id>(refocus_key()));
        resp.request_focus();
    }
}

/// The box of `zone` on the screen.
pub(crate) fn outline(zone: &Zone, to_screen: impl Fn([f32; 2]) -> Pos2) -> Rect {
    Rect::from_two_pos(to_screen(zone.min), to_screen(zone.max))
}

/// The colour of the outline of a zone that is not picked.
pub(crate) fn dotted_colour() -> egui::Color32 {
    theme::palette().text_faint.gamma_multiply(DOTTED_ALPHA)
}

/// Paints the dotted outline of a zone filling `rect`.
fn dotted(painter: &egui::Painter, rect: Rect) {
    let corner = f32::from(radius::MODAL);
    // Zoomed in, a zone is many times the canvas: the sides out of sight move to just outside it.
    let seen = painter.clip_rect().expand(2.0 * corner);
    if !seen.intersects(rect) {
        return;
    }
    let shape = RoundedRect::new(rect.intersect(seen), CornerRadiusF32::same(corner));
    let mut line = Vec::new();
    path::rounded_rectangle(&mut line, shape);
    line.extend(line.first().copied());
    let stroke = Stroke::new(1.0, dotted_colour());
    painter.extend(Shape::dashed_line(&line, stroke, DOT_PX, DOT_GAP_PX));
}

/// Paints `zones` with `to_screen` (site metres to screen pixels). `selected` is the area whose
/// zone is outlined; returns the zone the owner clicked or activated, with its widget id.
pub(crate) fn draw<'z>(
    ui: &mut egui::Ui,
    zones: &'z [Zone],
    to_screen: impl Fn([f32; 2]) -> Pos2,
    selected: Option<&str>,
) -> Option<(&'z Zone, egui::Id)> {
    let pal = theme::palette();
    let mut picked = None;
    for zone in zones {
        let rect = outline(zone, &to_screen);
        let id = ui.make_persistent_id(("map.zone", &zone.area_id));
        let resp = ui.interact(rect, id, Sense::click());
        take_refocus(ui, &resp);
        set_a11y(
            ui,
            &resp,
            Role::Button,
            &i18n::map_area_a11y(&zone.name, zone.placed),
            None,
        );
        let active = selected == Some(zone.area_id.as_str()) || resp.has_focus();
        if active {
            ui.painter().rect(
                rect,
                CornerRadius::same(radius::MODAL),
                pal.accent_soft.gamma_multiply(FILL_ALPHA),
                Stroke::new(2.0, pal.accent),
                egui::StrokeKind::Inside,
            );
        } else {
            dotted(ui.painter(), rect);
        }
        theme::paint_focus_ring(ui, &resp, radius::MODAL);
        if resp.clicked() {
            picked = Some((zone, id));
        }
    }
    picked
}
