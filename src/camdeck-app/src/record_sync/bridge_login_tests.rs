//! The bridge sign-in payload and its allow-list. Every value here is fake.

use camdeck_config::model::Config;
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::Codec;

use super::*;
use crate::record_sync::secret::{RoundCodec, SecretPayload};

pub(crate) const USER: &str = "fake-user";
pub(crate) const PASSWORD: &str = "FAKE-PASSWORD";

/// An EZVIZ sign-in payload of `acc-1` with `extra` JSON appended to its fields.
pub(crate) fn ezviz_json(extra: &str) -> Vec<u8> {
    format!(
        r#"{{"schema":1,"kind":"bridge_login","bridge":"ezviz","account":"acc-1","label":"Home",
        "salt":"00ff","fields":{{"account":"{USER}","password":"{PASSWORD}"{extra}}}}}"#
    )
    .into_bytes()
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
    // An older build fails on the unknown kind, as this build's camera decode does on the
    // missing camera.
    assert!(SecretPayload::decode(&bytes).is_none());
    // A camera payload that carries the sign-in kind is not read as a camera password.
    let lan_as_login = br#"{"schema":1,"camera":"lan:aa","kind":"bridge_login","login":"x",
        "salt":"00","value":"p"}"#;
    assert!(SecretPayload::decode(lan_as_login).is_none());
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

#[test]
fn imou_keeps_its_own_fields_only() {
    let json = br#"{"schema":1,"kind":"bridge_login","bridge":"imou","account":"acc-1",
        "label":"Office","salt":"00","fields":{"appId":"fake-id","appSecret":"FAKE-SECRET",
        "password":"FAKE-PASSWORD","accessToken":"fake-token"}}"#;
    let p = BridgeLoginPayload::decode(json).expect("decode");
    let names: Vec<&str> = p.fields.keys().map(String::as_str).collect();
    assert_eq!(names, ["appId", "appSecret"]);
    assert_eq!(p.local_id(), "bridge-login:imou:acc-1");
}

#[test]
fn every_allowed_field_belongs_to_a_bridge() {
    for bridge in ["ezviz", "imou"] {
        assert!(allowed_fields(bridge).iter().all(|f| any_allowed(f)));
    }
    for never in [
        "smsCode",
        "sessionId",
        "refreshSessionId",
        "accessToken",
        "featureCode",
    ] {
        assert!(!any_allowed(never), "{never}");
    }
    assert!(allowed_fields("unknown").is_empty());
}

#[test]
fn a_label_that_could_fake_another_account_is_unreadable() {
    for label in ["Home\u{202e}", "Ho\nme", "\u{2066}Home"] {
        let json = String::from_utf8(ezviz_json(""))
            .expect("utf8")
            .replace("\"Home\"", &serde_json::to_string(label).expect("json"));
        assert!(
            BridgeLoginPayload::decode(json.as_bytes()).is_none(),
            "{label:?}"
        );
    }
}

#[test]
fn a_shell_account_still_needs_its_replay_and_a_signed_in_one_does_not() {
    use camdeck_config::model::{AccountMeta, BridgeConfig};
    let pulled = |account: &str| PulledLogin {
        bridge: "ezviz".into(),
        account: account.into(),
        label: "Home".into(),
    };
    let meta = |account: &str, refs: Vec<String>| AccountMeta {
        account_id: account.into(),
        display_name: None,
        credential_refs: refs,
    };
    let mut cfg = Config::default();
    let accounts = vec![meta("shell", Vec::new()), meta("here", vec!["ref".into()])];
    let bridge = BridgeConfig {
        enabled: true,
        accounts,
    };
    cfg.bridges.insert("ezviz".into(), bridge);
    assert!(!signed_in_here(&cfg, "ezviz", "shell"));
    assert!(signed_in_here(&cfg, "ezviz", "here"));
    let all = [pulled("shell"), pulled("here"), pulled("shell")];
    assert_eq!(pending_replays(&cfg, &all), [pulled("shell")]);
}
