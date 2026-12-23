//! The card above the open camera's facts that says why "indoor or outdoor" matters, and after
//! the owner's answer what it changed.

use eframe::egui::{self, RichText, accesskit::Role};

use super::{card, note};
use crate::i18n::map::map2d_why as say;
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, text};

/// Draws the card before the owner answered: `reason` says where the present side comes from.
pub(crate) fn why(ui: &mut egui::Ui, reason: &str) {
    show(ui, say::why_title(), &[reason, say::why_line()]);
}

/// Draws the card after the owner put the camera `name` inside or outside.
pub(crate) fn changed(ui: &mut egui::Ui, name: &str, indoor: bool) {
    show(ui, say::change_title(), &[&say::change_line(name, indoor)]);
}

/// A card with a heading and one paragraph per line.
fn show(ui: &mut egui::Ui, title: &str, lines: &[&str]) {
    card(ui, |ui| {
        let words = RichText::new(title)
            .font(theme::font_semibold(text::TITLE))
            .color(theme::palette().text);
        let head = ui.add(egui::Label::new(words).wrap());
        set_a11y(ui, &head, Role::Heading, title, None);
        for line in lines {
            note(ui, line);
        }
    });
}
