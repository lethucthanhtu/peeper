//! What an account row offers: Connect, Disconnect and Sign out, and the inline "sign out?"
//! question (UX-08).
//!
//! Same shape as the danger confirm in the sync settings: the question in words, Cancel first in
//! Tab order and focused when it opens (so Enter is the safe answer), and a solid danger button
//! for the destructive answer.

use super::*;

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

/// Puts `words` on the control's AccessKit node, so a screen reader hears the question with it.
fn describe(ui: &egui::Ui, resp: &egui::Response, words: &str) {
    let words = words.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(words);
    });
}

/// Asks `question`; `Some(true)` is the destructive answer (`yes`), `Some(false)` is Cancel.
/// `focus_cancel` is set when the question opens and moves focus to Cancel once.
pub(super) fn danger_confirm(
    ui: &mut egui::Ui,
    focus_cancel: &mut bool,
    question: &str,
    yes: &str,
) -> Option<bool> {
    let p = theme::palette();
    let mut answer = None;
    let q = ui.add(
        egui::Label::new(
            RichText::new(question)
                .font(theme::font(theme::text::BODY_SM))
                .color(p.text),
        )
        .wrap(),
    );
    ui.ctx().accesskit_node_builder(q.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let cancel = theme::add_button(ui, ButtonKind::Secondary, i18n::t(i18n::Key::Cancel), true);
        describe(ui, &cancel, question);
        if std::mem::take(focus_cancel) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            answer = Some(false);
        }
        let ok = theme::add_button(ui, ButtonKind::DangerSolid, yes, true);
        describe(ui, &ok, question);
        if ok.clicked() {
            answer = Some(true);
        }
    });
    answer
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
        let answer = danger_confirm(
            ui,
            &mut mem.focus_cancel,
            i18n::t(i18n::Key::BridgesSignOutQuestion),
            &i18n::side_bridge_sign_out_confirm(&row.name),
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
