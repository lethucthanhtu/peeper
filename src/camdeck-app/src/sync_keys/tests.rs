use super::*;
use camdeck_core::secret::InMemorySecretStore;
use camdeck_sync::memory::{MemoryDirectory, MemoryKeyStore};

fn account() -> Account {
    Account {
        email: "a@b.c".into(),
    }
}

fn device(dir: &Arc<MemoryDirectory>, name: &str) -> DirectoryKeys {
    DirectoryKeys::new(
        dir.clone(),
        Arc::new(MemoryKeyStore::new()),
        name.into(),
        KdfParams::FLOOR,
    )
}

fn first(dir: &Arc<MemoryDirectory>) -> (DirectoryKeys, RecoveryText) {
    let a = device(dir, "desk");
    match a.prepare(&account()).unwrap() {
        KeyOutcome::NewRecovery(code) => (a, code),
        other => panic!("expected a recovery code, got {other:?}"),
    }
}

fn waiting(keys: &DirectoryKeys) -> Option<String> {
    match keys.prepare(&account()).unwrap() {
        KeyOutcome::AwaitingApproval { code, .. } => code,
        other => panic!("expected to wait for approval, got {other:?}"),
    }
}

/// `b` asks, `a` sees the request (and answers it), `b` asks again and now shows the code.
fn code_on_both(a: &DirectoryKeys, b: &DirectoryKeys) -> (String, String) {
    assert_eq!(
        waiting(b),
        None,
        "no code before the old device has answered"
    );
    let view = a.view(&account()).unwrap();
    assert_eq!(view.pending.len(), 1);
    assert_eq!(
        view.pending[0].code, None,
        "the new device has not shown it yet"
    );
    let code = waiting(b).expect("the new device shows the code once answered");
    let view = a.view(&account()).unwrap();
    assert_eq!(view.pending[0].code.as_deref(), Some(code.as_str()));
    (view.pending[0].id.clone(), code)
}

fn other_id(view: &KeyView) -> String {
    view.devices
        .iter()
        .find(|d| !d.this_device)
        .map(|d| d.id.clone())
        .unwrap()
}

#[test]
fn forget_all_local_deletes_every_sync_entry_without_touching_the_network() {
    let dir = Arc::new(MemoryDirectory::new());
    let secrets = Arc::new(InMemorySecretStore::new());
    let dk = DirectoryKeys::new(
        dir.clone(),
        Arc::new(SecretStoreKeys::new(secrets.clone())),
        "desk".into(),
        KdfParams::FLOOR,
    );
    assert!(matches!(
        dk.prepare(&account()),
        Ok(KeyOutcome::NewRecovery(_))
    ));
    let listed = dk.view(&account()).unwrap();
    dk.save_devices_seen(&account(), &ids_of(&listed));
    let names = [
        DEVICE_ID_NAME,
        keys::KEYRING_NAME,
        keys::DEVICE_SECRET_NAME,
        keys::ACCOUNT_PIN_NAME,
        devices::DEVICES_SEEN_NAME,
    ];
    let held = |name: &str| {
        secrets
            .get(&CredentialRef::new(format!("{REF_PREFIX}{name}")))
            .is_ok()
    };
    assert!(names.iter().all(|n| held(n)), "the account left entries");

    dk.forget_all_local();
    assert!(
        ![
            DEVICE_ID_NAME,
            keys::KEYRING_NAME,
            keys::DEVICE_SECRET_NAME,
            keys::ACCOUNT_PIN_NAME,
            keys::PAIR_NONCE_NAME,
            keys::PAIR_APPROVER_NAME,
            keys::PAIR_CONFIRMED_NAME,
            devices::DEVICES_SEEN_NAME,
        ]
        .iter()
        .any(|n| held(n)),
        "everything under camdeck-sync/ is gone"
    );
    // Doing it again, with nothing left, is fine and creates nothing.
    dk.forget_all_local();
    assert!(!held(DEVICE_ID_NAME));
}

#[test]
fn the_first_device_creates_the_key_and_shows_a_recovery_code_once() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, code) = first(&dir);
    assert!(RecoveryCode::parse(code.reveal()).is_ok());
    assert_eq!(a.prepare(&account()), Ok(KeyOutcome::Ready));
    let view = a.view(&account()).unwrap();
    assert_eq!(view.devices.len(), 1);
    assert!(view.devices[0].this_device);
    assert_eq!(view.devices[0].name, "desk");
}

#[test]
fn a_new_device_is_approved_from_the_old_one_after_matching_the_code() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    let b = device(&dir, "laptop");
    let (id, code) = code_on_both(&a, &b);
    assert_eq!(
        waiting(&b),
        Some(code.clone()),
        "asking again keeps the same code"
    );
    assert_eq!(a.view(&account()).unwrap().pending[0].name, "laptop");
    assert_eq!(
        a.act(&account(), &KeyAction::Approve(id)),
        Ok(KeyDone::Approved)
    );
    assert_eq!(
        b.prepare(&account()),
        Ok(KeyOutcome::AwaitingApproval {
            code: Some(code),
            confirmed: false
        }),
        "approved, but this PC has not compared the codes yet"
    );
    assert_eq!(
        b.act(&account(), &KeyAction::ConfirmPairing),
        Ok(KeyDone::PairingConfirmed)
    );
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    let view = b.view(&account()).unwrap();
    assert_eq!(view.devices.len(), 2);
    assert!(view.devices[0].this_device, "this PC is listed first");
    assert!(view.pending.is_empty());
}

#[test]
fn a_denied_device_keeps_waiting_for_a_new_request() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    let b = device(&dir, "laptop");
    waiting(&b);
    let id = a.view(&account()).unwrap().pending[0].id.clone();
    assert_eq!(a.act(&account(), &KeyAction::Deny(id)), Ok(KeyDone::Denied));
    assert!(a.view(&account()).unwrap().pending.is_empty());
    waiting(&b);
}

#[test]
fn the_recovery_code_unlocks_a_device_when_no_other_is_left() {
    let dir = Arc::new(MemoryDirectory::new());
    let (_a, code) = first(&dir);
    let c = device(&dir, "new pc");
    waiting(&c);
    let wrong = SecretString::from("not a code".to_owned());
    assert_eq!(
        c.act(&account(), &KeyAction::Recover(wrong)),
        Err(SyncError::BadRecoveryCode)
    );
    let other = RecoveryCode::generate().unwrap();
    let other = SecretString::from(other.display().as_str().to_owned());
    assert_eq!(
        c.act(&account(), &KeyAction::Recover(other)),
        Err(SyncError::BadRecoveryCode),
        "a well-formed but wrong code"
    );
    let right = SecretString::from(code.reveal().to_owned());
    assert_eq!(
        c.act(&account(), &KeyAction::Recover(right)),
        Ok(KeyDone::Recovered)
    );
    assert_eq!(c.prepare(&account()), Ok(KeyOutcome::Ready));
}

#[test]
fn a_regenerated_recovery_code_replaces_the_old_one() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, old) = first(&dir);
    let new = match a.act(&account(), &KeyAction::RegenerateRecovery) {
        Ok(KeyDone::NewRecovery(code)) => code,
        other => panic!("expected a new code, got {other:?}"),
    };
    assert_ne!(new, old);
    let c = device(&dir, "new pc");
    waiting(&c);
    let old = SecretString::from(old.reveal().to_owned());
    assert_eq!(
        c.act(&account(), &KeyAction::Recover(old)),
        Err(SyncError::BadRecoveryCode)
    );
    let new = SecretString::from(new.reveal().to_owned());
    assert_eq!(
        c.act(&account(), &KeyAction::Recover(new)),
        Ok(KeyDone::Recovered)
    );
}

#[test]
fn a_removed_device_is_gone_and_the_last_one_stays() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    let b = device(&dir, "laptop");
    let (id, _) = code_on_both(&a, &b);
    a.act(&account(), &KeyAction::Approve(id)).unwrap();
    b.act(&account(), &KeyAction::ConfirmPairing).unwrap();
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    let b_id = other_id(&a.view(&account()).unwrap());
    let new = match a.act(&account(), &KeyAction::Remove(b_id)) {
        Ok(KeyDone::NewRecovery(code)) => code,
        other => panic!("removing shows a new recovery code, got {other:?}"),
    };
    assert!(!new.reveal().is_empty());
    let view = a.view(&account()).unwrap();
    assert_eq!(view.devices.len(), 1);
    let me = view.devices[0].id.clone();
    assert_eq!(
        a.act(&account(), &KeyAction::Remove(me)),
        Err(SyncError::LastDevice)
    );
}

#[test]
fn an_unreachable_directory_is_a_network_error() {
    let dir = Arc::new(MemoryDirectory::new());
    let b = device(&dir, "laptop");
    dir.set_failing(true);
    assert_eq!(b.prepare(&account()), Err(SyncError::Network));
    dir.set_failing(false);
    let (a, _) = first(&dir);
    dir.set_failing(true);
    assert_eq!(a.view(&account()), Err(SyncError::Network));
    assert_eq!(
        a.act(&account(), &KeyAction::RegenerateRecovery),
        Err(SyncError::Network)
    );
}

#[test]
fn sign_out_forgets_the_keyring_and_this_pc_comes_back_while_it_is_still_listed() {
    let dir = Arc::new(MemoryDirectory::new());
    let store = Arc::new(MemoryKeyStore::new());
    let a = DirectoryKeys::new(dir.clone(), store.clone(), "desk".into(), KdfParams::FLOOR);
    a.prepare(&account()).unwrap();
    let id = store.load(DEVICE_ID_NAME).unwrap().unwrap();
    a.forget_local();
    assert!(
        store
            .load(camdeck_sync::keys::KEYRING_NAME)
            .unwrap()
            .is_none()
    );
    assert_eq!(store.load(DEVICE_ID_NAME).unwrap().unwrap(), id);
    assert_eq!(
        a.prepare(&account()),
        Ok(KeyOutcome::Ready),
        "the directory still holds this PC's wrap"
    );
}

#[test]
fn the_secret_store_adapter_round_trips_bytes_under_its_own_prefix() {
    let inner = Arc::new(InMemorySecretStore::new());
    let keys = SecretStoreKeys::new(inner.clone());
    assert!(keys.load("sync/keyring").unwrap().is_none());
    keys.save("sync/keyring", &[0, 1, 254, 255]).unwrap();
    assert_eq!(
        &*keys.load("sync/keyring").unwrap().unwrap(),
        &[0, 1, 254, 255]
    );
    assert!(
        inner
            .get(&CredentialRef::new("camdeck-sync/sync/keyring"))
            .is_ok()
    );
    keys.delete("sync/keyring");
    keys.delete("sync/keyring");
    assert!(keys.load("sync/keyring").unwrap().is_none());
    assert_eq!(
        keys.save("big", &vec![7; MAX_SECRET_BYTES]),
        Err(KeyError::Store),
        "too large for Credential Manager"
    );
}

#[test]
fn the_whole_flow_runs_over_the_secret_store_adapter() {
    let dir = Arc::new(MemoryDirectory::new());
    let store = Arc::new(SecretStoreKeys::new(Arc::new(InMemorySecretStore::new())));
    let a = DirectoryKeys::new(dir, store, "desk".into(), KdfParams::FLOOR);
    assert!(matches!(
        a.prepare(&account()),
        Ok(KeyOutcome::NewRecovery(_))
    ));
    assert_eq!(a.prepare(&account()), Ok(KeyOutcome::Ready));
}

/// A secret store that cannot be read at all (locked, broken, access denied).
struct BrokenStore;

impl SecretStore for BrokenStore {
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
fn an_unreadable_store_is_an_error_and_never_starts_first_setup() {
    let keys = SecretStoreKeys::new(Arc::new(BrokenStore));
    assert_eq!(keys.load("sync/keyring"), Err(KeyError::Store));
    let inner = Arc::new(InMemorySecretStore::new());
    inner
        .set(
            &CredentialRef::new("camdeck-sync/sync/keyring"),
            &SecretString::from("not hex".to_owned()),
        )
        .unwrap();
    assert_eq!(
        SecretStoreKeys::new(inner).load("sync/keyring"),
        Err(KeyError::Store),
        "an entry that is not ours is not \"nothing saved\""
    );
    let dir = Arc::new(MemoryDirectory::new());
    let a = DirectoryKeys::new(
        dir.clone(),
        Arc::new(SecretStoreKeys::new(Arc::new(BrokenStore))),
        "desk".into(),
        KdfParams::FLOOR,
    );
    assert!(a.prepare(&account()).is_err());
    let (b, _) = first(&dir);
    assert_eq!(
        b.view(&account()).unwrap().devices.len(),
        1,
        "the broken device created no account key of its own"
    );
}

#[test]
fn the_device_name_is_never_empty() {
    assert!(!this_device_name().is_empty());
}

#[test]
fn device_names_lose_hidden_characters_and_are_capped() {
    assert_eq!(clean_device_name("  desk \t PC\n"), "desk PC");
    assert_eq!(
        clean_device_name("evil\u{202E}gpj.exe\u{200B}\u{0007}"),
        "evilgpj.exe"
    );
    assert_eq!(clean_device_name("\u{2066}\u{FEFF}\u{061C}"), "");
    let long = "x".repeat(500);
    assert_eq!(
        clean_device_name(&long).chars().count(),
        MAX_DEVICE_NAME_CHARS
    );
    let wide = "é".repeat(100);
    assert_eq!(
        clean_device_name(&wide).chars().count(),
        MAX_DEVICE_NAME_CHARS,
        "the cap counts characters, not bytes"
    );
}

#[test]
fn names_from_the_directory_are_cleaned_before_they_are_shown() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    let b = device(&dir, "lap\u{202E}top\u{0000}");
    waiting(&b);
    assert_eq!(a.view(&account()).unwrap().pending[0].name, "laptop");
}

#[test]
fn a_device_added_while_this_pc_was_closed_is_named_on_the_next_list() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    assert_eq!(
        a.devices_seen(&account()),
        None,
        "the first list ever has nothing to compare to"
    );
    let first_view = a.view(&account()).unwrap();
    assert_eq!(
        a.devices_seen(&account()),
        None,
        "fetching a list does not mark it as seen"
    );
    a.save_devices_seen(&account(), &ids_of(&first_view));
    let saved = a.devices_seen(&account()).expect("the list was saved");
    assert_eq!(saved.len(), 1);

    // The PC is closed; a laptop is paired from another session of the same store.
    let b = device(&dir, "laptop");
    let (id, _) = code_on_both(&a, &b);
    a.act(&account(), &KeyAction::Approve(id)).unwrap();

    assert_eq!(
        a.devices_seen(&account()),
        Some(saved.clone()),
        "reading does not change what was saved"
    );
    let view = a.view(&account()).unwrap();
    let notice = crate::sync_flow::DeviceNotice::added_since(&saved, &view).unwrap();
    assert_eq!(notice.added, vec!["laptop".to_owned()]);
    assert!(notice.removed.is_empty());
    assert_eq!(
        a.devices_seen(&account()),
        Some(saved),
        "the new list stays unsaved until the user has seen it"
    );
}

fn ids_of(view: &crate::sync_flow::KeyView) -> Vec<String> {
    view.devices.iter().map(|d| d.id.clone()).collect()
}

#[test]
fn a_list_over_the_cap_saves_nothing_so_no_id_is_reported_as_added_every_session() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    a.save_devices_seen(&account(), &["x".to_owned()]);
    assert!(a.devices_seen(&account()).is_some());
    let many: Vec<String> = (0..31).map(|i| format!("id{i}")).collect();
    a.save_devices_seen(&account(), &many);
    assert_eq!(a.devices_seen(&account()), None);
}

#[test]
fn the_saved_device_list_belongs_to_one_account() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    let v = a.view(&account()).unwrap();
    a.save_devices_seen(&account(), &ids_of(&v));
    let other = Account {
        email: "other@b.c".into(),
    };
    assert_eq!(a.devices_seen(&other), None);
    let same = Account {
        email: " A@B.C ".into(),
    };
    assert!(
        a.devices_seen(&same).is_some(),
        "email case and spaces do not matter"
    );
}
