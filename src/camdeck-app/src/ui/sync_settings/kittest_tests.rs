//! AccessKit-level tests of the sync group, driven by `egui_kittest`: the words, the roles and the
//! messages each control sends. They call [`show`] directly, so no Settings page is needed.

use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;
use egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::*;

/// What a frame of the group works on.
pub(super) struct Hs {
    pub state: AppState,
    pub form: SyncForm,
    /// Every message the group returned, in order, as its debug text.
    pub sent: Vec<String>,
    _home: tempfile::TempDir,
}

/// A state for the group: a sync backend is present; `mutate` then shapes the rest.
pub(super) fn state_with(home: &std::path::Path, mutate: impl FnOnce(&mut AppState)) -> AppState {
    let dir = DataDir::resolve(Some(home.join("data").into()), home);
    let mut state = AppState::new(&dir, &Config::default(), Layout::default());
    state.sync.available = true;
    mutate(&mut state);
    state
}

/// Opens the group in English after `mutate` shaped the state.
pub(super) fn open(mutate: impl FnOnce(&mut AppState)) -> Harness<'static, Hs> {
    open_with(SyncForm::default(), mutate)
}

/// Like [`open`], with a form the test prepared (fakes for the file picker and writer).
pub(super) fn open_with(
    form: SyncForm,
    mutate: impl FnOnce(&mut AppState),
) -> Harness<'static, Hs> {
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let home = tempfile::tempdir().expect("tempdir");
    let state = state_with(home.path(), mutate);
    let hs = Hs {
        state,
        form,
        sent: Vec::new(),
        _home: home,
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(760.0, 1100.0))
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let msgs = show(ui, &hs.state, &mut hs.form);
                hs.sent.extend(msgs.iter().map(|m| format!("{m:?}")));
            },
            hs,
        );
    h.run();
    h
}

#[test]
fn cloud_sync_is_a_positive_switch_that_starts_on() {
    let mut h = open(|_| {});
    let switch = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SyncCloudSwitchTitle));
    assert_eq!(
        switch.accesskit_node().data().toggled(),
        Some(Toggled::True),
        "cloud sync is on until the user turns it off"
    );
    assert!(
        h.query_by_label(i18n::t(Key::SyncCloudOffTitle)).is_none(),
        "the old negative wording is gone"
    );
    h.get_by_role_and_label(Role::Switch, i18n::t(Key::SyncCloudSwitchTitle))
        .click();
    h.run();
    assert_eq!(h.state().sent, vec!["SetCloudOff(true)".to_owned()]);
}

#[test]
fn with_cloud_sync_off_the_switch_is_off_and_turning_it_on_sends_the_opposite() {
    let mut h = open(|s| s.settings.cloud_off = true);
    let switch = h.get_by_role_and_label(Role::Switch, i18n::t(Key::SyncCloudSwitchTitle));
    assert_eq!(
        switch.accesskit_node().data().toggled(),
        Some(Toggled::False)
    );
    h.get_by_role_and_label(Role::Switch, i18n::t(Key::SyncCloudSwitchTitle))
        .click();
    h.run();
    assert_eq!(h.state().sent, vec!["SetCloudOff(false)".to_owned()]);
}

/// Signed in as a test account; the key step answered `outcome`.
pub(super) fn keys_state(state: &mut AppState, outcome: crate::sync_flow::KeyOutcome) {
    state.sync.restored(
        true,
        Some(crate::sync_flow::Account {
            email: "a@b.c".into(),
        }),
    );
    state.sync.keys_ready(Ok(outcome));
}

#[test]
fn needs_your_attention_says_why_after_a_first_recovery_code() {
    use crate::sync_flow::{KeyOutcome, RecoveryText};
    let h = open(|s| {
        keys_state(
            s,
            KeyOutcome::NewRecovery(RecoveryText::new("ABCD-EFGH".into())),
        )
    });
    let _ = h.get_by_label(i18n::t(Key::SyncStatusNeedsKey));
    let _ = h.get_by_label(i18n::t(Key::SyncNeedsKeyRecovery));
    assert!(
        h.query_by_role_and_label(Role::Button, i18n::t(Key::SyncNeedsKeyCheck))
            .is_none(),
        "there is nothing to check for: the card below holds the actions"
    );
}

#[test]
fn needs_your_attention_while_awaiting_approval_offers_to_check() {
    use crate::sync_flow::KeyOutcome;
    let mut h = open(|s| {
        keys_state(
            s,
            KeyOutcome::AwaitingApproval {
                code: None,
                confirmed: false,
            },
        )
    });
    let _ = h.get_by_label(i18n::t(Key::SyncNeedsKeyApproval));
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncNeedsKeyCheck))
        .click();
    h.run();
    assert_eq!(h.state().sent, vec!["SyncCheckApproval".to_owned()]);
}

#[test]
fn a_ready_account_shows_no_attention_note() {
    use crate::sync_flow::KeyOutcome;
    let h = open(|s| keys_state(s, KeyOutcome::Ready));
    for key in [Key::SyncNeedsKeyRecovery, Key::SyncNeedsKeyApproval] {
        assert!(h.query_by_label(i18n::t(key)).is_none());
    }
    assert!(
        h.query_by_role_and_label(Role::Button, i18n::t(Key::SyncNeedsKeyCheck))
            .is_none()
    );
}
