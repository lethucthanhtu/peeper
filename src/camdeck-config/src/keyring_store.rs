//! Owner: T7. Secrets in Windows Credential Manager.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{MAX_SECRET_BYTES, SecretError, SecretStore, SecretString};
use keyring_core::api::CredentialStoreApi;
use keyring_core::{Entry, Error as KeyringError};
use secrecy::ExposeSecret;
use windows_native_keyring_store::Store;

/// Service name of every CamDeck credential; the user field is the `CredentialRef`.
const SERVICE: &str = "camdeck";

/// Serializes every write to Credential Manager.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// `SecretStore` over Windows Credential Manager.
///
/// Secrets are stored as UTF-8 bytes under the generic target `camdeck/<ref>`.
pub struct KeyringSecretStore {
    store: Result<Arc<Store>, String>,
}

impl KeyringSecretStore {
    /// Never fails: if the store cannot be opened, every call returns `Unavailable`.
    pub fn new() -> Self {
        Self::from_result(Store::new().map_err(|e| platform_code(&e)))
    }

    pub fn from_result(store: Result<Arc<Store>, String>) -> Self {
        Self { store }
    }

    fn entry(&self, r: &CredentialRef) -> Result<Entry, SecretError> {
        let store = self
            .store
            .as_ref()
            .map_err(|e| SecretError::Unavailable(e.clone()))?;
        let target = target_name(r);
        let modifiers = HashMap::from([("target", target.as_str())]);
        store
            .build(SERVICE, &r.0, Some(&modifiers))
            .map_err(map_err)
    }
}

impl Default for KeyringSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for KeyringSecretStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyringSecretStore")
            .field("available", &self.store.is_ok())
            .finish()
    }
}

/// Credential Manager target name: `camdeck/<ref>`.
fn target_name(r: &CredentialRef) -> String {
    format!("{SERVICE}/{}", r.0)
}

fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Maps a keyring error to `SecretError`. Only platform codes or fixed labels
/// leave this function, never attribute values or blob bytes.
fn map_err(e: KeyringError) -> SecretError {
    match e {
        KeyringError::NoEntry => SecretError::NotFound,
        other => SecretError::Unavailable(platform_code(&other)),
    }
}

fn platform_code(e: &KeyringError) -> String {
    match e {
        KeyringError::PlatformFailure(p) | KeyringError::NoStorageAccess(p) => p.to_string(),
        KeyringError::NoEntry => "no entry".into(),
        KeyringError::BadEncoding(_) => "bad encoding".into(),
        KeyringError::BadDataFormat(..) => "bad data format".into(),
        KeyringError::BadStoreFormat(_) => "bad store format".into(),
        KeyringError::TooLong(..) => "value too long".into(),
        KeyringError::Invalid(..) => "invalid parameter".into(),
        KeyringError::Ambiguous(_) => "ambiguous entry".into(),
        KeyringError::NoDefaultStore => "no default store".into(),
        KeyringError::NotSupportedByStore(_) => "not supported by store".into(),
        _ => "unknown keyring error".into(),
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
        let bytes = self.entry(r)?.get_secret().map_err(map_err)?;
        String::from_utf8(bytes)
            .map(SecretString::from)
            .map_err(|_| SecretError::Unavailable("bad encoding".into()))
    }

    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
        let bytes = s.expose_secret().as_bytes();
        if bytes.len() > MAX_SECRET_BYTES {
            return Err(SecretError::TooLarge);
        }
        let entry = self.entry(r)?;
        let _guard = write_lock();
        entry.set_secret(bytes).map_err(map_err)
    }

    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
        let entry = self.entry(r)?;
        let _guard = write_lock();
        entry.delete_credential().map_err(map_err)
    }
}

#[cfg(test)]
mod tests {
    use secrecy::ExposeSecret;

    use super::*;

    #[test]
    fn target_name_format() {
        assert_eq!(target_name(&CredentialRef::lan("u1")), "camdeck/lan/u1");
    }

    #[test]
    fn failed_init_is_unavailable() {
        let s = KeyringSecretStore::from_result(Err("x".into()));
        let r = CredentialRef::lan("u1");
        assert!(matches!(s.get(&r), Err(SecretError::Unavailable(_))));
        assert!(matches!(
            s.set(&r, &SecretString::from("FAKE-CODE-123")),
            Err(SecretError::Unavailable(_))
        ));
        assert!(matches!(s.delete(&r), Err(SecretError::Unavailable(_))));
    }

    #[test]
    fn too_large_is_rejected_without_os_call() {
        // A failed store proves no OS call happens: TooLarge wins over Unavailable.
        let s = KeyringSecretStore::from_result(Err("x".into()));
        let r = CredentialRef::lan("u1");
        assert!(matches!(
            s.set(&r, &SecretString::from("x".repeat(2561))),
            Err(SecretError::TooLarge)
        ));
    }

    #[test]
    #[ignore = "touches the real Credential Manager; run manually"]
    fn real_roundtrip_with_fake_secret() {
        let s = KeyringSecretStore::new();
        let r = CredentialRef::lan(&format!("test-{}", uuid::Uuid::new_v4()));
        s.set(&r, &"FAKE-CODE-123".into()).unwrap();
        assert_eq!(s.get(&r).unwrap().expose_secret(), "FAKE-CODE-123");
        // before delete, `cmdkey /list:camdeck/lan/test-*` shows the exact target name
        s.delete(&r).unwrap();
        assert!(matches!(s.get(&r), Err(SecretError::NotFound)));
    }
}
