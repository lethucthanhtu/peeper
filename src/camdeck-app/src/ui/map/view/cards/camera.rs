//! The card of the open camera: its name, then one row per fact the map holds about it (where it
//! stands, inside or outside), each with how sure (Good, Fair, Low), where that came from, why,
//! and the one-tap Confirm or Change (ADR-0078 M2D-04, M2D-07). The rows are built by the site
//! map view, which also turns a tap into a message; this card only draws them.

use camdeck_geo::ConfidenceLabel;
use eframe::egui::{self, RichText, accesskit::Role};

use super::{card, note};
use crate::i18n::{self, Key};
use crate::ui::icons::{self, Icon};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, ButtonKind, radius, space, text};

/// The height of a fact's top line and of a pill.
const LINE_H: f32 = 24.0;
/// The side padding inside a pill.
const PILL_PAD: f32 = 8.0;
/// The side of the icon in a level pill.
const ICON: f32 = 12.0;

/// One fact about the camera.
pub(crate) struct Fact {
    /// What the fact is about: "Position".
    pub label: String,
    /// The fact in words, when it has one besides the badge: "Outside".
    pub value: Option<String>,
    /// How sure and where from ("Auto", "By you"); `None` when nobody can tell.
    pub badge: Option<(ConfidenceLabel, String)>,
    /// The whole row for a screen reader: "Position: Fair · Auto".
    pub a11y: String,
    /// Why it is this sure, in one sentence.
    pub why: String,
    /// The taps it offers, in reading order.
    pub actions: Vec<Action>,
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
    more: impl FnOnce(&mut egui::Ui),
) -> Option<(usize, usize)> {
    let mut tapped = None;
    card(ui, |ui| {
        let head = ui.label(
            RichText::new(name)
                .font(theme::font_semibold(text::TITLE))
                .color(theme::palette().text),
        );
        set_a11y(ui, &head, Role::Heading, name, None);
        for (f, fact) in facts.iter().enumerate() {
            if let Some(a) = fact_row(ui, fact, enabled) {
                tapped = Some((f, a));
            }
        }
        more(ui);
    });
    tapped
}

/// One fact: the label and value, the pills and the links, then why. Returns the link tapped.
fn fact_row(ui: &mut egui::Ui, fact: &Fact, enabled: bool) -> Option<usize> {
    top_line(ui, fact);
    let mut tapped = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        if let Some((level, source)) = &fact.badge {
            source_pill(ui, source);
            level_pill(ui, *level);
        }
        ui.add_space(space::XS);
        for (a, action) in fact.actions.iter().enumerate() {
            // A themed button sits in its own scope, so the row cannot wrap it: move it to the
            // next line here when it does not fit, rather than let its word break.
            if ui.available_size_before_wrap().x < link_width(ui, &action.text) {
                ui.end_row();
            }
            let resp = theme::add_button(ui, ButtonKind::Ghost, &action.text, enabled);
            set_a11y(ui, &resp, Role::Button, &action.a11y, None);
            if resp.clicked() {
                tapped = Some(a);
            }
        }
    });
    note(ui, &fact.why);
    tapped
}

/// How wide a link with `words` is.
fn link_width(ui: &egui::Ui, words: &str) -> f32 {
    let font = theme::font_semibold(text::BODY);
    let galley = ui
        .painter()
        .layout_no_wrap(words.to_owned(), font, egui::Color32::PLACEHOLDER);
    galley.size().x + ui.spacing().button_padding.x * 2.0
}

/// "Position ........ Outside", painted as one node named with the whole row.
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
    set_a11y(ui, &resp, Role::Label, &fact.a11y, None);
}

/// The outlined pill of where a fact came from ("Auto"). Drawn only; the row's name says it.
fn source_pill(ui: &mut egui::Ui, word: &str) {
    let pal = theme::palette();
    pill(
        ui,
        None,
        word,
        pal.text_muted,
        None,
        Some(pal.border_strong),
    );
}

/// The tinted pill of how sure a fact is: a tick and Good, a dash and Fair, a warning and Low.
fn level_pill(ui: &mut egui::Ui, level: ConfidenceLabel) {
    let pal = theme::palette();
    let (icon, key, colour) = match level {
        ConfidenceLabel::Good => (Icon::Check, Key::SmGood, pal.success),
        ConfidenceLabel::Fair => (Icon::Minus, Key::SmFair, pal.warning),
        ConfidenceLabel::Low => (Icon::Warning, Key::SmLow, pal.text_muted),
    };
    let fill = colour.gamma_multiply(0.15);
    pill(ui, Some(icon), i18n::t(key), colour, Some(fill), None);
}

fn pill(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    words: &str,
    colour: egui::Color32,
    fill: Option<egui::Color32>,
    rim: Option<egui::Color32>,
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
    if let Some(fill) = fill {
        paint.rect_filled(rect, radius::PILL, fill);
    }
    if let Some(rim) = rim {
        let stroke = egui::Stroke::new(1.0, rim);
        paint.rect_stroke(rect, radius::PILL, stroke, egui::StrokeKind::Inside);
    }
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
