//! The `secret` payload and the round codec. The passwords here are obviously fake.

use camdeck_core::ids::{PresetKey, ProviderId};

use super::*;

const FAKE: &str = "fake-password-1";

fn cam(id: &str) -> CameraConfig {
    let mut c = CameraConfig::new(
        DeviceId::new(id),
        "Front door",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.0.2.10",
    );
    c.username = Some("viewer".into());
    c
}

fn payload(c: &CameraConfig, value: &str) -> Vec<u8> {
    SecretPayload::of(c, "00ff", SecretValue::new(value).expect("value")).encode()
}

#[test]
fn debug_never_shows_the_password() {
    let p = SecretPayload::of(
        &cam("lan:aa"),
        "00ff",
        SecretValue::new(FAKE).expect("value"),
    );
    let shown = format!("{p:?} {:?}", p.value);
    assert!(!shown.contains(FAKE), "{shown}");
    assert!(shown.contains("<redacted>"));
}

#[test]
fn a_value_is_one_to_2048_bytes() {
    assert!(SecretValue::new("").is_none());
    assert!(SecretValue::new(&"x".repeat(MAX_VALUE_BYTES)).is_some());
    assert!(SecretValue::new(&"x".repeat(MAX_VALUE_BYTES + 1)).is_none());
    let long = payload(&cam("lan:aa"), FAKE);
    let long = String::from_utf8(long)
        .expect("json")
        .replace(FAKE, &"x".repeat(2049));
    assert!(SecretPayload::decode(long.as_bytes()).is_none());
}

#[test]
fn a_payload_round_trips_and_odd_ones_are_left_alone() {
    let bytes = payload(&cam("lan:aa"), FAKE);
    let p = SecretPayload::decode(&bytes).expect("decode");
    assert_eq!((p.camera.as_str(), p.value.expose()), ("lan:aa", FAKE));
    let text = String::from_utf8(bytes).expect("json");
    for odd in [
        text.replace("lan_password", "bridge_token"),
        text.replace("\"schema\":1", "\"schema\":2"),
        text.replace("lan:aa", "bridge:x:y"),
        "not json".to_owned(),
    ] {
        assert!(SecretPayload::decode(odd.as_bytes()).is_none(), "{odd}");
    }
}

#[test]
fn the_fingerprint_follows_the_login_only() {
    let c = cam("lan:aa");
    let p = SecretPayload::decode(&payload(&c, FAKE)).expect("decode");
    assert!(p.fits(&c));
    let mut renamed = c.clone();
    renamed.name = "Back door".into();
    renamed.id = DeviceId::new("lan:bb");
    assert!(p.fits(&renamed), "name and id are not the login");
    let mut moved = c.clone();
    moved.host = "192.0.2.11".into();
    let mut other_user = c.clone();
    other_user.username = None;
    let mut other_port = c;
    other_port.rtsp_port += 1;
    for changed in [moved, other_user, other_port] {
        assert!(!p.fits(&changed));
    }
}

#[test]
fn the_codec_maps_a_password_to_its_camera() {
    let mut cfg = Config::default();
    let mut here = cam("lan:local");
    here.name = "Here".into();
    cfg.camera.push(here.clone());
    let codec = RoundCodec { cfg: &cfg };
    let named = payload(&cam("lan:remote"), FAKE);
    assert!(codec.match_keys(RecordKind::Secret, &named).is_empty());
    assert_eq!(
        codec.local_id(RecordKind::Secret, &named).as_deref(),
        Some("lan:local"),
        "the one camera here with that login"
    );
    cfg.camera.push(cam("lan:twin"));
    let codec = RoundCodec { cfg: &cfg };
    assert_eq!(
        codec.local_id(RecordKind::Secret, &named).as_deref(),
        Some("lan:remote"),
        "two cameras share the login: only the id picks"
    );
    assert_eq!(codec.local_id(RecordKind::Secret, b"junk"), None);
}

#[test]
fn the_same_password_with_another_salt_is_the_same() {
    let c = cam("lan:aa");
    let other_salt = SecretPayload::of(&c, "abcd", SecretValue::new(FAKE).expect("value")).encode();
    let cfg = Config::default();
    let codec = RoundCodec { cfg: &cfg };
    assert!(codec.same(RecordKind::Secret, &payload(&c, FAKE), &other_salt));
    assert!(!codec.same(
        RecordKind::Secret,
        &payload(&c, FAKE),
        &payload(&c, "fake-2")
    ));
}
