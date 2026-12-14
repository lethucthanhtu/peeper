//! The strip of area chips above a built map: one chip per area, "name · N camera". A chip opens
//! the same rename bar as the area's zone on the canvas (`zone_bar`), so nothing is duplicated.

use eframe::egui::{self, CornerRadius, Sense, Stroke, accesskit::Role};

use crate::i18n::map::map2d;
use crate::sitemap::zones::Zone;
use crate::state::AppState;
use crate::ui::map::a11y::set_a11y;
use crate::ui::map::zone_bar::ZoneEdit;
use crate::ui::map::zones;
use crate::ui::sitemap_view::ViewState;
use crate::ui::theme::{self, radius, size, space, text};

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
    let galley = ui.painter().layout_no_wrap(
        label.clone(),
        theme::font(text::BODY_SM),
        if on { pal.accent } else { pal.text },
    );
    let want = galley.size() + egui::vec2(space::MD * 2.0, 0.0);
    let height = want.y.max(size::BUTTON_H_SM);
    let id = ui.make_persistent_id(("map2d", "zone", &zone.area_id));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(want.x, height), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    zones::take_refocus(ui, &resp);
    set_a11y(ui, &resp, Role::Button, &label, None);
    ui.ctx()
        .accesskit_node_builder(resp.id, |node| node.set_selected(on));
    let fill = if on || resp.hovered() {
        pal.accent_soft
    } else {
        pal.bg_card
    };
    let stroke = if on {
        Stroke::new(1.0, pal.accent)
    } else {
        Stroke::new(1.0, pal.border)
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(radius::PILL),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    let at = rect.center() - galley.size() / 2.0;
    painter.galley(at, galley, pal.text);
    theme::paint_focus_ring(ui, &resp, radius::PILL);
    resp.clicked().then_some(id)
}
