//! The "Sync camera passwords and cloud sign-ins" switch of a signed-in account (ADR-0081, ADR-0083).
//!
//! The switch is a setting of this device. The warning under it shows on an Easy account only:
//! there the sync operator holds the recovery code, so it could read synced passwords. It draws the
//! cached mode and never reads the server.

use eframe::egui;

use super::super::theme::{self, space};
use super::widgets::hint;
use crate::i18n::sync_passwords as words;
use crate::state::{AppState, Msg};
use crate::sync_escrow::EscrowMode;

/// The switch and, on an Easy account, the one-line warning under it.
pub(super) fn passwords_row(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    theme::settings_divider(ui);
    let mut on = state.settings.sync_passwords;
    if theme::toggle_row(ui, words::passwords_title(), None, &mut on).changed() {
        msgs.push(Msg::SetSyncPasswords(on));
    }
    if state.sync.mode.mode() == Some(EscrowMode::Easy) {
        ui.add_space(space::XS);
        hint(ui, words::passwords_easy_warning());
        ui.add_space(space::SM);
    }
}
