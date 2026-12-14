//! The Easy or Strict choice on the sign-in form (ADR-0077). Nothing is picked for the user and
//! the Google button waits for a pick. The pick applies only when this sign-in makes the account;
//! an existing account keeps its mode, and the form says so.

use eframe::egui;

use super::super::theme::{self, space};
use super::form::SyncForm;
use super::widgets::hint;
use crate::i18n::sync_mode as words;
use crate::sync_escrow::EscrowMode;

/// The two radios, each with its cost, and the line about an existing account. Returns the pick.
pub(super) fn first_mode_choice(ui: &mut egui::Ui, form: &mut SyncForm) -> Option<EscrowMode> {
    ui.add(
        egui::Label::new(
            egui::RichText::new(words::mode_choose())
                .font(theme::font(theme::text::BODY))
                .color(theme::palette().text),
        )
        .wrap(),
    );
    ui.add_space(space::XS);
    for (mode, name, cost) in [
        (
            EscrowMode::Easy,
            words::mode_easy(),
            words::mode_easy_hint(),
        ),
        (
            EscrowMode::Strict,
            words::mode_strict(),
            words::mode_strict_hint(),
        ),
    ] {
        let picked = form.first_mode == Some(mode);
        if ui.radio(picked, name).clicked() {
            form.first_mode = Some(mode);
        }
        ui.indent(name, |ui| hint(ui, cost));
        ui.add_space(space::XS);
    }
    hint(ui, words::mode_existing_keeps());
    form.first_mode
}
