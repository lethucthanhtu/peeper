use std::sync::Arc;

use camdeck_core::secret::InMemorySecretStore;
use secrecy::ExposeSecret as _;

use super::*;
use crate::cloud::auth;
use crate::cloud::mock::MockSupabase;
use crate::cloud::session::Sessions;

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

fn secret(s: &str) -> SecretString {
    SecretString::from(s.to_owned())
}

fn r(name: &str) -> CredentialRef {
    CredentialRef::new(name)
}

fn sign_in(mock: &Arc<MockSupabase>, store: Arc<dyn SecretStore>) {
    let s = Sessions::new(mock.clone(), store);
    let code = mock.issue_code(VERIFIER);
    let t = auth::exchange(s.http(), &code, VERIFIER, s.now()).expect("exchange");
    s.begin(t).expect("begin");
}

fn restores(mock: &Arc<MockSupabase>, store: Arc<dyn SecretStore>) -> bool {
    Sessions::new(mock.clone(), store).restore().is_some()
}

#[test]
fn two_data_folders_do_not_share_a_session() {
    let os: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let a = tempfile::tempdir().expect("dir");
    let b = tempfile::tempdir().expect("dir");
    let first = sync_secrets(os.clone(), a.path(), true).expect("first");
    let second = sync_secrets(os.clone(), b.path(), false).expect("second");
    let mock = Arc::new(MockSupabase::new());

    sign_in(&mock, first.clone());
    assert!(restores(&mock, first.clone()));
    assert!(
        !restores(&mock, second),
        "the other folder starts signed out"
    );
    assert!(
        matches!(os.get(&r(SESSION_REF)), Err(SecretError::NotFound)),
        "nothing is written under the global name"
    );
    // Starting the first folder again finds its own session.
    let again = sync_secrets(os, a.path(), true).expect("again");
    assert!(restores(&mock, again));
}

#[test]
fn the_profile_id_is_random_and_kept_in_the_folder() {
    let a = tempfile::tempdir().expect("dir");
    let b = tempfile::tempdir().expect("dir");
    let id = profile_id(a.path()).expect("id");
    assert!(uuid::Uuid::try_parse(&id).is_ok());
    assert_eq!(profile_id(a.path()).expect("again"), id);
    assert_ne!(profile_id(b.path()).expect("other"), id);
    let path = a.path().to_string_lossy().to_lowercase();
    assert!(!path.contains(&id) && !id.contains(&path));
}

#[test]
fn a_damaged_profile_id_is_an_error_not_a_new_profile() {
    let a = tempfile::tempdir().expect("dir");
    std::fs::write(a.path().join(PROFILE_ID_FILE), "not an id").expect("write");
    let err = profile_id(a.path()).expect_err("damaged");
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    let os: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    assert!(sync_secrets(os, a.path(), true).is_err());
}

#[test]
fn only_sync_credentials_are_kept_per_profile() {
    let os: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let p = ProfileSecrets::new(os.clone(), "p1".to_owned());
    p.set(&r("camdeck-sync/sync/keyring"), &secret("k"))
        .expect("set");
    p.set(&r("lan/cam-1"), &secret("pw")).expect("set");
    let held = |name: &str| os.get(&r(name)).map(|s| s.expose_secret().to_owned());
    assert_eq!(held("camdeck-sync/p1/sync/keyring").as_deref(), Ok("k"));
    assert_eq!(held("lan/cam-1").as_deref(), Ok("pw"));
    assert!(held("camdeck-sync/sync/keyring").is_err());
    p.delete(&r("camdeck-sync/sync/keyring")).expect("delete");
    assert!(held("camdeck-sync/p1/sync/keyring").is_err());
}

#[test]
fn the_default_folder_takes_over_the_old_global_entries_once() {
    let os: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let mock = Arc::new(MockSupabase::new());
    sign_in(&mock, os.clone()); // an older version wrote the session globally
    os.set(&r("camdeck-sync/sync/keyring"), &secret("ring"))
        .expect("set");
    let home = tempfile::tempdir().expect("dir");
    let other = tempfile::tempdir().expect("dir");

    let isolated = sync_secrets(os.clone(), other.path(), false).expect("isolated");
    assert!(!restores(&mock, isolated), "a separate folder never adopts");
    assert!(
        os.get(&r(SESSION_REF)).is_ok(),
        "and leaves the old entry alone"
    );

    let default = sync_secrets(os.clone(), home.path(), true).expect("default");
    assert!(restores(&mock, default.clone()));
    assert_eq!(
        default
            .get(&r("camdeck-sync/sync/keyring"))
            .map(|s| s.expose_secret().to_owned())
            .as_deref(),
        Ok("ring")
    );
    assert!(os.get(&r(SESSION_REF)).is_err(), "the global entry is gone");
    assert!(os.get(&r("camdeck-sync/sync/keyring")).is_err());
}

#[test]
fn adoption_never_overwrites_what_the_profile_already_has() {
    let os: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let p = ProfileSecrets::new(os.clone(), "p1".to_owned());
    p.set(&r("camdeck-sync/sync/keyring"), &secret("mine"))
        .expect("set");
    os.set(&r("camdeck-sync/sync/keyring"), &secret("old"))
        .expect("set");
    assert_eq!(adopt_global(os.as_ref(), &p), 0);
    let mine = p.get(&r("camdeck-sync/sync/keyring")).expect("get");
    assert_eq!(mine.expose_secret(), "mine");
    assert!(os.get(&r("camdeck-sync/sync/keyring")).is_ok());
}
