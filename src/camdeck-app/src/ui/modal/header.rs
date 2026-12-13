//! The Hearth popup header bar: optional leading icon, semibold title, optional header actions and
//! the ghost Close button, hairline divider below. Widgets are created in reading order (title,
//! header actions, Close), so Tab and a screen reader reach the dialog's own actions before Close.

use eframe::egui::{self, Align, Layout, Pos2, Rect, RichText, Sense, Stroke};

use super::super::icons::{self, Icon};
use super::super::theme::{self, size, space, text};
use crate::i18n;

/// Side of the square Close button [`theme::close_icon_button`] draws.
const CLOSE_SIDE: f32 = 28.0;

/// Renders the header bar with no header actions. When `draggable` is `true`, dragging the
/// header moves the OS window. Returns whether Close was clicked.
pub(super) fn popup_header(
    ui: &mut egui::Ui,
    id: egui::Id,
    icon: Option<Icon>,
    title: &str,
    draggable: bool,
    resizable: bool,
) -> bool {
    popup_header_with_extra(ui, id, icon, title, draggable, resizable, |_| {})
}

/// Renders the header bar with `extra` header actions laid out right to left, left of Close.
/// Close takes a reserved slot at the right edge first and is drawn last, so it comes after the
/// actions in the focus order. Returns whether Close was clicked.
pub(super) fn popup_header_with_extra(
    ui: &mut egui::Ui,
    id: egui::Id,
    icon: Option<Icon>,
    title: &str,
    draggable: bool,
    resizable: bool,
    extra: impl FnOnce(&mut egui::Ui),
) -> bool {
    let pal = theme::palette();
    let mut closed = false;
    let bar_w = ui.available_width();
    let (bar_rect, _) =
        ui.allocate_exact_size(egui::vec2(bar_w, size::POPUP_HEADER_H), Sense::hover());
    ui.painter().hline(
        bar_rect.x_range(),
        bar_rect.bottom(),
        Stroke::new(1.0, pal.border),
    );

    let inner = Rect::from_min_max(
        Pos2::new(bar_rect.left() + space::S20, bar_rect.top()),
        Pos2::new(bar_rect.right() - space::SM, bar_rect.bottom()),
    );
    let mut right_edge_left = bar_rect.right();
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if let Some(ic) = icon {
                icons::glyph(ui, ic, 16.0, pal.text_muted);
            }
            ui.label(
                RichText::new(title)
                    .font(theme::font_semibold(text::TITLE))
                    .color(pal.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                let (close_slot, _) =
                    ui.allocate_exact_size(egui::vec2(CLOSE_SIDE, CLOSE_SIDE), Sense::hover());
                right_edge_left = close_slot.left();
                let before = ui.cursor().right();
                extra(ui);
                let after = ui.cursor().right();
                if after < before {
                    right_edge_left = after;
                }
                let close = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(close_slot), |ui| {
                        theme::close_icon_button(ui, i18n::close_dialog())
                    })
                    .inner;
                if close.clicked() {
                    closed = true;
                }
            });
        });
    });

    if draggable {
        let drag_right = right_edge_left - space::SM;
        if drag_right > bar_rect.left() {
            let drag_rect =
                Rect::from_min_max(bar_rect.min, Pos2::new(drag_right, bar_rect.bottom()));
            // Not focusable: the drag strip is no Tab stop between Close and the body.
            let resp = ui.interact(drag_rect, id.with("drag"), Sense::CLICK | Sense::DRAG);
            if resizable && resp.double_clicked() {
                let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if resp.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }
    }
    closed
}

#[cfg(test)]
mod tests;
