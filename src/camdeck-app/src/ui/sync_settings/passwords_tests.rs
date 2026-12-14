//! AccessKit-level tests of the "Sync camera passwords" switch and its Easy-only warning.

use eframe::egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT, Queryable};

use super::kittest_tests::{keys_state, open};
use crate::i18n::sync_passwords as words;
use crate::state::AppState;
use crate::sync_escrow::{EscrowMode, EscrowStatus};
use crate::sync_flow::{KeyOutcome, KeyView, ModeState};

fn signed_in(mode: EscrowMode) -> impl FnOnce(&mut AppState) {
    move |s| {
        keys_state(s, KeyOutcome::Ready);
        s.sync.key_view = Some(KeyView {
            devices: Vec::new(),
            pending: Vec::new(),
        });
        s.sync.mode = ModeState::known(mode, EscrowStatus::NotUsed);
    }
}

#[test]
fn signed_in_the_switch_shows_and_is_on_by_default() {
    let h = open(signed_in(EscrowMode::Strict));
    let switch = h.get_by_role_and_label(Role::Switch, words::passwords_title());
    assert_eq!(
        switch.accesskit_node().data().toggled(),
        Some(Toggled::True),
        "camera passwords sync until the user turns it off"
    );
}

#[test]
fn signed_out_there_is_no_switch() {
    let h = open(|_| {});
    assert!(
        h.query_by_role_and_label(Role::Switch, words::passwords_title())
            .is_none()
    );
}

#[test]
fn the_warning_shows_on_an_easy_account_and_not_on_a_strict_one() {
    let h = open(signed_in(EscrowMode::Easy));
    let _ = h.get_by_label(words::passwords_easy_warning());
    let h = open(signed_in(EscrowMode::Strict));
    assert!(
        h.query_by_label(words::passwords_easy_warning()).is_none(),
        "Strict keeps passwords end-to-end encrypted: no warning"
    );
}

#[test]
fn turning_the_switch_off_sends_set_sync_passwords_false() {
    let mut h = open(signed_in(EscrowMode::Easy));
    h.get_by_role_and_label(Role::Switch, words::passwords_title())
        .click();
    h.run();
    assert_eq!(h.state().sent, vec!["SetSyncPasswords(false)".to_owned()]);
}

#[test]
fn an_off_switch_shows_off_and_turning_it_on_sends_true() {
    let mut h = open(|s| {
        signed_in(EscrowMode::Strict)(s);
        s.settings.sync_passwords = false;
    });
    let switch = h.get_by_role_and_label(Role::Switch, words::passwords_title());
    assert_eq!(
        switch.accesskit_node().data().toggled(),
        Some(Toggled::False)
    );
    h.get_by_role_and_label(Role::Switch, words::passwords_title())
        .click();
    h.run();
    assert_eq!(h.state().sent, vec!["SetSyncPasswords(true)".to_owned()]);
}
