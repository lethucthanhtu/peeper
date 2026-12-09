//! The card of a PC that waits for another device to approve it, or for the recovery code.

use eframe::egui;

use super::super::icons::Icon;
use super::super::theme::{self, space};
use super::form::SyncForm;
use super::widgets::{code_text, describe, field, heading, hint, polite};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::sync_flow::{KeyAction, SyncFlow};

/// This PC waits for another device to approve it; or the user types the recovery code.
pub(super) fn approval_card(
    ui: &mut egui::Ui,
    sync: &SyncFlow,
    form: &mut SyncForm,
    code: Option<&str>,
    confirmed: bool,
    msgs: &mut Vec<Msg>,
) {
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    let title = heading(ui, i18n::t(Key::SyncApprovalTitle));
    polite(ui, &title);
    ui.add_space(space::XS);
    match code {
        // The code exists only once the other device has answered the request.
        Some(code) => {
            hint(ui, i18n::t(Key::SyncApprovalHint));
            ui.add_space(space::SM);
            code_text(ui, code, &i18n::sync_approval_code(code));
            ui.add_space(space::SM);
            // This PC trusts the other device only after the user compared the codes here too.
            if confirmed {
                hint(ui, i18n::t(Key::SyncCodesConfirmed));
            } else {
                hint(ui, i18n::t(Key::SyncCodesMatchHint));
                ui.add_space(space::XS);
                let matched = theme::icon_text_button(
                    ui,
                    theme::ButtonKind::Primary,
                    Some(Icon::Check),
                    i18n::t(Key::SyncCodesMatch),
                    true,
                    !sync.busy() && !sync.key_busy,
                );
                describe(
                    ui,
                    &matched,
                    &format!(
                        "{}. {}",
                        i18n::t(Key::SyncCodesMatch),
                        i18n::sync_approval_code(code)
                    ),
                );
                if matched.clicked() {
                    msgs.push(Msg::SyncKeyAction(KeyAction::ConfirmPairing));
                }
            }
        }
        None => hint(ui, i18n::t(Key::SyncApprovalWaiting)),
    }
    ui.add_space(space::SM);
    if theme::icon_text_button(
        ui,
        theme::ButtonKind::Secondary,
        Some(Icon::Refresh),
        i18n::t(Key::SyncApprovalCheck),
        true,
        !sync.busy() && !sync.key_busy,
    )
    .clicked()
    {
        msgs.push(Msg::SyncCheckApproval);
    }
    ui.add_space(space::SM);
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    heading(ui, i18n::t(Key::SyncRecoverTitle));
    ui.add_space(space::XS);
    let field = field(ui, i18n::t(Key::SyncRecoverField), &mut form.recovery);
    let enter = theme::text_edit_enter(ui, &field) && !sync.key_busy;
    let clicked = theme::icon_text_button(
        ui,
        theme::ButtonKind::Primary,
        Some(Icon::Lock),
        i18n::t(Key::SyncRecoverButton),
        true,
        !sync.key_busy && !form.recovery.trim().is_empty(),
    )
    .clicked();
    if (clicked || enter)
        && let Some(msg) = form.submit_recovery()
    {
        msgs.push(msg);
    }
    ui.add_space(space::SM);
}
