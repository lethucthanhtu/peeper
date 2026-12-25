//! The card of the open camera: its name, then one row per fact the map holds about it (where it
//! stands, the way it looks, how wide and how far it sees, inside or outside), each with how
//! sure (Good, Fair, Low), where that came from when the map knows, why in a tooltip, and the
//! one-tap Confirm or Change where there is one (ADR-0078 M2D-04, M2D-07). The rows are built by
//! the site map view, which also turns a tap into a message; this card only draws them.

use camdeck_geo::ConfidenceLabel;
use eframe::egui::{self, RichText, accesskit::Role};

use super::card;
use crate::ui::icons::{self, Icon};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, ButtonKind, radius, size, space, text};

/// The height of a fact's top line and of a pill.
const LINE_H: f32 = 24.0;
/// The side padding inside a pill.
const PILL_PAD: f32 = 6.0;
/// The side of the icon in a level pill.
const ICON: f32 = 12.0;

/// One fact about the camera.
pub(crate) struct Fact {
    /// What the fact is about: "Position".
    pub label: String,
    /// The fact in words, when it has one besides the badge: "Outside".
    pub value: Option<String>,
    /// How sure, and where from; `None` when nobody can tell.
    pub badge: Option<Chips>,
    /// The whole row for a screen reader: "Position: Fair · Auto".
    pub a11y: String,
    /// Why it is this sure, in one sentence: the row's tooltip and description.
    pub why: String,
    /// The taps it offers, in reading order.
    pub actions: Vec<Action>,
}

/// The chips of a fact.
pub(crate) struct Chips {
    /// Picks the icon and the colour of the "how sure" chip.
    pub level: ConfidenceLabel,
    /// What that chip reads: "Fair", or "100%" for the owner's word.
    pub sureness: String,
    /// Where the fact came from ("Auto", "Owner") when the map holds it.
    pub source: Option<String>,
}

/// One tap on a fact.
pub(crate) struct Action {
    /// The word on the link: "Confirm".
    pub text: String,
    /// The name for a screen reader, which says what it acts on: "Confirm position of Gate".
    pub a11y: String,
}

/// Draws the card of camera `name`. `more` adds controls under the facts (the area picker, the
/// known distance). Returns the (fact, action) tapped this frame; taps are off when not
/// `enabled` (a read-only map).
pub(crate) fn show(
    ui: &mut egui::Ui,
    name: &str,
    facts: &[Fact],
    enabled: bool,
    more: impl FnOnce(&mut egui::Ui, Option<(usize, usize)>),
) -> Option<(usize, usize, egui::Id)> {
    let mut tapped = None;
    let mut tapped_id = None;
    card(ui, |ui| {
        let head = ui.label(
            RichText::new(name)
                .font(theme::font_semibold(text::TITLE))
                .color(theme::palette().text),
        );
        set_a11y(ui, &head, Role::Heading, name, None);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = space::XXS;
            for (f, fact) in facts.iter().enumerate() {
                if let Some((a, id)) = fact_row(ui, fact, enabled) {
                    tapped = Some((f, a));
                    tapped_id = Some(id);
                }
            }
        });
        more(ui, tapped);
    });
    tapped
        .zip(tapped_id)
        .map(|((fact, action), id)| (fact, action, id))
}

/// One fact under a divider: the label and value, then the pills and, at the right, the links.
/// Returns the link tapped.
fn fact_row(ui: &mut egui::Ui, fact: &Fact, enabled: bool) -> Option<(usize, egui::Id)> {
    ui.separator();
    top_line(ui, fact);
    if fact.badge.is_none() && fact.actions.is_empty() {
        return None;
    }
    let mut tapped = None;
    let mut tapped_id = None;
    // The row's height is set before it starts, so the pills sit level with the taller links.
    let height = if fact.actions.is_empty() {
        LINE_H
    } else {
        size::MIN_HIT
    };
    ui.spacing_mut().interact_size.y = height;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        ui.spacing_mut().button_padding.x = space::XS;
        if let Some(chips) = &fact.badge {
            if let Some(source) = &chips.source {
                source_pill(ui, source);
            }
            level_pill(ui, chips.level, &chips.sureness);
        }
        if fact.actions.is_empty() {
            return;
        }
        // Each link has its own side padding, so no gap is needed between them.
        ui.spacing_mut().item_spacing.x = 0.0;
        let widths: Vec<f32> = fact
            .actions
            .iter()
            .map(|a| link_width(ui, &a.text))
            .collect();
        let links = widths.iter().sum::<f32>();
        if ui.available_size_before_wrap().x < links {
            ui.end_row();
        }
        ui.add_space((ui.available_size_before_wrap().x - links).max(0.0));
        for (a, (action, width)) in fact.actions.iter().zip(widths).enumerate() {
            // A themed button sits in its own scope, so the row cannot wrap it: move it to the
            // next line here when it does not fit, rather than let its word break.
            if ui.available_size_before_wrap().x < width {
                ui.end_row();
            }
            // Named by what it does, not by its place in the row: Change keeps its id, and so
            // the focus, when Confirm before it goes away.
            let id = egui::Id::unique(("map.camera-card.link", &action.a11y));
            let resp = ui
                .scope_builder(egui::UiBuilder::new().scope_id(id), |ui| {
                    link(ui, &action.text, enabled)
                })
                .inner;
            set_a11y(ui, &resp, Role::Button, &action.a11y, None);
            if resp.clicked() {
                tapped = Some(a);
                tapped_id = Some(resp.id);
            }
        }
    });
    tapped.zip(tapped_id)
}

/// A quiet accent link of the card's small text size, at least [`size::MIN_HIT`] high.
fn link(ui: &mut egui::Ui, words: &str, enabled: bool) -> egui::Response {
    let words = RichText::new(words)
        .font(theme::font_semibold(text::BODY_SM))
        .color(theme::palette().accent);
    let button = egui::Button::new(words)
        .stroke(egui::Stroke::NONE)
        .corner_radius(radius::CONTROL)
        .min_size(egui::vec2(0.0, size::MIN_HIT));
    let resp = theme::add_kind(ui, ButtonKind::Ghost, button, enabled);
    theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    resp
}

/// How wide a link with `words` is.
fn link_width(ui: &egui::Ui, words: &str) -> f32 {
    let font = theme::font_semibold(text::BODY_SM);
    let galley = ui
        .painter()
        .layout_no_wrap(words.to_owned(), font, egui::Color32::PLACEHOLDER);
    galley.size().x + ui.spacing().button_padding.x * 2.0
}

/// "Position ........ Outside", painted as one node named with the whole row; why it is this
/// sure is its description and its tooltip.
fn top_line(ui: &mut egui::Ui, fact: &Fact) {
    let pal = theme::palette();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), LINE_H),
        egui::Sense::hover(),
    );
    let paint = ui.painter();
    paint.text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        &fact.label,
        theme::font(text::BODY_SM),
        pal.text_muted,
    );
    if let Some(value) = &fact.value {
        paint.text(
            rect.right_center(),
            egui::Align2::RIGHT_CENTER,
            value,
            theme::font_semibold(text::BODY_SM),
            pal.text,
        );
    }
    set_a11y(ui, &resp, Role::Label, &fact.a11y, Some(&fact.why));
    resp.on_hover_text(&fact.why);
}

/// The outlined pill of where a fact came from ("Auto"). Drawn only; the row's name says it.
fn source_pill(ui: &mut egui::Ui, word: &str) {
    let pal = theme::palette();
    pill(ui, None, word, pal.text_muted, pal.border_strong);
}

/// The pill, outlined in its colour, of how sure a fact is: a tick for Good, a dash for Fair, a
/// warning for Low, then `word`.
fn level_pill(ui: &mut egui::Ui, level: ConfidenceLabel, word: &str) {
    let pal = theme::palette();
    let (icon, colour) = match level {
        ConfidenceLabel::Good => (Icon::Check, pal.success),
        ConfidenceLabel::Fair => (Icon::Minus, pal.warning),
        ConfidenceLabel::Low => (Icon::Warning, pal.text_muted),
    };
    pill(ui, Some(icon), word, colour, colour);
}

fn pill(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    words: &str,
    colour: egui::Color32,
    rim: egui::Color32,
) {
    let galley = ui
        .painter()
        .layout_no_wrap(words.to_owned(), theme::font(text::CAPTION), colour);
    let lead = if icon.is_some() {
        ICON + space::XS
    } else {
        0.0
    };
    let size = egui::vec2(lead + galley.size().x + PILL_PAD * 2.0, LINE_H);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let paint = ui.painter();
    let stroke = egui::Stroke::new(1.0, rim);
    paint.rect_stroke(rect, radius::PILL, stroke, egui::StrokeKind::Inside);
    let left = rect.left() + PILL_PAD;
    if let Some(icon) = icon {
        let at = egui::Rect::from_center_size(
            egui::pos2(left + ICON / 2.0, rect.center().y),
            egui::Vec2::splat(ICON),
        );
        icons::paint(paint, at, icon, colour);
    }
    let at = egui::pos2(left + lead, rect.center().y - galley.size().y / 2.0);
    paint.galley(at, galley, colour);
}
