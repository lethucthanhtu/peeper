//! What sync left to do on this PC: when the last round ran, edits settled by themselves,
//! records this PC could not open, and cameras that wait for their password.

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
        theme::error_notice(ui, &sync_round::unreadable_notice(report.unreadable));
        ui.add_space(space::XS);
        hint(ui, sync_round::unreadable_hint());
        ui.add_space(space::SM);
    }
    if report.too_large > 0 {
        theme::error_notice(ui, &i18n::sync_skipped_notice(report.too_large));
        ui.add_space(space::SM);
    }
}

/// The live count of LAN cameras on this PC that wait for their password (a cloud camera signs in
/// through its account, ADR-0084). Read at render time, so it falls as passwords are typed and
/// does not depend on what one round pulled.
pub(super) fn cameras_need_password(ui: &mut egui::Ui, state: &AppState) {
    let n = state
        .cameras
        .iter()
        .filter(|c| c.needs_secret && c.provider.is_lan())
        .count();
    if n > 0 {
        hint(ui, &sync_round::need_password(n));
        ui.add_space(space::SM);
    }
}
