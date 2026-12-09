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
