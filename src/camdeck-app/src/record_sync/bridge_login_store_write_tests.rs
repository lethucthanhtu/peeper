//! A pulled sign-in is stored whole or not at all, and a partial one never syncs. Every value is
//! fake.

use std::sync::atomic::{AtomicUsize, Ordering};

use camdeck_config::model::{AccountMeta, BridgeConfig, Config};
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{InMemorySecretStore, SecretError, SecretStore, SecretString};
use secrecy::ExposeSecret;

use super::super::bridge_login::{allowed_fields, login_ref};
use super::{LoginWriteError, Logins, local_items, login_items, write_all};

/// A store whose `n`th `set` fails, counted from 1; with `stuck`, every write after it fails too.
struct FailingStore {
    inner: InMemorySecretStore,
    fail_at: usize,
    stuck: bool,
    sets: AtomicUsize,
}

impl FailingStore {
    fn new(fail_at: usize, stuck: bool) -> Self {
        Self {
            inner: InMemorySecretStore::new(),
            fail_at,
            stuck,
            sets: AtomicUsize::new(0),
        }
    }

    fn failed(&self) -> bool {
        self.sets.load(Ordering::SeqCst) >= self.fail_at
    }
}

impl SecretStore for FailingStore {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
        self.inner.get(r)
    }

    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
        let n = self.sets.fetch_add(1, Ordering::SeqCst) + 1;
        if n == self.fail_at || (self.stuck && n > self.fail_at) {
            return Err(SecretError::Unavailable("fault injected".into()));
        }
        self.inner.set(r, s)
    }

    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
        if self.stuck && self.failed() {
            return Err(SecretError::Unavailable("fault injected".into()));
        }
        self.inner.delete(r)
    }
}

/// A store whose `set`s fail from the `from`th on, counted from 1; `delete` always works.
struct SetsFailFrom {
    inner: InMemorySecretStore,
    from: usize,
    sets: AtomicUsize,
}

impl SecretStore for SetsFailFrom {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
        self.inner.get(r)
    }

    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
        if self.sets.fetch_add(1, Ordering::SeqCst) + 1 >= self.from {
            return Err(SecretError::Unavailable("fault injected".into()));
        }
        self.inner.set(r, s)
    }

    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
        self.inner.delete(r)
    }
}

fn payload(bridge: &str, fields: &[(&str, &str)]) -> Vec<u8> {
    let fields: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!(r#""{k}":"{v}""#))
        .collect();
    format!(
        r#"{{"schema":1,"kind":"bridge_login","bridge":"{bridge}","account":"acc-1","label":"Home","salt":"00ff","fields":{{{}}}}}"#,
        fields.join(",")
    )
    .into_bytes()
}

fn cfg(bridge: &str, accounts: &[&str]) -> Config {
    let mut cfg = Config::default();
    cfg.sync.sync_passwords = true;
    let accounts = accounts
        .iter()
        .map(|a| AccountMeta {
            account_id: (*a).to_owned(),
            display_name: None,
            credential_refs: Vec::new(),
        })
        .collect();
    cfg.bridges.insert(
        bridge.into(),
        BridgeConfig {
            enabled: true,
            accounts,
        },
    );
    cfg
}

/// The synced fields of `acc-1` on `bridge`, as stored.
fn snapshot(store: &dyn SecretStore, bridge: &str) -> Vec<(String, Option<String>)> {
    allowed_fields(bridge)
        .iter()
        .map(|f| {
            let v = store.get(&login_ref(bridge, "acc-1", f)).ok();
            ((*f).to_owned(), v.map(|s| s.expose_secret().to_owned()))
        })
        .collect()
}

fn seed(store: &dyn SecretStore, bridge: &str, fields: &[(&str, &str)]) {
    for (f, v) in fields {
        let at = login_ref(bridge, "acc-1", f);
        store.set(&at, &SecretString::from(*v)).expect("seed");
    }
}

/// Fails the pull of `new` at each of its writes, over a store holding `old`.
fn fails_whole_at_each_field(bridge: &str, old: &[(&str, &str)], new: &[(&str, &str)]) {
    for fail_at in 1..=new.len() {
        let store = FailingStore::new(usize::MAX, false);
        seed(&store, bridge, old);
        let before = snapshot(&store, bridge);
        let store = FailingStore {
            fail_at: fail_at + old.len(),
            ..store
        };
        let logins = Logins::default();
        let id = format!("bridge-login:{bridge}:acc-1");
        assert!(
            !logins.apply(&store, &id, &payload(bridge, new)),
            "{fail_at}"
        );
        assert_eq!(snapshot(&store, bridge), before, "{bridge} write {fail_at}");
        assert!(logins.pending(&cfg(bridge, &[])).is_empty(), "{fail_at}");
        let (items, _) = login_items(&store, &cfg(bridge, &["acc-1"]), "00ff");
        if old.is_empty() {
            assert!(items.is_empty(), "{bridge} write {fail_at}");
        }
    }
}

#[test]
fn an_ezviz_pull_failing_at_any_field_leaves_the_store_as_it_was() {
    let new = [
        ("account", "FAKE-USER"),
        ("password", "FAKE-PASS"),
        ("region", "eu"),
    ];
    fails_whole_at_each_field("ezviz", &[], &new);
    let old = [("account", "OLD-USER"), ("password", "OLD-PASS")];
    fails_whole_at_each_field("ezviz", &old, &new);
}

#[test]
fn an_imou_pull_failing_at_any_field_leaves_the_store_as_it_was() {
    let new = [("appId", "FAKE-ID"), ("appSecret", "FAKE-SECRET")];
    fails_whole_at_each_field("imou", &[], &new);
    fails_whole_at_each_field("imou", &[("appId", "OLD-ID")], &new);
}

#[test]
fn a_failed_put_back_is_reported_without_a_value() {
    let store = FailingStore::new(2, true);
    let writes = [
        (
            login_ref("ezviz", "acc-1", "account"),
            Some(SecretString::from("FAKE-USER")),
        ),
        (
            login_ref("ezviz", "acc-1", "password"),
            Some(SecretString::from("FAKE-PASS")),
        ),
    ];
    let err = write_all(&store, &writes).expect_err("fails");
    assert!(matches!(err, LoginWriteError::Rollback));
    let text = format!("{err} {err:?}");
    assert!(!text.contains("FAKE") && !text.contains("acc-1"), "{text}");
}

#[test]
fn a_sign_in_missing_a_needed_field_is_not_pushed_but_counted() {
    let store = InMemorySecretStore::new();
    seed(
        &store,
        "ezviz",
        &[("password", "FAKE-PASS"), ("region", "eu")],
    );
    let (items, partial) = login_items(&store, &cfg("ezviz", &["acc-1"]), "00ff");
    assert!(items.is_empty());
    assert_eq!(partial, 1);
    seed(&store, "ezviz", &[("account", "FAKE-USER")]);
    assert_eq!(
        local_items(&store, &cfg("ezviz", &["acc-1"]), "00ff").len(),
        1
    );

    let imou = InMemorySecretStore::new();
    seed(&imou, "imou", &[("appSecret", "FAKE-SECRET")]);
    let (items, partial) = login_items(&imou, &cfg("imou", &["acc-1"]), "00ff");
    assert!(items.is_empty());
    assert_eq!(partial, 1);
}

#[test]
fn a_pulled_sign_in_missing_a_needed_field_is_not_stored() {
    let store = InMemorySecretStore::new();
    seed(&store, "imou", &[("appSecret", "OLD-SECRET")]);
    let before = snapshot(&store, "imou");
    let logins = Logins::default();
    let pulled = payload("imou", &[("appId", "FAKE-ID")]);
    assert!(!logins.apply(&store, "bridge-login:imou:acc-1", &pulled));
    assert_eq!(snapshot(&store, "imou"), before);
    assert!(logins.pending(&cfg("imou", &[])).is_empty());
}

#[test]
fn a_failed_put_back_of_an_old_value_is_a_rollback_error() {
    let store = FailingStore::new(usize::MAX, false);
    seed(&store, "imou", &[("appId", "OLD-ID")]);
    let store = FailingStore {
        fail_at: 3,
        stuck: true,
        ..store
    };
    let writes = [
        (
            login_ref("imou", "acc-1", "appId"),
            Some(SecretString::from("FAKE-ID")),
        ),
        (
            login_ref("imou", "acc-1", "appSecret"),
            Some(SecretString::from("FAKE-SECRET")),
        ),
    ];
    let err = write_all(&store, &writes).expect_err("fails");
    assert!(matches!(err, LoginWriteError::Rollback));
}

#[test]
fn an_unreadable_field_stops_the_write_before_it_starts() {
    let store = InMemorySecretStore::new();
    store.set_unavailable(true);
    let writes = [(
        login_ref("imou", "acc-1", "appId"),
        Some(SecretString::from("FAKE-ID")),
    )];
    assert!(matches!(
        write_all(&store, &writes),
        Err(LoginWriteError::Read)
    ));
}

#[test]
fn a_pull_whose_put_back_fails_leaves_none_of_its_fields() {
    let store = SetsFailFrom {
        inner: InMemorySecretStore::new(),
        from: 3,
        sets: AtomicUsize::new(0),
    };
    seed(&store, "imou", &[("appId", "OLD-ID")]);
    let new = payload(
        "imou",
        &[("appId", "FAKE-ID"), ("appSecret", "FAKE-SECRET")],
    );
    let logins = Logins::default();
    assert!(!logins.apply(&store, "bridge-login:imou:acc-1", &new));
    assert!(
        snapshot(&store, "imou").iter().all(|(_, v)| v.is_none()),
        "no partial sign-in stays"
    );
    assert!(logins.pending(&cfg("imou", &[])).is_empty());
}
