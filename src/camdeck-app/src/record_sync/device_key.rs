//! The device key kind of a `secret` record (ADR-0084 decision (c)): the verification code of an
//! encrypted cloud camera, so another device of the person opens it without asking again.
//!
//! One record per camera. The code sits in the credential store under
//! `device-key/bridge/<bridge>/<vendor id>` ([`device_key_ref`]); only refs of that shape sync,
//! and only for a cloud camera id whose parts are short and plain. No vendor token, session or
//! one-time code is read here. The value sits in a [`SecretValue`]: `Debug` prints none of it and
//! it is wiped when dropped. Older builds cannot read this payload and skip it. Nothing here logs
//! or formats a value; errors are logged by a fixed message only.

use camdeck_bridge::host::provider::device_key_ref;
use camdeck_config::model::Config;
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::LocalItem;
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};

use super::bridge_login::name_ok;
use super::secret::{SCHEMA, SecretKind, SecretValue};

/// Local id prefix of a device key record: `device-key:<camera id>`.
pub const ID_PREFIX: &str = "device-key:";

/// `id` when it names a cloud camera whose key may sync: `bridge:<bridge>:<vendor id>`, each
/// part non-empty, at most 256 bytes, without `/`, `:` or a control character, so the ref it
/// maps to is always `device-key/bridge/<bridge>/<vendor id>` and nothing else.
pub fn camera_id(id: &str) -> Option<DeviceId> {
    let id = DeviceId::new(id);
    let (bridge, vendor) = id.bridge_parts()?;
    let ok = name_ok(bridge) && name_ok(vendor) && !vendor.contains(':');
    ok.then_some(id)
}

/// A device key as it syncs.
#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceKeyPayload {
    pub schema: u32,
    pub kind: SecretKind,
    /// The cloud camera's id, the same on every device.
    pub camera: String,
    /// Random per device, as in the camera password payload.
    pub salt: String,
    pub value: SecretValue,
}

impl DeviceKeyPayload {
    /// The key of camera `id` as a payload, salted with `salt`.
    pub fn of(id: &DeviceId, salt: &str, value: SecretValue) -> DeviceKeyPayload {
        DeviceKeyPayload {
            schema: SCHEMA,
            kind: SecretKind::DeviceKey,
            camera: id.as_str().to_owned(),
            salt: salt.to_owned(),
            value,
        }
    }

    /// The payload bytes. Hold them no longer than needed: they carry the key.
    pub fn encode(&self) -> Vec<u8> {
        // Strings and an enum only; serialising cannot fail.
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Read `payload`. `None` when malformed, of another schema or kind, or for a camera id
    /// [`camera_id`] refuses.
    pub fn decode(payload: &[u8]) -> Option<DeviceKeyPayload> {
        serde_json::from_slice::<DeviceKeyPayload>(payload)
            .ok()
            .filter(|p| p.schema == SCHEMA && p.kind == SecretKind::DeviceKey)
            .filter(|p| camera_id(&p.camera).is_some())
    }

    /// The local id this key syncs under.
    pub fn local_id(&self) -> String {
        format!("{ID_PREFIX}{}", self.camera)
    }

    /// Whether `other` is the same camera's key with the same value (salts differ per device).
    pub fn same(&self, other: &DeviceKeyPayload) -> bool {
        self.camera == other.camera && self.value.expose() == other.value.expose()
    }
}

/// One item per cloud camera of `cfg` whose key is stored here, salted with `salt`.
pub fn local_items(store: &dyn SecretStore, cfg: &Config, salt: &str) -> Vec<LocalItem> {
    let ids = cfg.camera.iter().filter_map(|c| camera_id(c.id.as_str()));
    ids.filter_map(|id| {
        let value = match store.get(&device_key_ref(&id)) {
            Ok(s) => SecretValue::new(s.expose_secret())?,
            Err(SecretError::NotFound) => return None,
            Err(_) => {
                tracing::warn!("a camera verification code could not be read for sync");
                return None;
            }
        };
        let p = DeviceKeyPayload::of(&id, salt, value);
        Some(LocalItem {
            kind: RecordKind::Secret,
            local_id: p.local_id(),
            payload: p.encode(),
        })
    })
    .collect()
}

/// Store the pulled key `payload` held under `local_id` at its camera's `device-key/` ref.
/// Skipped when unreadable or under another id. Stored even for a camera `cfg` does not list
/// (yet): the camera and its code may arrive in the same round. Returns whether it was stored.
pub fn apply(store: &dyn SecretStore, local_id: &str, payload: &[u8]) -> bool {
    let Some(p) = DeviceKeyPayload::decode(payload).filter(|p| p.local_id() == local_id) else {
        return false;
    };
    let Some(id) = camera_id(&p.camera) else {
        return false;
    };
    let stored = store.set(&device_key_ref(&id), &SecretString::from(p.value.expose()));
    if stored.is_err() {
        tracing::warn!("a synced camera verification code could not be stored");
    }
    stored.is_ok()
}

#[cfg(test)]
#[path = "device_key_tests.rs"]
mod tests;
