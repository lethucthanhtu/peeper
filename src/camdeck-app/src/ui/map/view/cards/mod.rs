//! The states of the Map screen that have no map to draw yet: a framed canvas on the left that
//! says what is going on, and a column of cards on the right. Built maps are drawn by the site
//! map view instead.

pub(super) mod camera;
pub(super) mod empty;
pub(super) mod failed;
pub(super) mod low;
pub(super) mod scanning;
pub(super) mod summary;
pub(super) mod tray;

use eframe::egui::{self, Margin, RichText, accesskit::Role};

use crate::i18n::{self, Key};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, ButtonKind, radius, space, text};

/// The width of the card column.
const PANEL_W: f32 = 320.0;
/// The card column never takes more than this share of a narrow window.
const PANEL_SHARE: f32 = 0.45;
/// The rounding of the canvas frame and of every card.
const ROUND: u8 = radius::MODAL;

/// Splits the space left into the framed canvas and the card column, and fills both.
pub(crate) fn layout(
    ui: &mut egui::Ui,
    canvas: impl FnOnce(&mut egui::Ui),
    panel: impl FnOnce(&mut egui::Ui),
) {
    let avail = ui.available_rect_before_wrap();
    let panel_w = PANEL_W.min(avail.width() * PANEL_SHARE);
    let mut canvas_rect = avail;
    canvas_rect.max.x = (avail.max.x - panel_w - space::MD).max(avail.min.x);
    let mut panel_rect = avail;
    panel_rect.min.x = avail.max.x - panel_w;
    let pal = theme::palette();
    ui.painter().rect(
        canvas_rect,
        ROUND,
        pal.bg_panel,
        egui::Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(canvas_rect.shrink(space::LG)),
        canvas,
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt(("map2d", "panel", "scroll"))
            .auto_shrink([false, false])
            .show(ui, panel);
    });
    ui.allocate_rect(avail, egui::Sense::hover());
}

/// One card of the column: radius 16, 12 px above and below, 14 px at the sides.
pub(super) fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let pal = theme::palette();
    egui::Frame::new()
        .fill(pal.bg_card)
        .stroke(egui::Stroke::new(1.0, pal.border))
        .corner_radius(ROUND)
        .inner_margin(Margin::symmetric(space::S14 as i8, space::MD as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = space::SM;
            add(ui);
        });
    ui.add_space(space::MD);
}

/// The title of a card, or the big line in the middle of the canvas.
pub(super) fn title(ui: &mut egui::Ui, words: &str) -> egui::Response {
    ui.label(
        RichText::new(words)
            .font(theme::font_semibold(text::TITLE))
            .color(theme::palette().text),
    )
}

/// A wrapped muted paragraph.
pub(super) fn note(ui: &mut egui::Ui, words: &str) -> egui::Response {
    ui.label(
        RichText::new(words)
            .font(theme::font(text::BODY_SM))
            .color(theme::palette().text_muted),
    )
}

/// A themed button named for a screen reader; greyed out and marked disabled when not `enabled`.
pub(super) fn button(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let resp = theme::add_button(ui, kind, label, enabled);
    set_a11y(ui, &resp, Role::Button, label, None);
    if !enabled {
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_disabled());
    }
    resp
}

/// Lines centred in the middle of the canvas.
pub(super) fn centred(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let h = ui.available_height();
    ui.vertical_centered(|ui| {
        ui.add_space((h / 2.0 - space::XL * 2.0).max(0.0));
        add(ui);
    });
}

/// The saved map could not be read: say so and offer nothing that would replace the file.
pub(super) fn unreadable(ui: &mut egui::Ui) {
    layout(
        ui,
        |ui| centred(ui, |ui| drop(note(ui, i18n::t(Key::SmUnreadable)))),
        |_| {},
    );
}
