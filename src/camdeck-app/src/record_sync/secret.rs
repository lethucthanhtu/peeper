//! The `secret` record kind (ADR-0081): a LAN camera's password, tied to the login it was typed for.
//!
//! A payload names the camera, a fingerprint of its login (provider, preset, host, ports and user
//! name, the fields [`same_login`](super::mapper) compares) and the password. Another device
//! takes it only for a camera whose login has the same fingerprint, so a password never reaches
//! a login it was not typed for. The password sits in a [`SecretValue`]: `Debug` prints no part of
//! it and the text is wiped when dropped. A payload this build cannot read is left alone.

use std::fmt;

use camdeck_config::model::{CameraConfig, Config};
use camdeck_core::ids::{DeviceId, ProviderId};
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::Codec;
use camdeck_sync::records::state::digest;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

use super::bridge_login::BridgeLoginPayload;
use super::device_key::DeviceKeyPayload;
use super::mapper::{ConfigCodec, id_fits};

/// Payload schema this build writes and reads.
pub const SCHEMA: u32 = 1;

/// Longest password a payload may carry, in bytes.
pub const MAX_VALUE_BYTES: usize = 2048;

/// A password inside a payload. Never printed; wiped from memory when dropped.
pub struct SecretValue(Zeroizing<String>);

impl SecretValue {
    /// `text` as a value, or `None` when it is empty or longer than [`MAX_VALUE_BYTES`].
    pub fn new(text: &str) -> Option<SecretValue> {
        fits(text).then(|| SecretValue(Zeroizing::new(text.to_owned())))
    }

    /// The password itself. Only for handing it to the credential store.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

fn fits(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_VALUE_BYTES
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue(<redacted>)")
    }
}

impl Serialize for SecretValue {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SecretValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<SecretValue, D::Error> {
        let text = Zeroizing::new(String::deserialize(d)?);
        if !fits(&text) {
            return Err(serde::de::Error::custom("password out of range"));
        }
        Ok(SecretValue(text))
    }
}

/// What a secret record holds. A kind this build does not know makes the payload unreadable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    /// The password of a LAN camera's login.
    LanPassword,
    /// The sign-in of a cloud account ([`bridge_login`](super::bridge_login)).
    BridgeLogin,
    /// The verification code of a cloud camera ([`device_key`](super::device_key)).
    DeviceKey,
}

/// A secret as it syncs.
#[derive(Debug, Serialize, Deserialize)]
pub struct SecretPayload {
    pub schema: u32,
    /// The camera's id on the device that wrote it.
    pub camera: String,
    pub kind: SecretKind,
    /// [`fingerprint`] of the login the password was typed for.
    pub login: String,
    /// Random per device. Keeps the digest the state file stores of this payload from being
    /// matched against guessed passwords.
    pub salt: String,
    pub value: SecretValue,
}

impl SecretPayload {
    /// The password of `cam` as a payload, salted with `salt`.
    pub fn of(cam: &CameraConfig, salt: &str, value: SecretValue) -> SecretPayload {
        SecretPayload {
            schema: SCHEMA,
            camera: cam.id.as_str().to_owned(),
            kind: SecretKind::LanPassword,
            login: fingerprint(cam),
            salt: salt.to_owned(),
            value,
        }
    }

    /// The payload bytes. Hold them no longer than needed: they carry the password.
    pub fn encode(&self) -> Vec<u8> {
        // Strings and an enum only; serialising cannot fail.
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Read `payload`. `None` when malformed, of another schema or out of range.
    pub fn decode(payload: &[u8]) -> Option<SecretPayload> {
        serde_json::from_slice::<SecretPayload>(payload)
            .ok()
            .filter(|p| p.schema == SCHEMA && p.kind == SecretKind::LanPassword)
            .filter(|p| lan_id(&p.camera).is_some())
    }

    /// Whether this password was typed for the login `cam` has now.
    pub fn fits(&self, cam: &CameraConfig) -> bool {
        cam.provider.is_lan() && self.login == fingerprint(cam)
    }
}

/// `id` when it is a well-formed LAN camera id, which names a stored password.
pub fn lan_id(id: &str) -> Option<DeviceId> {
    let id = DeviceId::new(id);
    id_fits(&id, &ProviderId::lan()).then_some(id)
}

/// The keychain uuid of the LAN camera `id`: the id without its `lan:` prefix.
pub fn lan_uuid(id: &str) -> Option<&str> {
    id.strip_prefix("lan:").filter(|_| lan_id(id).is_some())
}

/// A one-way fingerprint of the login a password belongs to: provider, preset, host, ports and
/// user name.
pub fn fingerprint(cam: &CameraConfig) -> String {
    let login = format!(
        "{}\0{}\0{}\0{}\0{}\0{}",
        cam.provider.as_str(),
        cam.preset.as_str(),
        cam.host,
        cam.rtsp_port,
        cam.onvif_port,
        cam.username.as_deref().unwrap_or(""),
    );
    digest(login.as_bytes())
}

/// The [`Codec`] of one round: the config kinds as [`ConfigCodec`], and secrets mapped to the
/// cameras of `cfg`, the config as the round began.
pub struct RoundCodec<'a> {
    pub cfg: &'a Config,
}

impl Codec for RoundCodec<'_> {
    fn match_keys(&self, kind: RecordKind, payload: &[u8]) -> Vec<String> {
        match kind {
            // Several channels of one recorder share a login; only the camera id picks one.
            RecordKind::Secret => Vec::new(),
            _ => ConfigCodec.match_keys(kind, payload),
        }
    }

    /// A cloud sign-in goes to its own `bridge-login:` id, a cloud camera's verification code to
    /// its `device-key:` id. A camera password goes to the camera it names, or else to the one
    /// camera here with its login, or else (a camera this round brings) to the id it names.
    /// Whether it is used is decided when it is applied, against the camera as it is by then.
    fn local_id(&self, kind: RecordKind, payload: &[u8]) -> Option<String> {
        if kind != RecordKind::Secret {
            return ConfigCodec.local_id(kind, payload);
        }
        if let Some(login) = BridgeLoginPayload::decode(payload) {
            return Some(login.local_id());
        }
        if let Some(key) = DeviceKeyPayload::decode(payload) {
            return Some(key.local_id());
        }
        let p = SecretPayload::decode(payload)?;
        if self.cfg.camera.iter().any(|c| c.id.as_str() == p.camera) {
            return Some(p.camera);
        }
        let mut same = self.cfg.camera.iter().filter(|c| p.fits(c));
        match (same.next(), same.next()) {
            (Some(one), None) => Some(one.id.as_str().to_owned()),
            _ => Some(p.camera),
        }
    }

    fn same(&self, kind: RecordKind, a: &[u8], b: &[u8]) -> bool {
        match kind {
            // The salt differs per device; the password and login are what count.
            RecordKind::Secret => match (SecretPayload::decode(a), SecretPayload::decode(b)) {
                (Some(a), Some(b)) => a.login == b.login && a.value.expose() == b.value.expose(),
                _ => match (BridgeLoginPayload::decode(a), BridgeLoginPayload::decode(b)) {
                    (Some(a), Some(b)) => a.same(&b),
                    _ => match (DeviceKeyPayload::decode(a), DeviceKeyPayload::decode(b)) {
                        (Some(a), Some(b)) => a.same(&b),
                        _ => a == b,
                    },
                },
            },
            _ => ConfigCodec.same(kind, a, b),
        }
    }
}

#[cfg(test)]
#[path = "secret_tests.rs"]
mod tests;
