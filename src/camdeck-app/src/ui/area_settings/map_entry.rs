//! The 2D sketch map entry card at the top of Settings > Areas (ADR-0060 addendum). It is shown
//! only in developer-preview builds; see [`crate::state::preview`].

use eframe::egui::{self, RichText};

use super::row_with_actions;
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::ui::theme::{self, ButtonKind, space, text};

/// Draws the card with the map title, its hint and the "Open map" button.
pub(super) fn card(ui: &mut egui::Ui, msgs: &mut Vec<Msg>) {
    let pal = theme::palette();
    theme::settings_group(ui, |ui| {
        row_with_actions(
            ui,
            136.0,
            |ui| {
                ui.label(
                    RichText::new(i18n::t(Key::MapTitle))
                        .font(theme::font_semibold(text::BODY))
                        .color(pal.text),
                );
                ui.label(
                    RichText::new(i18n::t(Key::AreasOpenMapHint))
                        .font(theme::font(text::BODY_SM))
                        .color(pal.text_muted),
                );
            },
            |ui| {
                if theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::AreasOpenMap), true)
                    .clicked()
                {
                    msgs.push(Msg::OpenMap);
                }
            },
        );
    });
    ui.add_space(space::MD);
}
