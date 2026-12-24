//! No map yet and nothing running. There is no build button: the build starts by itself as soon
//! as a camera is live (ADR-0078 §3), so the cards only say how the map is made.

use eframe::egui::{self, Align, Layout, Rect, RichText, Stroke, StrokeKind, UiBuilder, pos2};

use super::{card, layout, note, title};
use crate::i18n::map::{map2d, map2d_canvas};
use crate::i18n::{self, Key};
use crate::state::AppState;
use crate::ui::icons::{self, Icon};
use crate::ui::map::view::frame::{self, Entry, Swatch};
use crate::ui::theme::{self, space, text};

/// The side of the map icon above the headline.
const ICON: f32 = 32.0;
/// The empty text wraps at this width.
const TEXT_W: f32 = 420.0;
/// The middle of the group sits this far down the canvas.
const CENTRE: f32 = 0.44;
/// The side of the tick before a line of the card.
const TICK: f32 = 14.0;

/// Draws the empty canvas and the "How the map is built" card.
pub(in crate::ui::map::view) fn show(ui: &mut egui::Ui, state: &AppState) {
    let has_cameras = !state.canonical_cameras().is_empty();
    layout(ui, canvas, |ui| {
        card(ui, |ui| {
            title(ui, map2d::how_title());
            check(ui, map2d::how_auto());
            check(ui, map2d::how_local());
            if has_cameras {
                note(ui, i18n::t(Key::SmEmptyHint));
            } else {
                note(ui, i18n::t(Key::SmNoCameras));
            }
        });
    });
}

/// A ticked line of the card.
fn check(ui: &mut egui::Ui, words: &str) {
    ui.horizontal(|ui| {
        icons::glyph(ui, Icon::Check, TICK, theme::palette().text);
        note(ui, words);
    });
}

/// The empty plan with its edge, and the legend, the caption and the word about the scale under
/// it. Nothing is measured yet, so there is no scale bar.
fn canvas(ui: &mut egui::Ui) {
    let pal = theme::palette();
    let entries = [Entry {
        swatch: Swatch::Cone(pal.accent),
        words: map2d_canvas::field_of_view(),
    }];
    let (plan, foot) = frame::split(ui, ui.max_rect(), &entries);
    frame::ground(ui.painter(), plan, plan.min);
    ui.painter().rect_stroke(
        plan,
        frame::GROUND_ROUND,
        Stroke::new(1.0, pal.border_strong),
        StrokeKind::Inside,
    );
    ui.scope_builder(UiBuilder::new().max_rect(plan), invitation);
    frame::legend(ui, foot, &entries);
    let line = Rect::from_min_size(foot.min, egui::vec2(foot.width(), frame::ROW_H));
    let right = Layout::right_to_left(Align::Center);
    ui.scope_builder(UiBuilder::new().max_rect(line).layout(right), |ui| {
        ui.label(
            RichText::new(map2d_canvas::scale_hidden())
                .font(theme::font(text::CAPTION))
                .color(pal.text_muted),
        );
    });
}

/// The map icon, the 20 px headline and the text under it, centred a little above the middle.
fn invitation(ui: &mut egui::Ui) {
    let pal = theme::palette();
    let width = TEXT_W.min(ui.available_width());
    let headline = RichText::new(map2d::empty_title())
        .font(theme::font_semibold(text::HEADING))
        .color(pal.text);
    let body = RichText::new(map2d::empty_body())
        .font(theme::font(text::BODY_SM))
        .color(pal.text_muted);
    let measure = |words: &RichText, font| {
        ui.painter()
            .layout(words.text().to_owned(), font, pal.text, width)
            .size()
            .y
    };
    let group = ICON
        + measure(&headline, theme::font_semibold(text::HEADING))
        + measure(&body, theme::font(text::BODY_SM))
        + 2.0 * space::MD;
    let top = (ui.available_height() * CENTRE - group / 2.0).max(0.0);
    ui.vertical_centered(|ui| {
        ui.add_space(top);
        ui.allocate_ui_with_layout(
            egui::vec2(width, group),
            Layout::top_down(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.y = space::MD;
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(ICON, ICON), egui::Sense::hover());
                map_icon(
                    ui.painter(),
                    rect,
                    Stroke::new(ICON / 16.0 * 1.5, pal.accent),
                );
                ui.add(egui::Label::new(headline).wrap());
                ui.add(egui::Label::new(body).wrap());
            },
        );
    });
}

/// A folded map on the 16-unit grid of the mockup icon, scaled into `rect`.
fn map_icon(painter: &egui::Painter, rect: egui::Rect, stroke: Stroke) {
    let s = rect.width() / 16.0;
    let at = |x: f32, y: f32| pos2(rect.left() + x * s, rect.top() + y * s);
    let outline = [
        (2.0, 4.0),
        (6.0, 2.5),
        (10.0, 4.0),
        (14.0, 2.5),
        (14.0, 12.0),
        (10.0, 13.5),
        (6.0, 12.0),
        (2.0, 13.5),
    ];
    painter.add(egui::Shape::closed_line(
        outline.iter().map(|&(x, y)| at(x, y)).collect(),
        stroke,
    ));
    painter.line_segment([at(6.0, 2.5), at(6.0, 12.0)], stroke);
    painter.line_segment([at(10.0, 4.0), at(10.0, 13.5)], stroke);
}

#[cfg(test)]
mod tests;
