//! What the last sync rounds brought to this PC: when the last one ran, edits settled by
//! themselves, records this PC could not open, and pulled cameras that wait for their password.

use eframe::egui;

use super::super::theme::{self, space};
use super::widgets::hint;
use crate::i18n::{self, sync_round};
use crate::state::AppState;
use crate::sync_flow::SyncReport;

/// When the last good round ran, and what it could not settle quietly.
pub(super) fn last_round(ui: &mut egui::Ui, report: &SyncReport) {
    if let Ok(secs) = u64::try_from(report.at)
        && secs > 0
    {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        hint(ui, &i18n::sync_last_synced(&i18n::format_relative_time(at)));
        ui.add_space(space::SM);
    }
    // Settled by itself, so a plain line, not a red box.
    if report.conflicts > 0 {
        hint(ui, &i18n::sync_conflict_notice(report.conflicts));
        ui.add_space(space::SM);
    }
    if report.unreadable > 0 {
        theme::error_notice(
            ui,
            &sync_round::unreadable_notice(report.pulled, report.unreadable),
        );
        ui.add_space(space::XS);
        hint(ui, sync_round::unreadable_hint());
        ui.add_space(space::SM);
    }
    if report.too_large > 0 {
        theme::error_notice(ui, &i18n::sync_skipped_notice(report.too_large));
        ui.add_space(space::SM);
    }
}

/// "Pulled N cameras": shown while a camera on this PC still waits for its password, so a tile
/// that does not play has a reason next to the account.
pub(super) fn pulled_cameras(ui: &mut egui::Ui, state: &AppState) {
    let n = state.sync.need_password;
    if n > 0 && state.cameras.iter().any(|c| c.needs_secret) {
        hint(ui, &sync_round::pulled_need_password(n));
        ui.add_space(space::SM);
    }
}
