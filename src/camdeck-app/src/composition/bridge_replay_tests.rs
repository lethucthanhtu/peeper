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
    assert_eq!(plan(Stage::Tried, true, true, false), Wait);
    assert_eq!(plan(Stage::Done, true, true, false), Wait);
    assert_eq!(plan(Stage::Waiting, true, false, false), Enable);
    assert_eq!(plan(Stage::Waiting, false, false, false), Enable);
    assert_eq!(plan(Stage::Enabling, false, false, false), Drop);
    assert_eq!(plan(Stage::Enabling, true, false, false), Fail);
    assert_eq!(plan(Stage::Waiting, true, true, false), SignIn);
    assert_eq!(plan(Stage::Enabling, true, true, false), SignIn);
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
    Entry {
        bridge: bridge.into(),
        account: ACCOUNT.into(),
        stage: Stage::Waiting,
    }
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
    assert_eq!(ledger(&rt)[0].stage, Stage::Tried);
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
fn a_sign_in_that_ran_and_failed_is_never_tried_again() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    signed_in(&mut state);
    with_account(&mut state, &[], true);
    let mut tried = Ledger::default();
    tried.entries.push(Entry {
        stage: Stage::Tried,
        ..entry("ezviz")
    });
    assert!(tried.save(rt.data_dir()));
    for _ in 0..3 {
        after_round(&state, &rt);
    }
    assert!(rt.drain_msgs().is_empty());
    assert_eq!(ledger(&rt)[0].stage, Stage::Tried);
}

#[test]
fn an_enabled_bridge_that_is_not_running_is_started_once_then_given_up() {
    let (tmp, tokio) = (tempfile::tempdir().expect("tmp"), tokio());
    let (rt, mut state) = setup(&tmp, &tokio);
    signed_in(&mut state);
    with_account(&mut state, &[], true);
    after_round(&state, &rt);
    assert_eq!(enables(&rt.drain_msgs()), 1);
    assert_eq!(ledger(&rt)[0].stage, Stage::Enabling);

    // Still no provider a round later: stop, open the dialog, never loop.
    after_round(&state, &rt);
    after_round(&state, &rt);
    let msgs = rt.drain_msgs();
    assert_eq!(enables(&msgs), 0);
    let opened = |m: &&Msg| matches!(m, Msg::OpenBridge(b) if b == "ezviz");
    assert_eq!(msgs.iter().filter(opened).count(), 1);
    assert_eq!(ledger(&rt)[0].stage, Stage::Tried);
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
