//! The recovery code card: shown once, copied, and confirmed as saved.

use eframe::egui;
use secrecy::SecretString;

use super::super::icons::Icon;
use super::super::theme::{self, space};
use super::form::SyncForm;
use super::save_code::SaveResult;
use super::widgets::{code_text, describe, heading, hint, polite};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::sync_flow::RecoveryText;

/// The recovery code, shown this once. Sync waits until the user says it is saved. A code that
/// replaces an older one says the old one no longer works.
pub(super) fn recovery_card(
    ui: &mut egui::Ui,
    code: &RecoveryText,
    replaced: bool,
    form: &mut SyncForm,
    msgs: &mut Vec<Msg>,
) {
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    let title = heading(ui, i18n::t(Key::SyncRecoveryTitle));
    polite(ui, &title);
    ui.add_space(space::XS);
    hint(ui, i18n::t(Key::SyncRecoveryHint));
    if replaced {
        ui.add_space(space::XS);
        hint(ui, i18n::t(Key::SyncRecoveryReplaced));
    }
    ui.add_space(space::SM);
    code_text(ui, code.reveal(), code.reveal());
    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            Some(Icon::Copy),
            i18n::t(Key::SyncRecoveryCopy),
            true,
            true,
        )
        .clicked()
        {
            form.copy_failed = !copy_secret(code);
        }
        let save = theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            Some(Icon::Disk),
            i18n::t(Key::SyncRecoverySaveFile),
            true,
            !form.save.busy(),
        );
        describe(ui, &save, i18n::t(Key::SyncRecoverySaveFileHint));
        if save.clicked() {
            form.save.begin(ui.ctx());
        }
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Primary,
            Some(Icon::Check),
            i18n::t(Key::SyncRecoverySaved),
            true,
            true,
        )
        .clicked()
        {
            form.copy_failed = false;
            msgs.push(Msg::SyncRecoverySaved);
        }
    });
    form.save.poll(code);
    ui.add_space(space::XS);
    hint(ui, i18n::t(Key::SyncRecoverySaveFileHint));
    match form.save.result {
        SaveResult::Idle => {}
        SaveResult::Saved => {
            ui.add_space(space::XS);
            let saved = hint(ui, i18n::t(Key::SyncRecoveryFileSaved));
            polite(ui, &saved);
        }
        SaveResult::Failed => {
            ui.add_space(space::SM);
            theme::error_alert(ui, i18n::t(Key::SyncRecoveryFileFailed));
        }
    }
    if form.copy_failed {
        ui.add_space(space::SM);
        theme::error_alert(ui, i18n::t(Key::SyncRecoveryCopyFailed));
    }
    ui.add_space(space::SM);
}

/// Copies the recovery code, kept out of the clipboard history and cleared again after a while.
/// `false` when that is not possible: the code is then not copied at all, because a plain copy
/// would sit in the clipboard history and in cloud clipboard sync.
pub(super) fn copy_secret(code: &RecoveryText) -> bool {
    let secret = SecretString::from(code.reveal().to_owned());
    if crate::mcp_clipboard::put_secret(&secret) {
        crate::mcp_clipboard::clear_later(secret);
        true
    } else {
        tracing::warn!("recovery code not copied: the private clipboard is not available");
        false
    }
}
