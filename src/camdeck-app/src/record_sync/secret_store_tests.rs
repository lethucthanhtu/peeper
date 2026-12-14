//! [`Secrets`] against an in-memory credential store. The passwords here are obviously fake.

use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::InMemorySecretStore;

use super::*;

const FAKE: &str = "fake-password-1";

fn cam(id: &str) -> CameraConfig {
    CameraConfig::new(
        DeviceId::new(id),
        "Front door",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.0.2.10",
    )
}

fn setup() -> (Arc<InMemorySecretStore>, Secrets, Config) {
    let store = Arc::new(InMemorySecretStore::new());
    let mut cfg = Config::default();
    cfg.camera.push(cam("lan:aa"));
    (store.clone(), Secrets::new(store), cfg)
}

fn set(store: &InMemorySecretStore, uuid: &str, password: &str) {
    store
        .set(&CredentialRef::lan(uuid), &SecretString::from(password))
        .expect("set");
}

fn get(store: &InMemorySecretStore) -> Option<String> {
    let s = store.get(&CredentialRef::lan("aa")).ok()?;
    Some(s.expose_secret().to_owned())
}

/// A pulled password for `c`.
fn pulled(c: &CameraConfig, password: &str) -> Change {
    let value = SecretValue::new(password).expect("value");
    Change::Upsert {
        kind: RecordKind::Secret,
        local_id: c.id.as_str().to_owned(),
        payload: SecretPayload::of(c, "00ff", value).encode(),
    }
}

#[test]
fn only_stored_passwords_of_cameras_that_do_not_wait_sync() {
    let (store, secrets, mut cfg) = setup();
    assert_eq!(secrets.local(&cfg, &[]).secrets.map(|s| s.len()), Some(0));
    set(&store, "aa", FAKE);
    let local = secrets.local(&cfg, &[]);
    assert_eq!(local.secrets.as_ref().map(Vec::len), Some(1));
    assert!(local.kinds().contains(&RecordKind::Secret));
    cfg.camera[0].needs_secret = true;
    assert_eq!(secrets.local(&cfg, &[]).secrets.map(|s| s.len()), Some(0));
    let fresh = ["lan:aa".to_owned()];
    assert_eq!(
        secrets.local(&cfg, &fresh).secrets.map(|s| s.len()),
        Some(1)
    );
}

#[test]
fn with_the_switch_off_no_password_is_read_or_written() {
    let (store, secrets, mut cfg) = setup();
    set(&store, "aa", FAKE);
    cfg.sync.sync_passwords = false;
    let local = secrets.local(&cfg, &[]);
    assert!(local.secrets.is_none());
    assert!(!local.kinds().contains(&RecordKind::Secret));
    let base = Base::of(&[]);
    assert!(
        secrets
            .apply(&cfg, &[pulled(&cfg.camera[0], "fake-2")], &base)
            .is_empty()
    );
    assert_eq!(get(&store).as_deref(), Some(FAKE));
}

#[test]
fn a_password_is_stored_only_for_the_login_it_was_typed_for() {
    let (store, secrets, mut cfg) = setup();
    let base = Base::of(&[]);
    let mut elsewhere = cfg.camera[0].clone();
    elsewhere.host = "192.0.2.99".into();
    assert!(
        secrets
            .apply(&cfg, &[pulled(&elsewhere, FAKE)], &base)
            .is_empty()
    );
    assert_eq!(get(&store), None);
    let stored = secrets.apply(&cfg, &[pulled(&cfg.camera[0], FAKE)], &base);
    assert_eq!(stored, ["lan:aa"]);
    assert_eq!(get(&store).as_deref(), Some(FAKE));
    cfg.camera.clear();
    let gone = pulled(&cam("lan:aa"), "fake-2");
    assert!(secrets.apply(&cfg, &[gone], &base).is_empty(), "no camera");
}

#[test]
fn a_password_typed_here_during_the_pull_wins() {
    let (store, secrets, cfg) = setup();
    set(&store, "aa", FAKE);
    let base = Base::of(&secrets.local(&cfg, &[]).items());
    set(&store, "aa", "fake-typed");
    let stored = secrets.apply(&cfg, &[pulled(&cfg.camera[0], "fake-2")], &base);
    assert!(stored.is_empty());
    assert_eq!(get(&store).as_deref(), Some("fake-typed"));
}

#[test]
fn a_store_that_fails_syncs_no_password_and_drops_none() {
    let (store, secrets, cfg) = setup();
    set(&store, "aa", FAKE);
    store.set_unavailable(true);
    assert_eq!(secrets.local(&cfg, &[]).secrets.map(|s| s.len()), Some(0));
    let base = Base::of(&[]);
    assert!(
        secrets
            .apply(&cfg, &[pulled(&cfg.camera[0], "fake-2")], &base)
            .is_empty()
    );
}
