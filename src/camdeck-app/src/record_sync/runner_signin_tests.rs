//! "Login with Peeper account" on two PCs, end to end over the mock backend: sign-in, keys
//! (Easy and Strict), record rounds and sign-out, with nothing faked between them.

use camdeck_core::secret::SecretString;
use camdeck_sync::recovery::KdfParams;

use super::*;
use crate::cloud::directory::SupabaseDirectory;
use crate::sync_escrow::EscrowMode;
use crate::sync_flow::{Account, KeyAction, KeyDone, KeyOutcome, RecoveryText, SyncKeys as _};
use crate::sync_keys::{DirectoryKeys, SecretStoreKeys};

/// One PC: its session, account keys, record sync and config.
struct Pc {
    sessions: Arc<Sessions>,
    keys: Arc<DirectoryKeys>,
    records: Records,
    /// The PC's credential store, where its camera passwords live.
    passwords: Arc<InMemorySecretStore>,
    cfg: Config,
    _dir: tempfile::TempDir,
}

fn account() -> Account {
    Account {
        email: MockSupabase::EMAIL.into(),
    }
}

fn sign_in(mock: &MockSupabase, sessions: &Sessions) {
    let code = mock.issue_code_as(&challenge_of(VERIFIER), MockSupabase::USER);
    let t = auth::exchange(sessions.http(), &code, VERIFIER, sessions.now()).expect("exchange");
    sessions.begin(t).expect("begin");
}

/// A fresh profile signed in to the account, with the escrow RPCs behind its keys.
fn pc(mock: &Arc<MockSupabase>) -> Pc {
    let sessions = Arc::new(Sessions::new(
        mock.clone(),
        Arc::new(InMemorySecretStore::new()),
    ));
    sign_in(mock, &sessions);
    let directory = Arc::new(SupabaseDirectory::new(sessions.clone()));
    let keys = Arc::new(
        DirectoryKeys::new(
            directory.clone(),
            Arc::new(SecretStoreKeys::new(Arc::new(InMemorySecretStore::new()))),
            "desk".into(),
            KdfParams::FLOOR,
        )
        .with_escrow(directory),
    );
    let dir = tempfile::tempdir().expect("dir");
    let passwords = Arc::new(InMemorySecretStore::new());
    let records = Records::with_clock(
        Arc::new(SupabaseRecords::new(sessions.clone())),
        keys.clone(),
        StateFile::in_home(dir.path()),
        Box::new(|| NOW),
    )
    .with_secrets(passwords.clone());
    Pc {
        sessions,
        keys,
        records,
        passwords,
        cfg: Config::default(),
        _dir: dir,
    }
}

impl Pc {
    fn round(&mut self) -> Result<SyncReport, SyncError> {
        round(&self.records, &mut self.cfg)
    }

    fn need_password(&self) -> usize {
        self.cfg.camera.iter().filter(|c| c.needs_secret).count()
    }
}

/// A signs in first in `mode`, holds two cameras and runs a round; returns its recovery code.
fn first_pc(mock: &Arc<MockSupabase>, mode: EscrowMode) -> (Pc, RecoveryText) {
    mock.set_now_ms(NOW);
    let mut a = pc(mock);
    let KeyOutcome::NewRecovery(code) = a.keys.prepare_first(&account(), mode).expect("keys")
    else {
        panic!("the first PC makes the account key");
    };
    let mut second = cam("lan:bb");
    second.host = "192.0.2.11".into();
    a.cfg.camera.extend([cam("lan:aa"), second]);
    assert_eq!(
        a.round().expect("a").pushed,
        3,
        "two cameras and the settings"
    );
    (a, code)
}

fn live_rows(mock: &MockSupabase) -> usize {
    mock.records_of(MockSupabase::USER)
        .iter()
        .filter(|r| !r.deleted)
        .count()
}

fn ids(cfg: &Config) -> Vec<&str> {
    let mut ids: Vec<&str> = cfg.camera.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn a_second_pc_on_easy_pulls_every_camera_without_its_password() {
    let mock = Arc::new(MockSupabase::new());
    let (a, _) = first_pc(&mock, EscrowMode::Easy);
    let mut b = pc(&mock);
    assert_eq!(b.keys.prepare(&account()), Ok(KeyOutcome::Ready));
    let report = b.round().expect("b");
    assert_eq!(ids(&b.cfg), ["lan:aa", "lan:bb"]);
    assert_eq!(b.need_password(), 2, "A holds no password to send");
    assert_eq!(a.need_password(), 0);
    assert_eq!(report.unreadable, 0);
}

#[test]
fn easy_unlocks_a_second_pc_from_the_escrow_with_nothing_typed() {
    let mock = Arc::new(MockSupabase::new());
    let (a, _) = first_pc(&mock, EscrowMode::Easy);
    let mut b = pc(&mock);
    assert_eq!(b.keys.prepare(&account()), Ok(KeyOutcome::Ready));
    b.round().expect("b opens with the escrow key");
    assert_eq!(ids(&b.cfg), ["lan:aa", "lan:bb"]);
    let view = a.keys.view(&account()).expect("view");
    assert!(view.pending.is_empty(), "no approval was asked for");
    assert_eq!(view.devices.len(), 2);
}

/// Strict B: no key, so no record is read and the config stays empty.
fn locked_strict_pc(mock: &Arc<MockSupabase>) -> Pc {
    let mut b = pc(mock);
    assert!(matches!(
        b.keys.prepare(&account()),
        Ok(KeyOutcome::AwaitingApproval { .. })
    ));
    assert_eq!(b.round().err(), Some(SyncError::Key));
    assert!(b.cfg.camera.is_empty());
    b
}

#[test]
fn strict_keeps_a_second_pc_locked_until_the_first_approves_it() {
    let mock = Arc::new(MockSupabase::new());
    let (a, _) = first_pc(&mock, EscrowMode::Strict);
    let mut b = locked_strict_pc(&mock);
    // B shows its code once A has seen the request; A approves, B confirms the match.
    let id = a.keys.view(&account()).expect("view").pending[0].id.clone();
    assert!(matches!(
        b.keys.prepare(&account()),
        Ok(KeyOutcome::AwaitingApproval { code: Some(_), .. })
    ));
    assert_eq!(
        a.keys.act(&account(), &KeyAction::Approve(id)),
        Ok(KeyDone::Approved)
    );
    assert_eq!(b.round().err(), Some(SyncError::Key), "not confirmed yet");
    assert_eq!(
        b.keys.act(&account(), &KeyAction::ConfirmPairing),
        Ok(KeyDone::PairingConfirmed)
    );
    assert_eq!(b.keys.prepare(&account()), Ok(KeyOutcome::Ready));
    b.round().expect("b");
    assert_eq!(ids(&b.cfg), ["lan:aa", "lan:bb"]);
}

#[test]
fn strict_unlocks_a_second_pc_with_the_recovery_code() {
    let mock = Arc::new(MockSupabase::new());
    let (_a, code) = first_pc(&mock, EscrowMode::Strict);
    let mut b = locked_strict_pc(&mock);
    let typed = SecretString::from(code.reveal().to_owned());
    assert_eq!(
        b.keys.act(&account(), &KeyAction::Recover(typed)),
        Ok(KeyDone::Recovered)
    );
    b.round().expect("b");
    assert_eq!(ids(&b.cfg), ["lan:aa", "lan:bb"]);
}

/// The app's sign-out, in the order of `composition::records::signed_out` then
/// `composition::sync_keys::sign_out`: stop the round, end the session, drop the keys.
fn sign_out(b: &Pc, forget_data: bool) {
    b.records.cancel();
    if forget_data {
        b.records.forget();
    }
    b.sessions.sign_out();
    if forget_data {
        b.keys.forget_all_local();
    } else {
        b.keys.forget_local();
    }
}

fn signing_in_again_keeps_one_copy_of_each_camera(forget_data: bool) {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, _) = first_pc(&mock, EscrowMode::Easy);
    let mut b = pc(&mock);
    assert_eq!(b.keys.prepare(&account()), Ok(KeyOutcome::Ready));
    b.round().expect("b");

    sign_out(&b, forget_data);
    assert_eq!(mock.logouts(), 1);
    assert!(b.sessions.account().is_none());
    assert_eq!(b.round().err(), Some(SyncError::Key), "no keys, no round");
    assert_eq!(live_rows(&mock), 3);

    sign_in(&mock, &b.sessions);
    assert_eq!(b.keys.prepare(&account()), Ok(KeyOutcome::Ready));
    b.round().expect("b again");
    assert_eq!(ids(&b.cfg), ["lan:aa", "lan:bb"]);
    assert_eq!(live_rows(&mock), 3, "no camera was pushed twice");
    a.round().expect("a again");
    assert_eq!(ids(&a.cfg), ["lan:aa", "lan:bb"], "A got nothing new");
}

#[test]
fn signing_in_again_after_a_sign_out_does_not_duplicate_cameras() {
    signing_in_again_keeps_one_copy_of_each_camera(false);
}

#[test]
fn signing_in_again_after_removing_sync_data_does_not_duplicate_cameras() {
    signing_in_again_keeps_one_copy_of_each_camera(true);
}

#[path = "runner_app_tests.rs"]
mod app;

#[path = "runner_secret_tests.rs"]
mod secrets;

#[path = "runner_login_tests.rs"]
mod logins;

#[path = "runner_cloud_replay_tests.rs"]
mod cloud_replay;
