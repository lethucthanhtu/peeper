//! The device key kind of a `secret` record (ADR-0084 decision (c)): the verification code of an
//! encrypted cloud camera, so another device of the person opens it without asking again.
//!
//! One record per camera. The code sits in the credential store under
//! `device-key/bridge/<bridge>/<vendor id>` ([`device_key_ref`]); only refs of that shape sync,
//! and only for a cloud camera id whose parts are short and plain. No vendor token, session or
//! one-time code is read here. The value sits in a [`SecretValue`]: `Debug` prints none of it and
//! it is wiped when dropped. Older builds cannot read this payload and skip it. Nothing here logs
//! or formats a value; errors are logged by a fixed message only.

use std::sync::{Mutex, MutexGuard};

use camdeck_bridge::host::provider::device_key_ref;
use camdeck_config::model::Config;
use camdeck_core::ids::{CredentialRef, DeviceId};
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::LocalItem;
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};

use super::bridge_login::name_ok;
use super::secret::{SCHEMA, SecretKind, SecretValue};

/// Local id prefix of a device key record: `device-key:<camera id>`.
pub const ID_PREFIX: &str = "device-key:";

/// Where the camera ids of pulled keys are listed, one per line, so "Delete synced data" can
/// remove them and keep the keys typed on this device.
const PULLED_REF: &str = "sync/pulled-device-keys";

/// Held while the list of pulled keys is read and written back, so [`apply`], [`set_typed`] and
/// [`forget_pulled`] do not undo each other's change.
static LIST: Mutex<()> = Mutex::new(());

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
/// Skipped when unreadable, under another id, or for a camera no account listed in `cfg` owns:
/// the camera must be listed, and its account (the one linked to it, or else any account of its
/// bridge) too, as for a pulled camera password. `cfg` is the config after the pull, so a camera
/// and its account pulled in the same round count. The camera is listed as pulled only after
/// its code was stored, and only when its ref held no code before. Returns whether it was stored.
pub fn apply(store: &dyn SecretStore, cfg: &Config, local_id: &str, payload: &[u8]) -> bool {
    let Some(p) = DeviceKeyPayload::decode(payload).filter(|p| p.local_id() == local_id) else {
        return false;
    };
    let Some(id) = camera_id(&p.camera).filter(|id| owned(cfg, id)) else {
        return false;
    };
    let _list = list_lock();
    let Ok(mut pulled) = pulled_ids(store) else {
        tracing::warn!("the list of synced camera verification codes could not be read");
        return false;
    };
    let at = device_key_ref(&id);
    // Only a ref that held no code is claimed: a code typed here stays this device's.
    let listed = pulled.iter().any(|c| c == id.as_str());
    let claim = match store.get(&at) {
        Err(SecretError::NotFound) => !listed,
        Ok(_) => false,
        Err(_) => {
            tracing::warn!("a camera verification code could not be read");
            return false;
        }
    };
    if store
        .set(&at, &SecretString::from(p.value.expose()))
        .is_err()
    {
        tracing::warn!("a synced camera verification code could not be stored");
        return false;
    }
    if claim {
        pulled.push(id.as_str().to_owned());
        let list = SecretString::from(pulled.join("\n"));
        if store.set(&pulled_ref(), &list).is_err() {
            // Unlisted, "Delete synced data" could not remove it: take it back out.
            tracing::warn!("the list of synced camera verification codes could not be saved");
            if matches!(store.delete(&at), Err(e) if e != SecretError::NotFound) {
                tracing::warn!("an unlisted synced camera verification code stayed");
            }
            return false;
        }
    }
    true
}

/// Whether camera `id` is listed in `cfg` and an account listed there owns it.
fn owned(cfg: &Config, id: &DeviceId) -> bool {
    let Some((bridge, _)) = id.bridge_parts() else {
        return false;
    };
    let listed = cfg.camera.iter().any(|c| c.id.as_str() == id.as_str());
    let accounts = cfg
        .bridges
        .get(bridge)
        .map(|b| &b.accounts[..])
        .unwrap_or(&[]);
    let owner = match cfg.camera_accounts.get(id.as_str()) {
        Some(link) => {
            link.bridge == bridge && accounts.iter().any(|a| a.account_id == link.account_id)
        }
        None => !accounts.is_empty(),
    };
    listed && owner
}

/// Stores `value`, typed on this device, as camera `id`'s key, and takes `id` off the list of
/// pulled keys, so "Delete synced data" keeps it. When the list cannot be read or saved, the
/// code stays listed and that would still remove it; the fault is logged by a fixed message.
pub fn set_typed(
    store: &dyn SecretStore,
    id: &DeviceId,
    value: &SecretString,
) -> Result<(), SecretError> {
    let _list = list_lock();
    store.set(&device_key_ref(id), value)?;
    let Ok(mut ids) = pulled_ids(store) else {
        tracing::warn!("the list of synced camera verification codes could not be read");
        return Ok(());
    };
    let listed = ids.len();
    ids.retain(|c| c != id.as_str());
    if ids.len() == listed {
        return Ok(());
    }
    let saved = if ids.is_empty() {
        store.delete(&pulled_ref())
    } else {
        store.set(&pulled_ref(), &SecretString::from(ids.join("\n")))
    };
    if matches!(saved, Err(e) if e != SecretError::NotFound) {
        tracing::warn!("the list of synced camera verification codes could not be saved");
    }
    Ok(())
}

/// "Delete synced data": removes every pulled key and the list of them. Keys typed on this
/// device stay, also when a pull replaced them. A store fault is logged by a fixed message.
pub fn forget_pulled(store: &dyn SecretStore) {
    let _list = list_lock();
    // An unreadable list is kept for a later try, not taken for an empty one.
    let Ok(ids) = pulled_ids(store) else {
        tracing::warn!("the list of synced camera verification codes could not be read");
        return;
    };
    for id in ids {
        let gone = store.delete(&device_key_ref(&DeviceId::new(id)));
        if matches!(gone, Err(e) if e != SecretError::NotFound) {
            tracing::warn!("forgetting a synced camera verification code failed");
        }
    }
    if matches!(store.delete(&pulled_ref()), Err(e) if e != SecretError::NotFound) {
        tracing::warn!("forgetting the list of synced camera verification codes failed");
    }
}

fn list_lock() -> MutexGuard<'static, ()> {
    LIST.lock().unwrap_or_else(|e| e.into_inner())
}

fn pulled_ref() -> CredentialRef {
    CredentialRef::new(PULLED_REF)
}

/// The camera ids of the keys stored by [`apply`]; only ids [`camera_id`] accepts. Empty when
/// no list is stored; an error when it cannot be read.
fn pulled_ids(store: &dyn SecretStore) -> Result<Vec<String>, SecretError> {
    let list = match store.get(&pulled_ref()) {
        Ok(list) => list,
        Err(SecretError::NotFound) => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let ids = list
        .expose_secret()
        .lines()
        .filter(|c| camera_id(c).is_some());
    Ok(ids.map(str::to_owned).collect())
}

#[cfg(test)]
#[path = "device_key_tests.rs"]
mod tests;
