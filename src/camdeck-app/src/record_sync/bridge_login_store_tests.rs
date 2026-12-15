//! The store side of bridge sign-ins: push, pull and the pending list. Every value is fake.

use std::sync::Arc;

use camdeck_config::model::{AccountMeta, BridgeConfig, Config};
use camdeck_core::secret::{InMemorySecretStore, SecretStore, SecretString};
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::Change;
use secrecy::ExposeSecret;

use super::super::bridge_login::tests::{PASSWORD, USER, ezviz_json};
use super::super::bridge_login::{BridgeLoginPayload, PulledLogin, login_ref, pending_replays};
use crate::record_sync::guard::Base;
use crate::record_sync::secret_store::Secrets;

fn cfg_with(sync: bool, accounts: &[&str]) -> Config {
    let mut cfg = Config::default();
    cfg.sync.sync_passwords = sync;
    let accounts = accounts
        .iter()
        .map(|a| AccountMeta {
            account_id: (*a).to_owned(),
            display_name: Some("Home".into()),
            credential_refs: vec!["bridge/ezviz/fake/token".into()],
        })
        .collect();
    cfg.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts,
        },
    );
    cfg
}

fn get(store: &InMemorySecretStore, field: &str) -> Option<String> {
    let s = store.get(&login_ref("ezviz", "acc-1", field)).ok()?;
    Some(s.expose_secret().to_owned())
}

fn set(store: &InMemorySecretStore, field: &str, value: &str) {
    let at = login_ref("ezviz", "acc-1", field);
    store.set(&at, &SecretString::from(value)).expect("set");
}

fn pulled(payload: Vec<u8>) -> Change {
    Change::Upsert {
        kind: RecordKind::Secret,
        local_id: "bridge-login:ezviz:acc-1".into(),
        payload,
    }
}

#[test]
fn push_reads_allowed_refs_only_while_passwords_sync() {
    let store = Arc::new(InMemorySecretStore::new());
    let secrets = Secrets::new(store.clone());
    set(&store, "account", USER);
    set(&store, "password", PASSWORD);
    set(&store, "sessionId", "fake-session");
    let off = cfg_with(false, &["acc-1"]);
    assert!(
        secrets
            .local(&off, &[])
            .items()
            .iter()
            .all(|i| i.kind != RecordKind::Secret)
    );
    let on = cfg_with(true, &["acc-1"]);
    let items = secrets.local(&on, &[]).items();
    let item = items
        .iter()
        .find(|i| i.local_id == "bridge-login:ezviz:acc-1")
        .expect("item");
    let p = BridgeLoginPayload::decode(&item.payload).expect("decode");
    let names: Vec<&str> = p.fields.keys().map(String::as_str).collect();
    assert_eq!(names, ["account", "password"]);
    assert!(!String::from_utf8_lossy(&item.payload).contains("fake-session"));
    // An account without stored sign-in fields has no item.
    let other = cfg_with(true, &["acc-9"]);
    assert!(
        secrets
            .local(&other, &[])
            .items()
            .iter()
            .all(|i| i.kind != RecordKind::Secret)
    );
}

#[test]
fn pull_writes_allowed_refs_and_lists_the_pending_sign_in() {
    let store = Arc::new(InMemorySecretStore::new());
    let secrets = Secrets::new(store.clone());
    let cfg = cfg_with(true, &[]);
    let held = [pulled(ezviz_json(r#","sessionId":"fake-session""#))];
    secrets.apply(&cfg, &held, &Base::default());
    assert_eq!(get(&store, "account").as_deref(), Some(USER));
    assert_eq!(get(&store, "password").as_deref(), Some(PASSWORD));
    assert_eq!(get(&store, "sessionId"), None);
    let pending = secrets.pending_replays(&cfg);
    assert_eq!(
        pending,
        [PulledLogin {
            bridge: "ezviz".into(),
            account: "acc-1".into(),
            label: "Home".into(),
        }]
    );
    // Not reported as a camera password.
    assert!(secrets.take_stored().is_empty());
    // Once the account exists here it is no longer pending.
    assert!(
        secrets
            .pending_replays(&cfg_with(true, &["acc-1"]))
            .is_empty()
    );
}

#[test]
fn pull_is_blocked_while_passwords_do_not_sync() {
    let store = Arc::new(InMemorySecretStore::new());
    let secrets = Secrets::new(store.clone());
    let cfg = cfg_with(false, &[]);
    secrets.apply(&cfg, &[pulled(ezviz_json(""))], &Base::default());
    assert_eq!(get(&store, "password"), None);
    assert!(secrets.pending_replays(&cfg).is_empty());
}

#[test]
fn a_record_under_another_id_is_not_applied() {
    let store = Arc::new(InMemorySecretStore::new());
    let secrets = Secrets::new(store.clone());
    let change = Change::Upsert {
        kind: RecordKind::Secret,
        local_id: "bridge-login:ezviz:acc-2".into(),
        payload: ezviz_json(""),
    };
    secrets.apply(&cfg_with(true, &[]), &[change], &Base::default());
    assert_eq!(get(&store, "password"), None);
}

#[test]
fn pending_excludes_accounts_that_exist_here() {
    let pulled = |account: &str| PulledLogin {
        bridge: "ezviz".into(),
        account: account.into(),
        label: String::new(),
    };
    let cfg = cfg_with(true, &["acc-1"]);
    let list = [pulled("acc-1"), pulled("acc-2"), pulled("acc-2")];
    assert_eq!(pending_replays(&cfg, &list), [pulled("acc-2")]);
}

#[test]
fn a_store_fault_neither_pushes_nor_lists_a_sign_in() {
    let store = Arc::new(InMemorySecretStore::new());
    let secrets = Secrets::new(store.clone());
    set(&store, "password", PASSWORD);
    let cfg = cfg_with(true, &["acc-1"]);
    let _ = secrets.local(&cfg, &[]);
    store.set_unavailable(true);
    let items = secrets.local(&cfg, &[]).items();
    assert!(
        items
            .iter()
            .all(|i| i.local_id != "bridge-login:ezviz:acc-1")
    );
    let none = cfg_with(true, &[]);
    assert!(
        secrets
            .apply(&none, &[pulled(ezviz_json(""))], &Base::default())
            .is_empty()
    );
    assert!(secrets.pending_replays(&none).is_empty());
}

#[test]
fn a_sign_in_changed_here_during_the_pull_is_kept() {
    let store = Arc::new(InMemorySecretStore::new());
    let secrets = Secrets::new(store.clone());
    set(&store, "account", USER);
    set(&store, "password", "FAKE-LOCAL");
    let cfg = cfg_with(true, &["acc-1"]);
    let base = Base::of(&secrets.local(&cfg, &[]).items());
    set(&store, "password", "FAKE-LOCAL-2");
    let stored = secrets.apply(&cfg, &[pulled(ezviz_json(""))], &base);
    assert_eq!(get(&store, "password").as_deref(), Some("FAKE-LOCAL-2"));
    assert!(stored.is_empty());
}
