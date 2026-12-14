//! AccessKit-level tests of the "Account recovery" row (ADR-0077): what each cached state shows
//! and which message each button sends.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::kittest_tests::{keys_state, open};
use crate::i18n::{self, Key, sync_mode as words};
use crate::sync_escrow::{EscrowMode, EscrowStatus};
use crate::sync_flow::{DeviceNotice, KeyOutcome, KeyView, ModeState, ModeView, RecoveryText};

fn ready_with(mode: ModeState) -> impl FnOnce(&mut crate::state::AppState) {
    move |s| {
        keys_state(s, KeyOutcome::Ready);
        s.sync.key_view = Some(KeyView {
            devices: Vec::new(),
            pending: Vec::new(),
        });
        s.sync.mode = mode;
    }
}

#[test]
fn easy_shows_its_line_and_offers_strict_after_asking() {
    let mut h = open(ready_with(ModeState::known(
        EscrowMode::Easy,
        EscrowStatus::Stored,
    )));
    let _ = h.get_by_label(words::mode_easy_hint());
    h.get_by_role_and_label(Role::Button, words::mode_to_strict())
        .click();
    h.run();
    assert!(
        h.state().sent.is_empty(),
        "the click alone switches nothing"
    );
    let _ = h.get_by_label(words::mode_ask_strict());
}

#[test]
fn strict_to_easy_asks_and_says_the_other_devices_are_signed_out() {
    let mut h = open(ready_with(ModeState::known(
        EscrowMode::Strict,
        EscrowStatus::NotUsed,
    )));
    // The row says what Strict does and what it costs.
    let line = format!(
        "{} {}",
        words::mode_strict_hint(),
        words::mode_strict_cost()
    );
    let _ = h.get_by_label(&line);
    h.get_by_role_and_label(Role::Button, words::mode_to_easy())
        .click();
    h.run();
    assert!(h.state().sent.is_empty());
    let ask = words::mode_ask_easy();
    assert!(ask.contains("signs out your other devices"));
    let _ = h.get_by_label(ask);
    // The question has its own confirm button, after the one in the row.
    let all = h.get_all_by_role_and_label(Role::Button, words::mode_to_easy());
    all.last().expect("the question's button").click();
    h.run();
    assert_eq!(h.state().sent.len(), 1);
    assert!(
        h.state().sent[0].contains("SetMode(Easy)"),
        "{:?}",
        h.state().sent
    );
}

#[test]
fn cancelling_the_mode_question_sends_nothing() {
    let mut h = open(ready_with(ModeState::known(
        EscrowMode::Strict,
        EscrowStatus::NotUsed,
    )));
    h.get_by_role_and_label(Role::Button, words::mode_to_easy())
        .click();
    h.run();
    h.get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click();
    h.run();
    assert!(h.state().sent.is_empty());
    assert!(h.query_by_label(words::mode_ask_easy()).is_none());
}

#[test]
fn a_half_done_switch_says_so_and_retries_the_switch_to_strict() {
    let mut mode = ModeState::known(EscrowMode::Easy, EscrowStatus::Stored);
    mode.half_done = true;
    let mut h = open(ready_with(mode));
    let _ = h.get_by_label(words::mode_half_done());
    h.get_by_role_and_label(Role::Button, words::mode_try_again())
        .click();
    h.run();
    assert_eq!(h.state().sent.len(), 1);
    assert!(
        h.state().sent[0].contains("SetMode(Strict)"),
        "{:?}",
        h.state().sent
    );
}

#[test]
fn easy_with_an_unstored_code_says_so_and_retries_easy_after_asking() {
    let mut h = open(ready_with(ModeState::known(
        EscrowMode::Easy,
        EscrowStatus::NotStored,
    )));
    let _ = h.get_by_label(words::mode_not_stored());
    h.get_by_role_and_label(Role::Button, words::mode_try_again())
        .click();
    h.run();
    assert!(
        h.state().sent.is_empty(),
        "it signs out other devices, so it asks first"
    );
    let _ = h.get_by_label(words::mode_ask_easy());
    let all = h.get_all_by_role_and_label(Role::Button, words::mode_to_easy());
    all.last().expect("the question's button").click();
    h.run();
    assert_eq!(h.state().sent.len(), 1);
    assert!(
        h.state().sent[0].contains("SetMode(Easy)"),
        "{:?}",
        h.state().sent
    );
}

#[test]
fn a_failed_read_shows_unknown_with_a_retry_and_offers_no_switch() {
    let mode = ModeState {
        view: ModeView::Unknown,
        ..ModeState::default()
    };
    let mut h = open(ready_with(mode));
    let _ = h.get_by_label(words::mode_title());
    assert!(
        h.query_by_role_and_label(Role::Button, words::mode_to_easy())
            .is_none()
    );
    assert!(
        h.query_by_role_and_label(Role::Button, words::mode_to_strict())
            .is_none(),
        "an unknown mode does not flip the UI to either side"
    );
    h.get_by_role_and_label(Role::Button, words::mode_try_again())
        .click();
    h.run();
    assert_eq!(h.state().sent.len(), 1);
    assert!(
        h.state().sent[0].contains("SyncModeRetry"),
        "{:?}",
        h.state().sent
    );
}

#[test]
fn a_running_switch_disables_the_button_and_says_so() {
    let mut mode = ModeState::known(EscrowMode::Strict, EscrowStatus::NotUsed);
    mode.switching = Some(EscrowMode::Easy);
    let h = open(ready_with(mode));
    let _ = h.get_by_label(words::mode_switching());
    assert!(
        h.query_by_role_and_label(Role::Button, words::mode_to_easy())
            .is_none(),
        "no second switch while one runs"
    );
}

#[test]
fn an_easy_first_setup_shows_no_recovery_card() {
    let h = open(|s| {
        keys_state(s, KeyOutcome::Escrowed);
        s.sync.key_view = Some(KeyView {
            devices: Vec::new(),
            pending: Vec::new(),
        });
    });
    assert!(
        h.query_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverySaved))
            .is_none(),
        "Easy skips \"I saved my recovery code\""
    );
    let _ = h.get_by_label(words::mode_easy_hint());
}

#[test]
fn a_strict_first_setup_still_asks_to_save_the_code() {
    let h = open(|s| {
        keys_state(
            s,
            KeyOutcome::NewRecovery(RecoveryText::new("ABCD-EFGH".into())),
        )
    });
    let _ = h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverySaved));
}

#[test]
fn a_new_device_that_signed_in_is_a_row_with_its_name() {
    let h = open(|s| {
        ready_with(ModeState::known(EscrowMode::Easy, EscrowStatus::Stored))(s);
        s.sync.device_notice = Some(DeviceNotice {
            removed: Vec::new(),
            added: vec!["New phone".into()],
        });
    });
    let _ = h.get_by_label(&words::new_device_signed_in("New phone"));
}
