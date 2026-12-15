//! Camera passwords between the credential store and a round (ADR-0081).
//!
//! [`Secrets::local`] reads the LAN passwords this device holds into synced items, and
//! [`Secrets::apply`] writes pulled ones into the store, each only for a camera whose login has
//! the fingerprint the password was typed for. Cloud sign-ins (ADR-0083) ride along through
//! [`super::bridge_login_store`], cloud camera verification codes (ADR-0084) through
//! [`super::device_key`]. Nothing here logs or formats a password; errors
//! are logged by a fixed message only.

use std::sync::{Arc, Mutex, OnceLock};

use camdeck_config::model::{CameraConfig, Config};
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::{Change, LocalItem};
use secrecy::ExposeSecret;

use super::bridge_login::{ID_PREFIX, PulledLogin};
use super::bridge_login_store::{Logins, local_items};
use super::device_key;
use super::guard::Base;
use super::secret::{SecretPayload, SecretValue, lan_uuid};
use super::secret_round::Local;

/// Where this device keeps the random salt of its secret payloads.
const SALT_REF: &str = "sync/salt";

/// The credential store as the sync sees it.
pub struct Secrets {
    store: Arc<dyn SecretStore>,
    /// Camera ids whose password was stored but not yet reported by a round that finished.
    unreported: Mutex<Vec<String>>,
    /// This device's salt once read or made.
    salt: OnceLock<String>,
    /// Cloud sign-ins pulled this run (ADR-0083).
    logins: Logins,
}

/// The stored password of `cam`, when it is a LAN camera that has one.
fn password_of(store: &dyn SecretStore, cam: &CameraConfig) -> Option<SecretValue> {
    let uuid = lan_uuid(cam.id.as_str())?;
    match store.get(&CredentialRef::lan(uuid)) {
        Ok(s) => SecretValue::new(s.expose_secret()),
        Err(SecretError::NotFound) => None,
        Err(_) => {
            tracing::warn!("a camera password could not be read for sync");
            None
        }
    }
}

impl Secrets {
    /// Passwords from `store`.
    pub fn new(store: Arc<dyn SecretStore>) -> Secrets {
        Secrets {
            store,
            unreported: Mutex::default(),
            salt: OnceLock::new(),
            logins: Logins::default(),
        }
    }

    fn unreported(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.unreported.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The camera ids whose password came in since the last round that finished, ending that
    /// list: a round that failed after storing one leaves it for the next.
    pub fn take_stored(&self) -> Vec<String> {
        std::mem::take(&mut *self.unreported())
    }

    /// This device's salt, made on first use and kept for this run. `None` when the store
    /// cannot be used.
    fn salt(&self) -> Option<&str> {
        if self.salt.get().is_none() {
            let salt = self.read_or_make_salt()?;
            let _ = self.salt.set(salt);
        }
        self.salt.get().map(String::as_str)
    }

    fn read_or_make_salt(&self) -> Option<String> {
        let at = CredentialRef::new(SALT_REF);
        match self.store.get(&at) {
            Ok(s) if !s.expose_secret().is_empty() => return Some(s.expose_secret().to_owned()),
            Ok(_) | Err(SecretError::NotFound) => {}
            Err(_) => {
                tracing::warn!("the sync salt could not be read");
                return None;
            }
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).ok()?;
        let salt = hex::encode(bytes);
        match self.store.set(&at, &SecretString::from(salt.as_str())) {
            Ok(()) => Some(salt),
            Err(_) => {
                tracing::warn!("the sync salt could not be stored");
                None
            }
        }
    }

    /// What a round syncs from `cfg`. With "Sync camera passwords" on, one item per LAN camera
    /// whose password is stored here, one per cloud account with sign-in fields stored here, and one
    /// per cloud camera whose verification code is stored here.
    /// A camera that waits for a new password is left out, unless it is in `fresh` (its password
    /// just came from another device).
    pub fn local<'a>(&self, cfg: &'a Config, fresh: &[String]) -> Local<'a> {
        if !cfg.sync.sync_passwords {
            return Local::from(cfg);
        }
        let secrets = self.salt().map_or_else(Vec::new, |salt| {
            let logins = local_items(&*self.store, cfg, salt);
            let keys = device_key::local_items(&*self.store, cfg, salt);
            (cfg.camera.iter())
                .filter(|c| !c.needs_secret || fresh.iter().any(|f| f == c.id.as_str()))
                .filter_map(|c| {
                    let value = password_of(&*self.store, c)?;
                    Some(LocalItem {
                        kind: RecordKind::Secret,
                        local_id: c.id.as_str().to_owned(),
                        payload: SecretPayload::of(c, salt, value).encode(),
                    })
                })
                .chain(logins)
                .chain(keys)
                .collect()
        });
        Local {
            cfg,
            secrets: Some(secrets),
        }
    }

    /// Store the pulled passwords of `held` for the cameras of `cfg` they fit. A password is
    /// skipped when its camera is gone or not LAN, when the camera's login is not the one it was
    /// typed for, or when the user changed the password here while the pull ran (`base`).
    /// Returns the ids of the cameras whose password was stored, and of the cloud sign-ins and
    /// verification codes stored.
    pub fn apply(&self, cfg: &Config, held: &[Change], base: &Base) -> Vec<String> {
        if !cfg.sync.sync_passwords || held.is_empty() {
            return Vec::new();
        }
        let live = self.local(cfg, &[]).secrets.unwrap_or_default();
        let (mut stored, mut logins) = (Vec::new(), Vec::new());
        for change in held {
            let Change::Upsert {
                kind: RecordKind::Secret,
                local_id,
                payload,
            } = change
            else {
                continue;
            };
            if local_id.starts_with(ID_PREFIX) || local_id.starts_with(device_key::ID_PREFIX) {
                let store = &*self.store;
                let apply = || {
                    if local_id.starts_with(ID_PREFIX) {
                        self.logins.apply(store, local_id, payload)
                    } else {
                        device_key::apply(store, cfg, local_id, payload)
                    }
                };
                if !base.edited(&live, RecordKind::Secret, local_id) && apply() {
                    logins.push(local_id.clone());
                }
                continue;
            }
            let Some(p) = SecretPayload::decode(payload) else {
                continue;
            };
            let Some(cam) = cfg.camera.iter().find(|c| c.id.as_str() == local_id) else {
                continue;
            };
            let uuid = lan_uuid(local_id);
            let Some(uuid) = uuid.filter(|_| p.fits(cam)) else {
                continue;
            };
            if base.edited(&live, RecordKind::Secret, local_id) {
                continue;
            }
            match self.store.set(
                &CredentialRef::lan(uuid),
                &SecretString::from(p.value.expose()),
            ) {
                Ok(()) => stored.push(local_id.clone()),
                Err(_) => tracing::warn!("a synced camera password could not be stored"),
            }
        }
        let mut unreported = self.unreported();
        for id in &stored {
            if !unreported.contains(id) {
                unreported.push(id.clone());
            }
        }
        stored.append(&mut logins);
        stored
    }

    /// The cloud sign-ins pulled this run whose account `cfg` does not have yet (ADR-0083).
    pub fn pending_replays(&self, cfg: &Config) -> Vec<PulledLogin> {
        self.logins.pending(cfg)
    }
}

#[cfg(test)]
#[path = "secret_store_tests.rs"]
mod tests;
