//! The strip of area chips above a built map: one chip per area, its name and a muted camera count.
//! A chip opens the same rename bar as the area's zone on the canvas (`zone_bar`), so nothing is
//! duplicated.

use eframe::egui::{self, Color32, CornerRadius, Sense, Stroke, accesskit::Role};

use crate::i18n::{self, map::map2d};
use crate::sitemap::zones::Zone;
use crate::state::AppState;
use crate::ui::map::a11y::set_a11y;
use crate::ui::map::zone_bar::ZoneEdit;
use crate::ui::map::zones;
use crate::ui::sitemap_view::ViewState;
use crate::ui::theme::{self, radius, size, space, text};

/// The gap between an area's name and its camera count.
const COUNT_GAP: f32 = 6.0;

/// Draws one chip per area of the built map. A click (or Enter / Space) picks the area.
pub(super) fn show(ui: &mut egui::Ui, state: &AppState, mem: &mut ViewState) {
    let Some(site) = state.sitemap.site.as_ref() else {
        return;
    };
    let (list, _) = crate::sitemap::zones::zones(state, site);
    if list.is_empty() {
        return;
    }
    let picked = mem.zone.as_ref().map(|z| z.area_id().to_owned());
    let mut open = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(space::SM, space::SM);
        for zone in &list {
            let on = picked.as_deref() == Some(zone.area_id.as_str());
            if let Some(id) = chip(ui, zone, on) {
                open = Some((zone, id));
            }
        }
    });
    if let Some((zone, id)) = open {
        mem.zone = Some(ZoneEdit::new(zone, id));
    }
    ui.add_space(space::SM);
}

/// One chip; returns its widget id when the owner picked it.
fn chip(ui: &mut egui::Ui, zone: &Zone, on: bool) -> Option<egui::Id> {
    let pal = theme::palette();
    let label = map2d::zone_chip(&zone.name, zone.placed);
    let ink = if on { pal.accent } else { pal.text };
    let words = |s: String, ink| {
        ui.painter()
            .layout_no_wrap(s, theme::font(text::BODY_SM), ink)
    };
    let name = words(zone.name.clone(), ink);
    let count = words(i18n::areas_camera_count(zone.placed), pal.text_muted);
    let width = name.size().x + COUNT_GAP + count.size().x + space::MD * 2.0;
    let height = name.size().y.max(size::BUTTON_H_SM);
    let id = ui.make_persistent_id(("map2d", "zone", &zone.area_id));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    zones::take_refocus(ui, &resp);
    set_a11y(ui, &resp, Role::Button, &label, None);
    ui.ctx()
        .accesskit_node_builder(resp.id, |node| node.set_selected(on));
    let fill = if on || resp.hovered() {
        pal.accent_soft
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if on {
        Stroke::new(1.0, pal.accent)
    } else {
        Stroke::new(1.0, pal.border_strong)
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(radius::PILL),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    let mut left = rect.left() + space::MD;
    for galley in [name, count] {
        let size = galley.size();
        let at = egui::pos2(left, rect.center().y - size.y / 2.0);
        // Each galley is laid out in its own colour; this one is only the fallback.
        painter.galley(at, galley, ink);
        left += size.x + COUNT_GAP;
    }
    theme::paint_focus_ring(ui, &resp, radius::PILL);
    resp.clicked().then_some(id)
}
