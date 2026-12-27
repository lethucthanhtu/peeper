//! The states of the Map screen that have no map to draw yet: a framed canvas on the left that
//! says what is going on, and a column of cards on the right. Built maps are drawn by the site
//! map view instead.

pub(crate) mod camera;
pub(super) mod empty;
pub(crate) mod failed;
pub(crate) mod low;
pub(crate) mod scanning;
pub(crate) mod summary;
pub(crate) mod tray;
pub(crate) mod why;

use eframe::egui::{self, Margin, RichText, accesskit::Role};

use crate::i18n::{self, Key};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, ButtonKind, radius, size, space, text};

/// The width of the card column.
const PANEL_W: f32 = 320.0;
/// The card column never takes more than this share of a narrow window.
const PANEL_SHARE: f32 = 0.45;
/// The inner padding of the card column: 16 px at the sides, 14 px above and below.
const PANEL_PAD_X: f32 = space::LG;
const PANEL_PAD_Y: f32 = space::S14;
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
    ui.painter().rect_filled(panel_rect, 0, pal.bg_panel);
    ui.painter().vline(
        panel_rect.left() + 0.5,
        panel_rect.y_range(),
        egui::Stroke::new(1.0, pal.border),
    );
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
    let inner = panel_rect.shrink2(egui::vec2(PANEL_PAD_X, PANEL_PAD_Y));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        egui::ScrollArea::vertical()
            .id_salt(("map2d", "panel", "scroll"))
            .auto_shrink([false, false])
            .show(ui, panel);
    });
    ui.allocate_rect(avail, egui::Sense::hover());
}

/// One card of the column, with no border: radius 16, 12 px above and below, 14 px at the
/// sides.
pub(crate) fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let pal = theme::palette();
    egui::Frame::new()
        .fill(pal.bg_card)
        .corner_radius(ROUND)
        .inner_margin(Margin::symmetric(space::S14 as i8, space::MD as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = space::SM;
            add(ui);
        });
    ui.add_space(space::MD);
}

/// The 14 px title of a card.
pub(super) fn title(ui: &mut egui::Ui, words: &str) -> egui::Response {
    ui.label(
        RichText::new(words)
            .font(theme::font_semibold(text::BODY))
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

/// Starts a new row when `width` no longer fits in this one. Only a wrapping row has a next row.
pub(super) fn break_row(ui: &mut egui::Ui, width: f32) {
    let started = ui.cursor().left() > ui.max_rect().left();
    if ui.layout().main_wrap() && started && ui.available_size_before_wrap().x < width {
        ui.end_row();
    }
}

/// The width of `label` in `font`, on one line.
pub(super) fn text_width(ui: &egui::Ui, label: &str, font: egui::FontId) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, egui::Color32::PLACEHOLDER);
    galley.size().x
}

/// A 32 px toolbar button: radius 10, a 1 px border and 14 px at the sides, with the focus ring.
pub(crate) fn tool_button(ui: &mut egui::Ui, kind: ButtonKind, label: &str) -> egui::Response {
    // The button is drawn in a scope, which a wrapping row cannot move: break before it.
    let words = text_width(ui, label, theme::font_semibold(text::BODY));
    break_row(ui, words + 2.0 * space::S14);
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(space::S14, 0.0);
        let btn = theme::button(kind, label).min_size(egui::vec2(0.0, size::MIN_HIT));
        let resp = theme::add_kind(ui, kind, btn, true);
        theme::paint_focus_ring(ui, &resp, radius::CONTROL);
        resp
    })
    .inner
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
