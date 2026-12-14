//! The Map row at the top of the sidebar camera list. It is shown only in developer-preview
//! builds; see [`crate::state::preview`].

use eframe::egui::{self, Sense};

use super::GROUP_H;
use crate::i18n::{self, Key};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, radius, space, text};

/// Compact button at the top of the sidebar list that opens/toggles the Map screen
/// (ADR-0070). Shown in every preview build so users can reach the map before creating areas.
/// `focus` moves keyboard focus to it; returns whether it was clicked.
pub(super) fn show(ui: &mut egui::Ui, active: bool, focus: bool) -> bool {
    let label = i18n::t(Key::MapTitle);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), GROUP_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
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
        p.text(
            egui::pos2(icon_rect.right() + space::SM, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::font_semibold(text::BODY_SM),
            if active { pal.accent } else { pal.text },
        );
        theme::paint_focus_ring(ui, &resp, radius::MD);
    }
    if focus {
        resp.request_focus();
    }
    resp.clicked()
}
