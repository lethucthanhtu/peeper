//! What an account row offers: Connect, Disconnect and Sign out, and the inline "sign out?"
//! question (UX-08).
//!
//! The question is the shared inline confirm (`ui::confirm`).

use super::*;
use crate::ui::confirm::confirm;

/// The account whose "Sign out" was pressed and whose question is on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingSignOut {
    pub(super) bridge_id: String,
    pub(super) account_id: String,
}

impl PendingSignOut {
    pub(super) fn is(&self, bridge_id: &str, account_id: &str) -> bool {
        self.bridge_id == bridge_id && self.account_id == account_id
    }
}

/// The buttons of one account, or the sign-out question when its "Sign out" was pressed.
pub(super) fn account_actions_row(
    ui: &mut egui::Ui,
    mem: &mut BridgesState,
    msgs: &mut Vec<Msg>,
    row: &Row,
    account_id: &str,
    link: AccountLink,
) {
    if mem
        .sign_out
        .as_ref()
        .is_some_and(|p| p.is(&row.id, account_id))
    {
        let answer = confirm(
            ui,
            &mut mem.focus_cancel,
            i18n::t(i18n::Key::BridgesSignOutQuestion),
            &i18n::side_bridge_sign_out_confirm(&row.name),
            |_| {},
        );
        if answer == Some(true) {
            msgs.push(Msg::BridgeAccount(
                row.id.clone(),
                account_id.to_owned(),
                AccountOp::Logout,
            ));
        }
        if answer.is_some() {
            mem.sign_out = None;
        }
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for op in account_actions(link) {
            let (kind, label) = match op {
                AccountOp::Connect => (ButtonKind::Secondary, i18n::t(i18n::Key::BridgeConnect)),
                AccountOp::Disconnect => {
                    (ButtonKind::Secondary, i18n::t(i18n::Key::BridgeDisconnect))
                }
                AccountOp::Logout => (ButtonKind::Danger, i18n::t(i18n::Key::BridgeSignOut)),
            };
            if !theme::add_button(ui, kind, label, true).clicked() {
                continue;
            }
            if op == AccountOp::Logout {
                // Signing out forgets the credentials: ask first.
                mem.sign_out = Some(PendingSignOut {
                    bridge_id: row.id.clone(),
                    account_id: account_id.to_owned(),
                });
                mem.focus_cancel = true;
            } else {
                msgs.push(Msg::BridgeAccount(
                    row.id.clone(),
                    account_id.to_owned(),
                    op,
                ));
            }
        }
    });
}
