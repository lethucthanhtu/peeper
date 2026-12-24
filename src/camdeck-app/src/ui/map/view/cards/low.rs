//! The card shown first when the scale of the whole map is a rough guess: it says so in plain words
//! and names the cameras it is least sure of, with no action the app cannot take.

use eframe::egui::{self, RichText, accesskit::Role};

use super::{card, note};
use crate::i18n::map::map2d_cards as say;
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, text};

/// Draws the card with `body` under its title.
pub(crate) fn show(ui: &mut egui::Ui, body: &str) {
    card(ui, |ui| {
        let words = RichText::new(say::low_title())
            .font(theme::font_semibold(text::TITLE))
            .color(theme::palette().text);
        // Wrapped, so a narrow window does not widen the whole column.
        let head = ui.add(egui::Label::new(words).wrap());
        set_a11y(ui, &head, Role::Heading, say::low_title(), None);
        note(ui, body);
    });
}
