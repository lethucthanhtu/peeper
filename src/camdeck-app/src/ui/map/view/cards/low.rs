//! The card shown first when the whole map is a rough guess: it says so in plain words, with no
//! number and no action the app cannot take.

use eframe::egui::{self, RichText, accesskit::Role};

use super::{card, note};
use crate::i18n::map::map2d_cards as say;
use crate::ui::icons::{self, Icon};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, space, text};

/// The side of the warning icon before the title.
const ICON: f32 = 16.0;

/// Draws the card.
pub(crate) fn show(ui: &mut egui::Ui) {
    card(ui, |ui| {
        let pal = theme::palette();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            let (at, _) = ui.allocate_exact_size(egui::Vec2::splat(ICON), egui::Sense::hover());
            icons::paint(ui.painter(), at, Icon::Warning, pal.warning);
            let words = RichText::new(say::low_title())
                .font(theme::font_semibold(text::TITLE))
                .color(pal.warning);
            // Wrapped, so a narrow window does not widen the whole column.
            let head = ui.add(egui::Label::new(words).wrap());
            set_a11y(ui, &head, Role::Heading, say::low_title(), None);
        });
        note(ui, say::low_body());
    });
}
