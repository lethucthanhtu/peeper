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
        h.query_by_label_contains("Turn off cloud sync").is_none(),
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

// --- UX-48: the approval card, the Deny question, the Remove note, "Save to file" ---

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::super::folder_picker::{FolderPicker, Owner};
use super::save_code::{CodeWriter, FsCodeWriter, SaveCode, SaveResult};
use crate::sync_flow::{DeviceRow, KeyOutcome, KeyView, PendingRow, RecoveryText};

/// A folder picker that answers at once: the folder it was given, or a cancel.
struct FakePicker(Option<PathBuf>);

impl FolderPicker for FakePicker {
    fn pick(&self, _start: Option<&Path>, _owner: Option<Owner>) -> Option<PathBuf> {
        self.0.clone()
    }
}

/// A disk that is always full.
struct FailingWriter;

impl CodeWriter for FailingWriter {
    fn write(&self, _dir: &Path, _text: &str) -> std::io::Result<()> {
        Err(std::io::Error::other("disk full"))
    }
}

/// A form whose "Save to file" uses the given fakes.
fn form_with_save(folder: Option<PathBuf>, writer: Arc<dyn CodeWriter>) -> SyncForm {
    SyncForm {
        save: SaveCode::with(Arc::new(FakePicker(folder)), writer),
        ..SyncForm::default()
    }
}

/// An account that is ready, with `pending` devices waiting and one other device that syncs.
fn ready_with_pending(state: &mut AppState, pending: Vec<PendingRow>) {
    keys_state(state, KeyOutcome::Ready);
    state.sync.key_view = Some(KeyView {
        devices: vec![
            DeviceRow {
                id: "d1".into(),
                name: "This PC".into(),
                this_device: true,
            },
            DeviceRow {
                id: "d2".into(),
                name: "Old laptop".into(),
                this_device: false,
            },
        ],
        pending,
    });
}

fn one_pending() -> Vec<PendingRow> {
    vec![PendingRow {
        id: "d3".into(),
        name: "New phone".into(),
        code: Some("123456".into()),
    }]
}

/// Runs frames until the save has an answer (the folder dialog answers on a worker thread).
fn wait_for_save(h: &mut Harness<'static, Hs>) {
    for _ in 0..200 {
        h.run();
        if h.state().form.save.result != SaveResult::Idle {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn the_approval_card_keeps_both_actions_reachable_by_name() {
    // The kind of each button is checked in `approval::tests`; here both are on screen and named.
    let h = open(|s| {
        keys_state(
            s,
            KeyOutcome::AwaitingApproval {
                code: Some("123456".into()),
                confirmed: false,
            },
        )
    });
    let _ = h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncCodesMatch));
    let _ = h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverButton));
}

#[test]
fn deny_asks_first_and_sends_only_after_the_answer() {
    let mut h = open(|s| ready_with_pending(s, one_pending()));
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncDeny))
        .click();
    h.run();
    assert!(h.state().sent.is_empty(), "the click alone denies nothing");
    let _ = h.get_by_label(i18n::t(Key::SyncDenyAsk));
    // The question has its own "Deny" button, after the one in the row.
    let denies = h.get_all_by_role_and_label(Role::Button, i18n::t(Key::SyncDeny));
    assert_eq!(denies.count(), 2);
    h.get_all_by_role_and_label(Role::Button, i18n::t(Key::SyncDeny))
        .last()
        .expect("the confirming button")
        .click();
    h.run();
    assert_eq!(
        h.state().sent,
        vec![r#"SyncKeyAction(Deny("d3"))"#.to_owned()]
    );
    assert!(h.query_by_label(i18n::t(Key::SyncDenyAsk)).is_none());
}

#[test]
fn cancelling_the_deny_question_sends_nothing() {
    let mut h = open(|s| ready_with_pending(s, one_pending()));
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncDeny))
        .click();
    h.run();
    h.get_by_role_and_label(Role::Button, i18n::t(Key::Cancel))
        .click();
    h.run();
    assert!(h.state().sent.is_empty());
    assert!(h.query_by_label(i18n::t(Key::SyncDenyAsk)).is_none());
}

#[test]
fn approving_closes_an_open_deny_question() {
    let mut h = open(|s| ready_with_pending(s, one_pending()));
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncDeny))
        .click();
    h.run();
    let _ = h.get_by_label(i18n::t(Key::SyncDenyAsk));
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncApprove))
        .click();
    h.run();
    assert!(h.query_by_label(i18n::t(Key::SyncDenyAsk)).is_none());
    assert_eq!(
        h.state().sent,
        vec![r#"SyncKeyAction(Approve("d3"))"#.to_owned()]
    );
}

#[test]
fn the_device_list_says_removing_makes_a_new_recovery_code() {
    let h = open(|s| ready_with_pending(s, Vec::new()));
    let _ = h.get_by_label(i18n::t(Key::SyncDevicesRemoveNote));
}

#[test]
fn save_to_file_writes_the_code_into_the_chosen_folder() {
    let dir = tempfile::tempdir().expect("tempdir");
    let form = form_with_save(Some(dir.path().to_owned()), Arc::new(FsCodeWriter));
    let mut h = open_with(form, |s| {
        keys_state(
            s,
            KeyOutcome::NewRecovery(RecoveryText::new("ABCD-EFGH".into())),
        )
    });
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverySaveFile))
        .click();
    wait_for_save(&mut h);
    assert_eq!(h.state().form.save.result, SaveResult::Saved);
    let _ = h.get_by_label(i18n::t(Key::SyncRecoveryFileSaved));
    let text = std::fs::read_to_string(dir.path().join("peeper-recovery-code.txt"));
    assert_eq!(text.expect("the file"), "ABCD-EFGH\n");
    assert!(
        h.state().sent.is_empty(),
        "saving a file sends no message, and the code is in none"
    );
}

#[test]
fn save_to_file_says_so_when_the_file_cannot_be_written() {
    let dir = tempfile::tempdir().expect("tempdir");
    let form = form_with_save(Some(dir.path().to_owned()), Arc::new(FailingWriter));
    let mut h = open_with(form, |s| {
        keys_state(
            s,
            KeyOutcome::NewRecovery(RecoveryText::new("ABCD-EFGH".into())),
        )
    });
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverySaveFile))
        .click();
    wait_for_save(&mut h);
    assert_eq!(h.state().form.save.result, SaveResult::Failed);
    let alert = h.get_by_role(Role::Alert);
    assert_eq!(
        alert.accesskit_node().value().as_deref(),
        Some(i18n::t(Key::SyncRecoveryFileFailed))
    );
    assert!(
        h.query_by_label(i18n::t(Key::SyncRecoveryFileSaved))
            .is_none()
    );
}

#[test]
fn a_cancelled_folder_dialog_changes_nothing() {
    let form = form_with_save(None, Arc::new(FailingWriter));
    let mut h = open_with(form, |s| {
        keys_state(
            s,
            KeyOutcome::NewRecovery(RecoveryText::new("ABCD-EFGH".into())),
        )
    });
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverySaveFile))
        .click();
    for _ in 0..30 {
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(h.state().form.save.result, SaveResult::Idle);
    assert!(!h.state().form.save.busy(), "the button is usable again");
    assert!(
        h.query_by_role(Role::Alert).is_none(),
        "a cancel is not an error"
    );
}

/// A folder picker that answers only once the test lets it.
struct GatedPicker {
    folder: PathBuf,
    go: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl FolderPicker for GatedPicker {
    fn pick(&self, _start: Option<&Path>, _owner: Option<Owner>) -> Option<PathBuf> {
        let go = self.go.lock().ok()?;
        go.recv().ok()?;
        Some(self.folder.clone())
    }
}

#[test]
fn a_folder_picked_after_signing_out_never_gets_the_next_recovery_code() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (go, gate) = std::sync::mpsc::channel();
    let picker = GatedPicker {
        folder: dir.path().to_owned(),
        go: std::sync::Mutex::new(gate),
    };
    let form = SyncForm {
        save: SaveCode::with(Arc::new(picker), Arc::new(FsCodeWriter)),
        ..SyncForm::default()
    };
    let mut h = open_with(form, |s| {
        keys_state(
            s,
            KeyOutcome::NewRecovery(RecoveryText::new("OLD1-CODE".into())),
        )
    });
    h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncRecoverySaveFile))
        .click();
    h.run();
    // Signed out while the folder dialog is still open.
    h.state_mut().state.sync.account = None;
    h.run();
    go.send(()).expect("the picker waits");
    for _ in 0..30 {
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // Signed in again: a new recovery code is on screen.
    keys_state(
        &mut h.state_mut().state,
        KeyOutcome::NewRecovery(RecoveryText::new("NEW2-CODE".into())),
    );
    for _ in 0..10 {
        h.run();
    }
    assert!(
        !dir.path().join("peeper-recovery-code.txt").exists(),
        "the old answer must not write the new code"
    );
    assert_eq!(h.state().form.save.result, SaveResult::Idle);
}

/// G-onboard-01: before the user signs in, the form says a new account starts in Easy and what that
/// costs, above the button that makes the account, as text a screen reader reads.
#[test]
fn the_sign_in_form_says_new_accounts_start_easy_before_the_button() {
    let h = open(|_| {});
    let line = h.get_by_label(crate::i18n::sync_mode::mode_easy_consent());
    let button = h.get_by_role_and_label(Role::Button, i18n::t(Key::SyncSignInGoogle));
    assert!(
        line.rect().top() < button.rect().top(),
        "the line is read before the button"
    );
    assert!(h.state().sent.is_empty(), "showing it sends nothing");
}

#[test]
fn a_signed_in_account_does_not_repeat_the_sign_in_consent_line() {
    let h = open(|s| keys_state(s, crate::sync_flow::KeyOutcome::Ready));
    assert!(
        h.query_by_label(crate::i18n::sync_mode::mode_easy_consent())
            .is_none()
    );
}
