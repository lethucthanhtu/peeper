//! Cloud camera verification codes as `secret` records. Every code here is obviously fake.

use std::sync::Arc;

use camdeck_config::model::{AccountMeta, BridgeConfig, CameraConfig};
use camdeck_core::ids::{CredentialRef, PresetKey, ProviderId};
use camdeck_core::secret::InMemorySecretStore;
use camdeck_sync::records::merge::{Change, Codec};

use super::*;
use crate::cloud::diag::tests::capture;
use crate::record_sync::bridge_login::{BridgeLoginPayload, login_ref};
use crate::record_sync::guard::Base;
use crate::record_sync::secret::{RoundCodec, SecretPayload};
use crate::record_sync::secret_store::Secrets;

const CAM: &str = "bridge:ezviz:FAKESER1";
const CODE: &str = "FAKE-CODE-1";

fn cloud_cam(id: &str) -> CameraConfig {
    CameraConfig::new(
        DeviceId::new(id),
        "Gate",
        ProviderId::new("bridge:ezviz"),
        PresetKey::new("generic"),
        "",
    )
}

fn setup() -> (Arc<InMemorySecretStore>, Secrets, Config) {
    let store = Arc::new(InMemorySecretStore::new());
    let mut cfg = Config::default();
    cfg.camera.push(cloud_cam(CAM));
    let accounts = vec![AccountMeta {
        account_id: "ezv-0123456789ab".into(),
        display_name: None,
        credential_refs: Vec::new(),
    }];
    let bridge = BridgeConfig {
        enabled: true,
        accounts,
    };
    cfg.bridges.insert("ezviz".into(), bridge);
    (store.clone(), Secrets::new(store), cfg)
}

fn set(store: &InMemorySecretStore, at: &CredentialRef, value: &str) {
    store.set(at, &SecretString::from(value)).expect("set");
}

fn key_of(store: &InMemorySecretStore, id: &str) -> Option<String> {
    let s = store.get(&device_key_ref(&DeviceId::new(id))).ok()?;
    Some(s.expose_secret().to_owned())
}

fn payload(id: &str, code: &str) -> Vec<u8> {
    let value = SecretValue::new(code).expect("value");
    DeviceKeyPayload::of(&DeviceId::new(id), "00ff", value).encode()
}

fn pulled(id: &str, code: &str) -> Change {
    Change::Upsert {
        kind: RecordKind::Secret,
        local_id: format!("{ID_PREFIX}{id}"),
        payload: payload(id, code),
    }
}

#[test]
fn only_plain_cloud_camera_ids_are_allowed() {
    assert!(camera_id(CAM).is_some());
    assert_eq!(
        device_key_ref(&camera_id(CAM).expect("id")).as_str(),
        "device-key/bridge/ezviz/FAKESER1"
    );
    let long = format!("bridge:ezviz:{}", "a".repeat(257));
    for bad in [
        "lan:aa",
        "sync",
        "bridge:ezviz",
        "bridge:ezviz:",
        "bridge::FAKESER1",
        "bridge:ezviz:a:b",
        "bridge:ezviz:a/b",
        "bridge:ezviz:a\nb",
        long.as_str(),
    ] {
        assert!(camera_id(bad).is_none(), "{bad:?} must be refused");
    }
}

#[test]
fn a_payload_round_trips_and_never_prints_its_code() {
    let bytes = payload(CAM, CODE);
    let p = DeviceKeyPayload::decode(&bytes).expect("decode");
    assert_eq!(p.local_id(), format!("device-key:{CAM}"));
    assert_eq!(p.value.expose(), CODE);
    assert!(!format!("{p:?}").contains(CODE));
    let other = DeviceKeyPayload::decode(&payload(CAM, CODE)).expect("decode");
    assert!(p.same(&other));
    let mut wrong = serde_json::from_slice::<serde_json::Value>(&bytes).expect("json");
    wrong["camera"] = "bridge:ezviz:a/b".into();
    assert!(DeviceKeyPayload::decode(wrong.to_string().as_bytes()).is_none());
    let huge = format!(
        r#"{{"schema":1,"kind":"device_key","camera":"{CAM}","salt":"00","value":"{}"}}"#,
        "x".repeat(4096)
    );
    assert!(DeviceKeyPayload::decode(huge.as_bytes()).is_none());
}

/// What a build before device keys maps a secret payload to: its `RoundCodec::local_id` tried
/// a cloud sign-in, then a camera password. `None` puts the record in `unreadable` (the merge
/// skips it without an error).
fn old_local_id(payload: &[u8]) -> Option<String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    #[allow(dead_code)]
    enum OldKind {
        LanPassword,
        BridgeLogin,
    }
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct OldPayload {
        kind: OldKind,
    }
    serde_json::from_slice::<OldPayload>(payload).ok()?;
    let login = BridgeLoginPayload::decode(payload).map(|p| p.local_id());
    login.or_else(|| SecretPayload::decode(payload).map(|p| p.camera))
}

#[test]
fn an_older_build_skips_a_device_key() {
    assert_eq!(old_local_id(&payload(CAM, CODE)), None);
}

#[test]
fn this_build_maps_a_device_key_and_ignores_its_salt() {
    let cfg = Config::default();
    let codec = RoundCodec { cfg: &cfg };
    let a = payload(CAM, CODE);
    let id = codec.local_id(RecordKind::Secret, &a);
    assert_eq!(id, Some(format!("device-key:{CAM}")));
    let value = SecretValue::new(CODE).expect("value");
    let b = DeviceKeyPayload::of(&DeviceId::new(CAM), "11ee", value).encode();
    assert!(
        codec.same(RecordKind::Secret, &a, &b),
        "salts differ per device"
    );
    assert!(!codec.same(RecordKind::Secret, &a, &payload(CAM, "FAKE-CODE-2")));
}

#[test]
fn other_secret_kinds_are_not_device_keys() {
    let mut lan = Config::default();
    lan.camera.push(CameraConfig::new(
        DeviceId::new("lan:aa"),
        "Door",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.0.2.10",
    ));
    let value = SecretValue::new(CODE).expect("value");
    let password = SecretPayload::of(&lan.camera[0], "00ff", value).encode();
    assert!(DeviceKeyPayload::decode(&password).is_none());
}

#[test]
fn a_stored_code_is_sealed_and_no_token_leaves_the_device() {
    let (store, secrets, cfg) = setup();
    set(&store, &device_key_ref(&DeviceId::new(CAM)), CODE);
    set(
        &store,
        &CredentialRef::new("sync/device-key"),
        "FAKE-SYNC-KEY",
    );
    let tokens = [
        "sessionId",
        "refreshSessionId",
        "accessToken",
        "tokenExpiresAt",
        "featureCode",
        "apiDomain",
        "smsCode",
        "captcha",
    ];
    for (i, field) in tokens.iter().enumerate() {
        let value = format!("FAKE-TOKEN-{i}");
        set(&store, &login_ref("ezviz", "acct", field), &value);
        set(
            &store,
            &CredentialRef::new(format!("bridge/ezviz/{field}")),
            &value,
        );
    }
    let (items, logs) = capture(|| secrets.local(&cfg, &[]).secrets.expect("on"));
    assert_eq!(items.len(), 1, "only the code syncs");
    assert_eq!(items[0].local_id, format!("device-key:{CAM}"));
    let text = String::from_utf8_lossy(&items[0].payload).into_owned();
    assert!(text.contains(CODE), "the code is in the sealed payload");
    assert!(!text.contains("FAKE-SYNC-KEY"));
    for (i, field) in tokens.iter().enumerate() {
        assert!(!text.contains(field), "{field} must stay on the device");
        assert!(!text.contains(&format!("FAKE-TOKEN-{i}")));
    }
    assert!(!logs.contains(CODE), "no code in the logs");
}

#[test]
fn a_pulled_code_is_stored_under_its_device_key_ref() {
    let (store, secrets, cfg) = setup();
    let stored = secrets.apply(&cfg, &[pulled(CAM, CODE)], &Base::unguarded());
    assert_eq!(stored, [format!("device-key:{CAM}")]);
    assert_eq!(key_of(&store, CAM).as_deref(), Some(CODE));
    assert!(secrets.take_stored().is_empty(), "not a LAN password");
}

#[test]
fn a_code_typed_here_during_the_pull_is_kept() {
    let (store, secrets, cfg) = setup();
    let at = device_key_ref(&DeviceId::new(CAM));
    set(&store, &at, "FAKE-OLD");
    let base = Base::of(&secrets.local(&cfg, &[]).secrets.expect("on"));
    set(&store, &at, "FAKE-TYPED");
    assert!(secrets.apply(&cfg, &[pulled(CAM, CODE)], &base).is_empty());
    assert_eq!(key_of(&store, CAM).as_deref(), Some("FAKE-TYPED"));
}

#[test]
fn a_malformed_pulled_code_is_skipped() {
    let (store, _, cfg) = setup();
    let id = format!("{ID_PREFIX}{CAM}");
    let other = "device-key:bridge:ezviz:OTHER";
    assert!(!apply(&*store, &cfg, other, &payload(CAM, CODE)));
    assert!(!apply(&*store, &cfg, &id, b"not json"));
    assert!(!apply(&*store, &cfg, &id, &payload("lan:aa", CODE)));
    assert_eq!(key_of(&store, CAM), None);
}

#[test]
fn with_password_sync_off_no_code_moves() {
    let (store, secrets, mut cfg) = setup();
    cfg.sync.sync_passwords = false;
    set(&store, &device_key_ref(&DeviceId::new(CAM)), "FAKE-LOCAL");
    assert!(secrets.local(&cfg, &[]).secrets.is_none());
    assert!(
        secrets
            .apply(&cfg, &[pulled(CAM, CODE)], &Base::unguarded())
            .is_empty()
    );
    assert_eq!(key_of(&store, CAM).as_deref(), Some("FAKE-LOCAL"));
}

#[test]
fn a_code_for_a_camera_no_listed_account_owns_is_not_stored() {
    let (store, secrets, mut cfg) = setup();
    let other = "bridge:ezviz:FAKESER2";
    let held = [pulled(other, CODE)];
    assert!(
        secrets.apply(&cfg, &held, &Base::unguarded()).is_empty(),
        "camera not listed"
    );
    assert_eq!(key_of(&store, other), None);
    cfg.bridges.clear();
    let held = [pulled(CAM, CODE)];
    assert!(
        secrets.apply(&cfg, &held, &Base::unguarded()).is_empty(),
        "no account"
    );
    assert_eq!(key_of(&store, CAM), None);
}

#[test]
fn forgetting_pulled_codes_removes_them_and_keeps_codes_typed_here() {
    let (store, secrets, mut cfg) = setup();
    let typed = "bridge:ezviz:FAKESER3";
    cfg.camera.push(cloud_cam(typed));
    set(&store, &device_key_ref(&DeviceId::new(typed)), "FAKE-TYPED");
    assert_eq!(
        secrets
            .apply(&cfg, &[pulled(CAM, CODE)], &Base::unguarded())
            .len(),
        1
    );
    forget_pulled(&*store);
    assert_eq!(key_of(&store, CAM), None);
    assert_eq!(key_of(&store, typed).as_deref(), Some("FAKE-TYPED"));
    forget_pulled(&*store);
    assert_eq!(
        key_of(&store, typed).as_deref(),
        Some("FAKE-TYPED"),
        "the list was emptied"
    );
}

/// Refuses `set` of the `set` ref and `get` of the `get` ref, and keeps everything else.
struct Refusing {
    inner: InMemorySecretStore,
    set: Option<CredentialRef>,
    get: Option<CredentialRef>,
}

impl Refusing {
    fn new(set: Option<CredentialRef>, get: Option<CredentialRef>) -> Self {
        let inner = InMemorySecretStore::new();
        Self { inner, set, get }
    }
}

impl SecretStore for Refusing {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
        if self.get.as_ref() == Some(r) {
            return Err(SecretError::Unavailable("fake".into()));
        }
        self.inner.get(r)
    }
    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
        if self.set.as_ref() == Some(r) {
            return Err(SecretError::Unavailable("fake".into()));
        }
        self.inner.set(r, s)
    }
    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
        self.inner.delete(r)
    }
}

fn key_ref() -> CredentialRef {
    device_key_ref(&DeviceId::new(CAM))
}

fn apply_cam(store: &dyn SecretStore, cfg: &Config) -> bool {
    apply(
        store,
        cfg,
        &format!("{ID_PREFIX}{CAM}"),
        &payload(CAM, CODE),
    )
}

#[test]
fn a_code_is_not_stored_when_its_forget_list_cannot_be_saved() {
    let (_, _, cfg) = setup();
    let store = Refusing::new(Some(pulled_ref()), None);
    assert!(!apply_cam(&store, &cfg));
    assert!(store.inner.get(&key_ref()).is_err());
}

#[test]
fn a_failed_pull_over_a_code_typed_here_does_not_claim_it() {
    let (_, _, cfg) = setup();
    let store = Refusing::new(Some(key_ref()), None);
    set(&store.inner, &key_ref(), "FAKE-TYPED");
    assert!(!apply_cam(&store, &cfg));
    forget_pulled(&store);
    assert_eq!(key_of(&store.inner, CAM).as_deref(), Some("FAKE-TYPED"));
}

#[test]
fn a_failed_pull_into_an_empty_ref_claims_nothing() {
    let (_, _, cfg) = setup();
    let store = Refusing::new(Some(key_ref()), None);
    assert!(!apply_cam(&store, &cfg));
    assert_eq!(
        store.inner.get(&pulled_ref()).err(),
        Some(SecretError::NotFound)
    );
}

#[test]
fn a_pull_over_a_code_typed_here_is_not_forgotten_as_pulled() {
    let (store, _, cfg) = setup();
    set(&store, &key_ref(), "FAKE-TYPED");
    assert!(apply_cam(&*store, &cfg));
    assert_eq!(key_of(&store, CAM).as_deref(), Some(CODE));
    forget_pulled(&*store);
    assert_eq!(
        key_of(&store, CAM).as_deref(),
        Some(CODE),
        "still this device's"
    );
}

#[test]
fn an_unreadable_list_is_not_taken_for_an_empty_one() {
    let (_, _, cfg) = setup();
    let store = Refusing::new(None, Some(pulled_ref()));
    set(&store.inner, &pulled_ref(), CAM);
    set(&store.inner, &key_ref(), "FAKE-PULLED");
    forget_pulled(&store);
    assert!(store.inner.get(&pulled_ref()).is_ok(), "the list stays");
    assert_eq!(key_of(&store.inner, CAM).as_deref(), Some("FAKE-PULLED"));
    assert!(!apply_cam(&store, &cfg), "the list would be overwritten");
    assert_eq!(key_of(&store.inner, CAM).as_deref(), Some("FAKE-PULLED"));
}

#[test]
fn a_code_typed_after_a_pull_survives_forgetting_pulled_codes() {
    let (store, secrets, mut cfg) = setup();
    let other = "bridge:ezviz:FAKESER4";
    cfg.camera.push(cloud_cam(other));
    let held = [pulled(CAM, CODE), pulled(other, "FAKE-CODE-4")];
    assert_eq!(secrets.apply(&cfg, &held, &Base::unguarded()).len(), 2);
    let typed = SecretString::from("FAKE-TYPED");
    set_typed(&*store, &DeviceId::new(CAM), &typed).expect("typed");
    forget_pulled(&*store);
    assert_eq!(key_of(&store, CAM).as_deref(), Some("FAKE-TYPED"));
    assert_eq!(key_of(&store, other), None, "still pulled only");
}

#[test]
fn typing_a_code_stores_it_even_when_the_list_cannot_be_read() {
    let store = Refusing::new(None, Some(pulled_ref()));
    let typed = SecretString::from("FAKE-TYPED");
    set_typed(&store, &DeviceId::new(CAM), &typed).expect("typed");
    assert_eq!(key_of(&store.inner, CAM).as_deref(), Some("FAKE-TYPED"));
}

#[test]
fn typing_the_last_pulled_code_removes_the_list() {
    let (store, secrets, cfg) = setup();
    let held = [pulled(CAM, CODE)];
    assert_eq!(secrets.apply(&cfg, &held, &Base::unguarded()).len(), 1);
    let typed = SecretString::from("FAKE-TYPED");
    set_typed(&*store, &DeviceId::new(CAM), &typed).expect("typed");
    assert!(matches!(
        store.get(&pulled_ref()),
        Err(SecretError::NotFound)
    ));
}
