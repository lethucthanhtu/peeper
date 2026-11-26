//! Anchored tile menus: one fixed width, one scroll cap, one set of section parts.
//!
//! The "More" menu of a tile (and any entry added to it later) goes through [`anchored`], so
//! it has the same width on every tile, never outgrows the window, scrolls when the window is
//! short, and closes on Escape or an outside click. [`heading`] and [`segmented`] are the
//! shared building blocks of its sections.

use eframe::egui::{self, CornerRadius, RichText, Stroke};

use super::modal;
use super::theme::{self, radius, space, text};

/// Preferred content width of a tile menu, in points.
pub const WIDTH: f32 = 264.0;
/// The narrowest a tile menu is squeezed to in a very small window.
const MIN_WIDTH: f32 = 168.0;
/// Frame margin and stroke egui adds around the menu content, per side pair.
const FRAME_PAD: f32 = 18.0;

/// Content width of a tile menu in a viewport `viewport_w` points wide: [`WIDTH`], or less
/// when the window is too narrow to hold it with a small margin on both sides.
pub fn width_for(viewport_w: f32) -> f32 {
    if viewport_w <= 0.0 {
        return WIDTH;
    }
    (viewport_w - 2.0 * space::SM - FRAME_PAD).clamp(MIN_WIDTH.min(WIDTH), WIDTH)
}

/// Shows a menu popup under `anchor` and returns what `add` returned while it is open.
///
/// The content is exactly [`width_for`] wide (egui sizes a menu from its widest child, which
/// let a scroll area stretch it to the default 600 point area width), so the popup is
/// measured right on the first frame and egui can pick the side that fits the window.
pub fn anchored<R>(
    anchor: &egui::Response,
    id: egui::Id,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let viewport = anchor.ctx.content_rect();
    let width = width_for(viewport.width());
    let max_h = modal::max_popup_height(viewport.height());
    egui::Popup::menu(anchor)
        .id(id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(width);
            egui::ScrollArea::vertical()
                .id_salt(id.with("scroll"))
                .max_width(width)
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, add)
                .inner
        })
        .map(|r| r.inner)
}

/// A small muted section title.
pub fn heading(ui: &mut egui::Ui, label: &str) {
    ui.label(
        RichText::new(label)
            .size(text::CAPTION)
            .color(theme::palette().text_muted)
            .strong(),
    );
}

/// A segmented control: one button per item, all the same width and filling the row. Returns
/// the item picked this frame (never the one that is already active).
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    items: &[(T, &str)],
    active: Option<T>,
    enabled: bool,
) -> Option<T> {
    let p = theme::palette();
    let mut picked = None;
    egui::Frame::new()
        .fill(p.bg_input)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(radius::MD))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            let gap = 2.0;
            ui.spacing_mut().item_spacing.x = gap;
            let n = items.len().max(1) as f32;
            let cell = ((ui.available_width() - gap * (n - 1.0)) / n).floor().max(24.0);
            ui.horizontal(|ui| {
                for &(item, label) in items {
                    let selected = active == Some(item);
                    let (fill, fg) = if selected {
                        (p.accent_fill, p.on_accent)
                    } else {
                        (p.transparent, p.text_muted)
                    };
                    let btn = egui::Button::new(RichText::new(label).size(text::CAPTION).color(fg))
                        .fill(fill)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(radius::SM))
                        .truncate();
                    let resp = ui.add_enabled(enabled, |ui: &mut egui::Ui| {
                        ui.add_sized(egui::vec2(cell, 24.0), btn)
                    });
                    theme::paint_focus_ring(ui, &resp, radius::SM);
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, selected, label)
                    });
                    if resp.clicked() && !selected {
                        picked = Some(item);
                    }
                }
            });
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_width_shrinks_only_in_a_narrow_window() {
        assert_eq!(width_for(1920.0), WIDTH);
        assert_eq!(width_for(0.0), WIDTH);
        assert!(width_for(240.0) < WIDTH);
        assert!(width_for(240.0) + FRAME_PAD + 2.0 * space::SM <= 240.0 + 0.01);
        assert!(width_for(100.0) >= MIN_WIDTH);
    }
}
