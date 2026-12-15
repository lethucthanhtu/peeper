use std::path::Path;
use std::sync::Arc;

use camdeck_config::model::{AccountMeta, BridgeConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::InMemorySecretStore;
use camdeck_lan::provider::LanProvider;

use super::*;
use crate::record_sync::bridge_login::{PulledLogin, login_ref};
use crate::sync_flow::Account;

const ACCOUNT: &str = "ezv-12b2ace6cd5e";

fn fake_values(region: &str) -> HashMap<String, SecretString> {
    [
        ("account", "fake-user"),
        ("password", "FAKE-PASSWORD"),
        ("region", region),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), SecretString::from(v)))
    .collect()
}

#[test]
fn the_plan_never_signs_in_twice_or_beside_a_manual_sign_in() {
    use Action::*;
    assert_eq!(plan(Stage::Waiting, true, true, true), Wait);
    for ended in [
        Stage::InProgress,
        Stage::NeedsCode,
        Stage::GaveUp,
        Stage::Done,
    ] {
        assert_eq!(plan(ended, true, true, false), Wait, "{ended:?}");
    }
    assert_eq!(plan(Stage::Waiting, true, false, false), Enable);
    assert_eq!(plan(Stage::Waiting, false, false, false), Enable);
    assert_eq!(plan(Stage::Enabling, false, false, false), Drop);
    assert_eq!(plan(Stage::Enabling, true, false, false), Fail);
    assert_eq!(plan(Stage::Waiting, true, true, false), SignIn);
    assert_eq!(plan(Stage::Enabling, true, true, false), SignIn);
    assert_eq!(plan(Stage::Failed, true, true, false), SignIn);
    assert_eq!(plan(Stage::Failed, true, false, false), Fail);
    assert_eq!(plan(Stage::Failed, false, true, false), Drop);
}

fn store_with(region: &str) -> InMemorySecretStore {
    let store = InMemorySecretStore::new();
    for (k, v) in fake_values(region) {
        let r = login_ref("ezviz", ACCOUNT, &k);
        store.set(&r, &v).expect("set");
    }
    store
}

fn entry(bridge: &str) -> Entry {
    Entry::new(bridge, ACCOUNT)
}

#[test]
fn an_unknown_region_or_a_missing_field_sends_nothing() {
    assert!(values(&store_with("https://evil.example"), &entry("ezviz")).is_none());
    assert!(values(&store_with("apiieu.ezvizlife.com"), &entry("ezviz")).is_some());
    assert!(values(&store_with(""), &entry("imou")).is_none());
}

#[test]
fn stored_values_print_without_the_secret() {
    let v = values(&store_with(""), &entry("ezviz")).expect("values");
    let printed = format!("{v:?}");
    assert!(!printed.contains("FAKE-PASSWORD") && !printed.contains("fake-user"));
}

/// The record runner; `Pulls(false)` is a restart, after which nothing is pulled again.
struct Pulls(bool);

impl crate::record_sync::runner::RecordSync for Pulls {
    fn pull(
        &self,
        _: &Config,
    ) -> Result<
        (
            Vec<camdeck_sync::records::merge::Change>,
            crate::record_sync::guard::Base,
        ),
        crate::sync_flow::SyncError,
    > {
        Err(crate::sync_flow::SyncError::Unavailable)
    }
    fn push(
        &self,
        _: &Config,
    ) -> Result<crate::sync_flow::SyncReport, crate::sync_flow::SyncError> {
        Err(crate::sync_flow::SyncError::Unavailable)
    }
    fn dirty(&self, _: &Config) -> bool {
        false
    }
    fn cancel(&self) {}
    fn forget(&self) {}
    fn pending_replays(&self, _: &Config) -> Vec<PulledLogin> {
        let login = PulledLogin {
            bridge: "ezviz".into(),
            account: ACCOUNT.into(),
            label: "fake-user".into(),
        };
        self.0.then_some(login).into_iter().collect()
    }
}

fn setup(tmp: &tempfile::TempDir, tokio: &tokio::runtime::Runtime) -> (Runtime, AppState) {
    let dir = DataDir::resolve(Some(tmp.path().into()), Path::new("E:\\unused"));
    let store: Arc<dyn SecretStore> = Arc::new(store_with(""));
    let lan = Arc::new(LanProvider::new(store.clone(), None));
    let state = AppState::new(&dir, &Config::default(), Layout::default());
    let config = Arc::new(ConfigStore::new(dir));
    let mut rt = Runtime::new(
        tokio.handle().clone(),
        config,
        store,
        lan,
        tmp.path().join("b"),
    );
    rt.records = Arc::new(Pulls(true));
    (rt, state)
}

fn ledger(rt: &Runtime) -> Vec<Entry> {
    Ledger::load(rt.data_dir()).expect("readable").entries
}

fn signed_in(state: &mut AppState) {
    state.settings.sync_passwords = true;
    let email = "a@b.c".into();
    state.sync.restored(true, Some(Account { email }));
}

fn tokio() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("tokio")
}

#[test]
fn replay_needs_the_switch_a_signed_in_account_and_the_cloud_on() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    after_round(&state, &rt);
    state.settings.sync_passwords = true;
    after_round(&state, &rt);
    signed_in(&mut state);
    state.settings.sync_passwords = false;
    after_round(&state, &rt);
    state.settings.sync_passwords = true;
    state.settings.cloud_off = true;
    after_round(&state, &rt);
    assert!(rt.drain_msgs().is_empty());
    assert!(ledger(&rt).is_empty());
}

#[test]
fn a_disabled_bridge_is_turned_on_once_and_a_restart_does_not_loop() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    signed_in(&mut state);
    with_account(&mut state, &[], false);
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 1);
    assert_eq!(ledger(&rt)[0].stage, Stage::Enabling);
    drop(rt);

    // A new runtime reads the list back; the bridge stayed off, so nothing is retried.
    let (rt, _) = setup(&tmp, &tokio);
    for _ in 0..3 {
        after_round(&state, &rt);
    }
    assert!(rt.drain_msgs().is_empty());
    assert_eq!(ledger(&rt)[0].stage, Stage::GaveUp);
}

/// Lists `ACCOUNT` under the EZVIZ bridge with `refs`; none is an ADR-0084 shell.
fn with_account(state: &mut AppState, refs: &[&str], enabled: bool) {
    let meta = AccountMeta {
        account_id: ACCOUNT.into(),
        display_name: None,
        credential_refs: refs.iter().map(|r| (*r).to_owned()).collect(),
    };
    let accounts = vec![meta];
    let bridge = BridgeConfig { enabled, accounts };
    state.settings.bridges.insert("ezviz".into(), bridge);
}

fn enables(msgs: &[Msg]) -> usize {
    let enable = |m: &&Msg| matches!(m, Msg::BridgeEnable(b, true) if b == "ezviz");
    msgs.iter().filter(enable).count()
}

#[test]
fn a_signed_in_account_is_kept_as_done_and_never_offered_again() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    signed_in(&mut state);
    with_account(&mut state, &["bridge-login/fake-ref"], false);
    after_round(&state, &rt);
    after_round(&state, &rt);
    assert!(rt.drain_msgs().is_empty());
    assert_eq!(ledger(&rt).len(), 1);
    assert_eq!(ledger(&rt)[0].stage, Stage::Done);
}

#[test]
fn a_shell_account_with_a_pulled_sign_in_is_replayed() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    signed_in(&mut state);
    with_account(&mut state, &[], false);
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 1);
    assert_eq!(ledger(&rt)[0].stage, Stage::Enabling);
}

#[test]
fn a_pulled_sign_in_for_an_account_not_listed_here_waits_for_its_account() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    signed_in(&mut state);
    with_account(&mut state, &[], false);
    let bridge = state.settings.bridges.get_mut("ezviz").expect("ezviz");
    bridge.accounts[0].account_id = "ezv-other".into();
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 0);
    assert!(ledger(&rt).is_empty());

    // Its account arrives: the stored values are found and the sign-in runs.
    with_account(&mut state, &[], false);
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 1);
}

#[test]
fn a_done_shell_left_by_an_older_version_is_replayed_after_a_restart() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (mut rt, mut state) = setup(&tmp, &tokio);
    rt.records = Arc::new(Pulls(false));
    signed_in(&mut state);
    with_account(&mut state, &[], false);
    let old = br#"{"entries":[{"bridge":"ezviz","account":"ezv-12b2ace6cd5e","stage":"done"}]}"#;
    std::fs::write(tmp.path().join("bridge-replay.json"), old).expect("write");
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 1);
    let read = Ledger::load(rt.data_dir()).expect("readable");
    assert!(read.shells_checked);
    assert_eq!(read.entries[0].stage, Stage::Enabling);
}

#[test]
fn a_sign_in_that_asks_for_a_code_or_gave_up_is_never_tried_again() {
    for stage in [Stage::NeedsCode, Stage::GaveUp] {
        let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
        let (rt, mut state) = setup(&tmp, &tokio);
        signed_in(&mut state);
        with_account(&mut state, &[], true);
        let mut ended = Ledger::default();
        ended.entries.push(Entry {
            stage,
            ..entry("ezviz")
        });
        assert!(ended.save(rt.data_dir()));
        for _ in 0..3 {
            after_round(&state, &rt);
        }
        assert!(rt.drain_msgs().is_empty());
        assert_eq!(ledger(&rt)[0].stage, stage);
    }
}

#[test]
fn a_pulled_sign_in_is_found_again_after_a_restart() {
    // The pull was acknowledged, then the app closed: nothing is pulled again and the list is
    // empty, but the shell account and its pulled values are stored.
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (mut rt, mut state) = setup(&tmp, &tokio);
    rt.records = Arc::new(Pulls(false));
    signed_in(&mut state);
    with_account(&mut state, &[], false);
    let mut bare = state.settings.bridges["ezviz"].clone();
    bare.accounts[0].account_id = "ezv-without-values".into();
    state.settings.bridges.insert("imou".into(), bare);
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 1, "the replay starts");
    let entries = ledger(&rt);
    assert_eq!(
        entries.len(),
        1,
        "an account without pulled values is not offered"
    );
    assert_eq!(entries[0].stage, Stage::Enabling);

    // The bridge came on: the same entry goes on, nothing is offered a second time.
    state
        .settings
        .bridges
        .get_mut("ezviz")
        .expect("ezviz")
        .enabled = true;
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 0, "the replay runs once");
    let entries = ledger(&rt);
    assert_eq!(entries.len(), 1);
    assert_ne!(entries[0].stage, Stage::Waiting);
}

#[test]
fn a_sign_in_left_in_progress_by_a_crash_is_tried_again() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (mut rt, mut state) = setup(&tmp, &tokio);
    rt.records = Arc::new(Pulls(false));
    signed_in(&mut state);
    with_account(&mut state, &[], true);
    let mut running = Ledger::default();
    let mut e = entry("ezviz");
    e.start(crate::ui::bridges::replay::now());
    running.entries.push(e);
    assert!(running.save(rt.data_dir()));

    // While a job of this run holds the bridge, its lease stands.
    let flight = Flight::take(&rt, "ezviz");
    after_round(&state, &rt);
    assert_eq!(ledger(&rt)[0].stage, Stage::InProgress);
    drop(flight);

    // No job runs it: the save happened, the sign-in did not. It counts as one try and runs
    // again (here the bridge has no provider, which is one more failed try, not the last).
    after_round(&state, &rt);
    let e = &ledger(&rt)[0];
    assert_eq!((e.stage, e.attempts), (Stage::Failed, 2));
    let opened = |m: &&Msg| matches!(m, Msg::OpenBridge(_));
    assert_eq!(rt.drain_msgs().iter().filter(opened).count(), 0);
}

fn ezviz_step() -> LoginStep {
    LoginStep::UserInput {
        login_id: "login-1".into(),
        fields: Vec::new(),
        error: None,
    }
}

#[test]
fn only_a_vendor_code_request_waits_for_a_code() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, _) = setup(&tmp, &tokio);
    let cases = [
        (Outcome::Verify(ezviz_step()), Stage::NeedsCode, 1),
        (Outcome::Failed { retry: true }, Stage::Failed, 0),
        (Outcome::Failed { retry: false }, Stage::GaveUp, 1),
        (Outcome::Done, Stage::Done, 0),
    ];
    for (outcome, stage, dialogs) in cases {
        let mut running = Ledger::default();
        let mut e = entry("ezviz");
        e.start(1);
        running.entries.push(e);
        assert!(running.save(rt.data_dir()));
        let (n, maps) = (rt.notifier(), LoginMaps::of(&rt));
        report(outcome, &maps, rt.data_dir(), "ezviz", ACCOUNT, &n);
        assert_eq!(ledger(&rt)[0].stage, stage);
        let opened = |m: &&Msg| matches!(m, Msg::OpenBridge(_));
        assert_eq!(
            rt.drain_msgs().iter().filter(opened).count(),
            dialogs,
            "{stage:?}"
        );
        lock(&maps.pending).clear();
    }
}

#[test]
fn an_enabled_bridge_that_is_not_running_is_started_once_then_retried_then_given_up() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    signed_in(&mut state);
    with_account(&mut state, &[], true);
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 1);
    assert_eq!(ledger(&rt)[0].stage, Stage::Enabling);

    // Still no provider a round later: a failed try that waits before the next.
    after_round(&state, &rt);
    after_round(&state, &rt);
    let opened = |m: &&Msg| matches!(m, Msg::OpenBridge(b) if b == "ezviz");
    let msgs = rt.drain_msgs();
    assert_eq!((enables(&msgs), msgs.iter().filter(opened).count()), (0, 0));
    assert_eq!(ledger(&rt)[0].stage, Stage::Failed);

    // Each due try fails the same way; the last one opens the dialog, once, and stops.
    for _ in 0..crate::ui::bridges::replay::MAX_ATTEMPTS + 2 {
        let mut l = Ledger::load(rt.data_dir()).expect("readable");
        l.entries[0].at = 0;
        assert!(l.save(rt.data_dir()));
        after_round(&state, &rt);
    }
    let msgs = rt.drain_msgs();
    assert_eq!((enables(&msgs), msgs.iter().filter(opened).count()), (0, 1));
    assert_eq!(ledger(&rt)[0].stage, Stage::GaveUp);
}

#[test]
fn an_unreadable_list_stops_the_round() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    signed_in(&mut state);
    let file = tmp.path().join("bridge-replay.json");
    std::fs::write(&file, b"not json").expect("write");
    after_round(&state, &rt);
    assert!(rt.drain_msgs().is_empty());
    assert_eq!(std::fs::read(&file).expect("read"), b"not json");
}

#[test]
fn a_sign_in_in_flight_holds_its_bridge_until_it_ends() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, _) = setup(&tmp, &tokio);
    let flight = Flight::take(&rt, "ezviz");
    assert!(Flight::busy(&rt, "ezviz") && !Flight::busy(&rt, "imou"));
    drop(flight);
    assert!(!Flight::busy(&rt, "ezviz"));
}

#[test]
fn deleting_synced_data_forgets_pulled_sign_ins_of_accounts_never_set_up() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, _) = setup(&tmp, &tokio);
    let other = login_ref("ezviz", "ezv-other", "password");
    rt.store
        .set(&other, &SecretString::from("FAKE-PASSWORD"))
        .expect("set");
    let mut listed = Ledger::default();
    listed.entries.push(Entry {
        account: "ezv-other".into(),
        ..entry("ezviz")
    });
    assert!(listed.save(rt.data_dir()));
    forget(&rt);
    for r in [login_ref("ezviz", ACCOUNT, "password"), other] {
        assert!(matches!(rt.store.get(&r), Err(SecretError::NotFound)));
    }
    assert!(ledger(&rt).is_empty());
}

/// A credential store that cannot be read, as when it is locked.
struct Locked;

impl SecretStore for Locked {
    fn get(&self, _: &CredentialRef) -> Result<SecretString, SecretError> {
        Err(SecretError::Unavailable("locked".into()))
    }
    fn set(&self, _: &CredentialRef, _: &SecretString) -> Result<(), SecretError> {
        Err(SecretError::Unavailable("locked".into()))
    }
    fn delete(&self, _: &CredentialRef) -> Result<(), SecretError> {
        Ok(())
    }
}

#[test]
fn a_locked_store_does_not_use_up_the_one_time_reset() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (mut rt, mut state) = setup(&tmp, &tokio);
    rt.records = Arc::new(Pulls(false));
    signed_in(&mut state);
    with_account(&mut state, &[], false);
    let old = br#"{"entries":[{"bridge":"ezviz","account":"ezv-12b2ace6cd5e","stage":"done"}]}"#;
    std::fs::write(tmp.path().join("bridge-replay.json"), old).expect("write");
    let good = std::mem::replace(&mut rt.store, Arc::new(Locked));
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 0);
    assert!(
        !Ledger::load(rt.data_dir())
            .expect("readable")
            .shells_checked
    );
    rt.store = good;
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 1);
    assert!(
        Ledger::load(rt.data_dir())
            .expect("readable")
            .shells_checked
    );
}
