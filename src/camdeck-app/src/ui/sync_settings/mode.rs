//! The "Account recovery" row of a signed-in account: Easy or Strict (ADR-0077).
//!
//! It draws the cached [`ModeState`](crate::sync_flow::ModeState) and never reads the server. A
//! failed read says so with a retry; a half-done switch to Strict says so with a retry; Easy with
//! a code the server does not hold yet says so with a retry. Switching asks first, and the Easy
//! question says the other devices are signed out.

use eframe::egui;

use super::super::theme::{self, space};
use super::form::SyncForm;
use super::widgets::{confirm, describe, hint};
use crate::i18n::sync_mode as words;
use crate::state::Msg;
use crate::sync_escrow::{EscrowMode, EscrowStatus};
use crate::sync_flow::{KeyAction, ModeView, SyncFlow};

/// The mode row, its explanation, the switch and whatever is half done.
pub(super) fn mode_section(
    ui: &mut egui::Ui,
    sync: &SyncFlow,
    form: &mut SyncForm,
    msgs: &mut Vec<Msg>,
) {
    let state = &sync.mode;
    let idle = !sync.key_busy && state.switching.is_none();
    theme::settings_divider(ui);
    let current = state.mode();
    // Like the Easy line, the Strict line says what it does and what it costs.
    let strict_line = format!(
        "{} {}",
        words::mode_strict_hint(),
        words::mode_strict_cost()
    );
    let (value, line) = match (state.view, state.switching) {
        (_, Some(_)) => (words::mode_switching(), None),
        (ModeView::Known(EscrowMode::Easy), _) => {
            (words::mode_easy(), Some(words::mode_easy_hint()))
        }
        (ModeView::Known(EscrowMode::Strict), _) => {
            (words::mode_strict(), Some(strict_line.as_str()))
        }
        (ModeView::Unknown, _) => (words::mode_read_failed(), None),
        (ModeView::Unread | ModeView::Reading, _) => (words::mode_reading(), None),
    };
    theme::settings_row(ui, words::mode_title(), line, |ui| {
        // While a switch runs the row says so instead of offering another one.
        let target = match (current, state.switching) {
            (_, Some(_)) => None,
            (Some(EscrowMode::Easy), _) => Some((EscrowMode::Strict, words::mode_to_strict())),
            (Some(EscrowMode::Strict), _) => Some((EscrowMode::Easy, words::mode_to_easy())),
            (None, _) => None,
        };
        match target {
            Some((to, label)) => {
                let b = theme::add_button(ui, theme::ButtonKind::Secondary, label, idle);
                describe(ui, &b, &format!("{}. {value}", words::mode_title()));
                if b.clicked() {
                    form.ask_mode(to);
                }
            }
            None => {
                if state.view == ModeView::Unknown {
                    retry(ui, true, || msgs.push(Msg::SyncModeRetry));
                } else {
                    hint(ui, value);
                }
            }
        }
    });
    if let Some(to) = form.confirm_mode {
        let (ask, label) = match to {
            EscrowMode::Easy => (words::mode_ask_easy(), words::mode_to_easy()),
            EscrowMode::Strict => (words::mode_ask_strict(), words::mode_to_strict()),
        };
        match confirm(ui, &mut form.focus_cancel, ask, label, |_| {}) {
            Some(true) => {
                form.confirm_mode = None;
                msgs.push(Msg::SyncKeyAction(KeyAction::SetMode(to)));
            }
            Some(false) => form.confirm_mode = None,
            None => {}
        }
    }
    // What a switch or a read left undone, each with the one way forward.
    if state.half_done {
        undone(ui, words::mode_half_done(), idle, || {
            msgs.push(Msg::SyncKeyAction(KeyAction::SetMode(EscrowMode::Strict)));
        });
    } else if current == Some(EscrowMode::Easy) && state.escrow == EscrowStatus::NotStored {
        // Same question as the switch: setting Easy again signs the other devices out.
        undone(ui, words::mode_not_stored(), idle, || {
            form.ask_mode(EscrowMode::Easy);
        });
    }
}

fn undone(ui: &mut egui::Ui, words: &str, enabled: bool, send: impl FnOnce()) {
    ui.add_space(space::XS);
    theme::error_notice(ui, words);
    ui.add_space(space::XS);
    retry(ui, enabled, send);
}

fn retry(ui: &mut egui::Ui, enabled: bool, send: impl FnOnce()) {
    let b = theme::add_button(
        ui,
        theme::ButtonKind::Secondary,
        words::mode_try_again(),
        enabled,
    );
    if b.clicked() {
        send();
    }
}
