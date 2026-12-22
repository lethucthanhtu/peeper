//! The Map row at the top of the sidebar camera list.

use eframe::egui::{self, Sense};

use super::GROUP_H;
use crate::i18n::{self, Key};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, radius, space, text};

/// The height the line of placed cameras adds.
const PLACED_H: f32 = 16.0;

/// Compact button at the top of the sidebar list that opens/toggles the Map screen
/// (ADR-0070). Always shown, so users can reach the map before creating areas.
/// `placed` ("2/3 cameras placed") is a second, muted line, left out when there is no map.
/// `focus` moves keyboard focus to it; returns whether it was clicked.
pub(super) fn show(ui: &mut egui::Ui, active: bool, placed: Option<&str>, focus: bool) -> bool {
    let title = i18n::t(Key::MapTitle);
    let extra = placed.map_or(0.0, |_| PLACED_H);
    let height = GROUP_H + extra;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, title));
    if let Some(placed) = placed {
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_description(placed));
    }
    if ui.is_rect_visible(rect) {
        let pal = theme::palette();
        let p = ui.painter();
        let r = egui::CornerRadius::same(radius::MD);
        if active {
            p.rect_filled(rect, r, pal.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(rect, r, pal.bg_hover);
        }
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + space::MD + 6.0, rect.center().y),
            egui::vec2(14.0, 14.0),
        );
        let fg = if active {
            pal.accent
        } else if resp.hovered() {
            pal.text
        } else {
            pal.text_muted
        };
        icons::paint(p, icon_rect, Icon::Areas, fg);
        let left = icon_rect.right() + space::SM;
        // With a second line, the two are centred together.
        p.text(
            egui::pos2(left, rect.center().y - extra / 2.0),
            egui::Align2::LEFT_CENTER,
            title,
            theme::font_semibold(text::BODY_SM),
            if active { pal.accent } else { pal.text },
        );
        if let Some(placed) = placed {
            p.text(
                egui::pos2(left, rect.center().y + extra / 2.0),
                egui::Align2::LEFT_CENTER,
                placed,
                theme::font(text::CAPTION),
                pal.text_muted,
            );
        }
        theme::paint_focus_ring(ui, &resp, radius::MD);
    }
    if focus {
        resp.request_focus();
    }
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT as _, Queryable};

    use super::*;

    fn row(placed: Option<&'static str>) -> Harness<'static> {
        let ui = move |ui: &mut egui::Ui| {
            show(ui, false, placed, false);
        };
        let mut harness = Harness::builder()
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui(ui);
        harness.run();
        harness
    }

    #[test]
    fn the_row_says_how_many_cameras_are_placed() {
        let harness = row(Some("2/3 cameras placed"));
        let title = i18n::t(Key::MapTitle);
        // The count is a description: the name stays the title whatever the count is.
        let row = harness.get_by_role_and_label(Role::Button, title);
        let said = row.accesskit_node().data().description();
        assert_eq!(said, Some("2/3 cameras placed"));
        let tall = row.rect();
        assert!(tall.height() > GROUP_H, "{tall:?}");
    }

    #[test]
    fn the_row_with_no_map_is_one_line() {
        let harness = row(None);
        let title = i18n::t(Key::MapTitle);
        let rect = harness.get_by_role_and_label(Role::Button, title).rect();
        assert_eq!(rect.height(), GROUP_H);
    }
}
