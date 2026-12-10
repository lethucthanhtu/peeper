//! The footer under the canvas: the help line and the polite live status region.

use eframe::egui::{self, Align, Layout, RichText, accesskit::Live, accesskit::Role};

use super::{Map2dState, help};
use crate::ui::theme::{self, space, text};

/// Draws the help line and the live region. `drag_hint` wins over the one-frame announcement.
pub(super) fn show_footer(ui: &mut egui::Ui, mem: &Map2dState, drag_hint: String) {
    let pal = theme::palette();
    ui.add_space(space::SM);
    let live_text = if !drag_hint.is_empty() {
        drag_hint
    } else {
        mem.status_announcement.clone()
    };
    ui.horizontal(|ui| {
        help::show(ui);
        // Always mount the polite live region node from frame 1 (even when empty) so screen
        // readers observe every subsequent status update and repeated announcements.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let lbl = ui.push_id("camdeck.map2d.live_status", |ui| {
                ui.label(
                    RichText::new(&live_text)
                        .font(theme::font_semibold(text::CAPTION))
                        .color(pal.accent),
                )
            });
            ui.ctx().accesskit_node_builder(lbl.inner.id, |node| {
                node.set_role(Role::Status);
                node.set_live(Live::Polite);
                node.set_label(live_text.clone());
            });
        });
    });
}
