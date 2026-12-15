//! The bridge sign-in payload, its allow-list and its store side. Every value here is fake.

use std::sync::Arc;

use camdeck_config::model::{AccountMeta, BridgeConfig, Config};
use camdeck_core::secret::{InMemorySecretStore, SecretStore, SecretString};
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::Change;
use secrecy::ExposeSecret;

use super::*;
use crate::record_sync::guard::Base;
use crate::record_sync::secret::{RoundCodec, SecretPayload};
use crate::record_sync::secret_store::Secrets;
use camdeck_sync::records::merge::Codec;

const USER: &str = "fake-user";
const PASSWORD: &str = "FAKE-PASSWORD";

fn ezviz_json(extra: &str) -> Vec<u8> {
    format!(
        r#"{{"schema":1,"kind":"bridge_login","bridge":"ezviz","account":"acc-1","label":"Home",
        "salt":"00ff","fields":{{"account":"{USER}","password":"{PASSWORD}"{extra}}}}}"#
    )
    .into_bytes()
}

fn cfg_with(sync: bool, accounts: &[&str]) -> Config {
    let mut cfg = Config::default();
    cfg.sync.sync_passwords = sync;
    let accounts = accounts
        .iter()
        .map(|a| AccountMeta {
            account_id: (*a).to_owned(),
            display_name: Some("Home".into()),
            credential_refs: Vec::new(),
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
fn ids_and_refs_have_their_documented_shape() {
    assert_eq!(local_id("ezviz", "acc-1"), "bridge-login:ezviz:acc-1");
    assert_eq!(
        login_ref("imou", "acc-2", "appSecret").as_str(),
        "bridge-login/imou/acc-2/appSecret"
    );
    assert_eq!(allowed_fields("ezviz"), ["account", "password", "region"]);
    assert_eq!(allowed_fields("imou"), ["appId", "appSecret"]);
    assert!(allowed_fields("other").is_empty());
}

#[test]
fn the_codec_round_trips() {
    let p = BridgeLoginPayload::decode(&ezviz_json(r#","region":"eu""#)).expect("decode");
    let again = BridgeLoginPayload::decode(&p.encode()).expect("round trip");
    assert_eq!(again.bridge, "ezviz");
    assert_eq!(again.account, "acc-1");
    assert_eq!(again.label, "Home");
    assert_eq!(again.kind, SecretKind::BridgeLogin);
    let names: Vec<&str> = again.fields.keys().map(String::as_str).collect();
    assert_eq!(names, ["account", "password", "region"]);
    assert_eq!(again.fields["password"].expose(), PASSWORD);
    assert_eq!(again.local_id(), "bridge-login:ezviz:acc-1");
}

#[test]
fn forbidden_and_unknown_fields_are_dropped_on_decode() {
    let extra = r#","smsCode":"123456","captcha":"x","sessionId":"s","refreshSessionId":"r",
        "accessToken":"t","tokenExpiresAt":"1","featureCode":"f","apiDomain":"d",
        "device-key/C1":"k","appSecret":"not-for-ezviz","whatever":"w","empty":"""#;
    let p = BridgeLoginPayload::decode(&ezviz_json(extra)).expect("decode");
    let names: Vec<&str> = p.fields.keys().map(String::as_str).collect();
    assert_eq!(names, ["account", "password"]);
}

#[test]
fn a_payload_with_no_allowed_field_or_a_bad_name_is_unreadable() {
    let none = br#"{"schema":1,"kind":"bridge_login","bridge":"ezviz","account":"a","label":"",
        "salt":"00","fields":{"sessionId":"s"}}"#;
    assert!(BridgeLoginPayload::decode(none).is_none());
    for (bridge, account) in [
        ("other", "a"),
        ("ezviz", ""),
        ("ezviz", "a/b"),
        ("ezviz", "a\n"),
    ] {
        let json = format!(
            r#"{{"schema":1,"kind":"bridge_login","bridge":"{bridge}","account":"{}","label":"",
            "salt":"00","fields":{{"password":"p"}}}}"#,
            account.replace('\n', "\\n")
        );
        assert!(
            BridgeLoginPayload::decode(json.as_bytes()).is_none(),
            "{bridge} {account:?}"
        );
    }
    let other_schema = String::from_utf8(ezviz_json(""))
        .expect("utf8")
        .replace("\"schema\":1", "\"schema\":2");
    assert!(BridgeLoginPayload::decode(other_schema.as_bytes()).is_none());
}

#[test]
fn builds_that_only_know_camera_passwords_skip_the_record() {
    let bytes = ezviz_json("");
    assert!(SecretPayload::decode(&bytes).is_none());
    // A camera password is not read as a sign-in either.
    let lan = br#"{"schema":1,"camera":"lan:aa","kind":"lan_password","login":"x","salt":"00",
        "value":"p"}"#;
    assert!(BridgeLoginPayload::decode(lan).is_none());
    // A kind a later build adds is skipped, not misread.
    let later = String::from_utf8(bytes)
        .expect("utf8")
        .replace("bridge_login", "later_kind");
    assert!(BridgeLoginPayload::decode(later.as_bytes()).is_none());
}

#[test]
fn debug_never_shows_a_value() {
    let p = BridgeLoginPayload::decode(&ezviz_json("")).expect("decode");
    let shown = format!("{p:?}");
    assert!(
        !shown.contains(PASSWORD) && !shown.contains(USER),
        "{shown}"
    );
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
fn the_round_codec_maps_and_compares_sign_ins() {
    let cfg = Config::default();
    let codec = RoundCodec { cfg: &cfg };
    let a = ezviz_json("");
    assert_eq!(
        codec.local_id(RecordKind::Secret, &a).as_deref(),
        Some("bridge-login:ezviz:acc-1")
    );
    let other_salt = String::from_utf8(a.clone())
        .expect("utf8")
        .replace("00ff", "aa11");
    assert!(codec.same(RecordKind::Secret, &a, other_salt.as_bytes()));
    let other_value = String::from_utf8(a.clone())
        .expect("utf8")
        .replace(PASSWORD, "FAKE-2");
    assert!(!codec.same(RecordKind::Secret, &a, other_value.as_bytes()));
}
