//! The shell's platform secret store (Android Keystore, iOS Keychain) and its adapter to the
//! engine's `SecretStore`. Secrets never go to `config.toml`; they live only in the vault, keyed
//! by the credential reference string (for example `lan/<uuid>`).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{MAX_SECRET_BYTES, SecretError, SecretStore, SecretString};
use secrecy::ExposeSecret;

/// Implemented by the shell. Strings only: keys are credential references, values are secrets.
#[uniffi::export(with_foreign)]
pub trait SecretVault: Send + Sync {
    fn get(&self, key: String) -> Option<String>;
    fn set(&self, key: String, value: String);
    fn delete(&self, key: String);
}

/// Adapts a foreign [`SecretVault`] to `camdeck_core::secret::SecretStore`.
pub struct VaultStore {
    vault: Arc<dyn SecretVault>,
}

impl VaultStore {
    pub fn new(vault: Arc<dyn SecretVault>) -> Self {
        Self { vault }
    }
}

/// Foreign code may throw; a panic in the callback must not cross into engine threads.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, SecretError> {
    catch_unwind(AssertUnwindSafe(f))
        .map_err(|_| SecretError::Unavailable("vault callback failed".into()))
}

impl SecretStore for VaultStore {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
        let key = r.as_str().to_owned();
        match guarded(|| self.vault.get(key))? {
            Some(value) => Ok(SecretString::from(value)),
            None => Err(SecretError::NotFound),
        }
    }

    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
        let value = s.expose_secret();
        if value.len() > MAX_SECRET_BYTES {
            return Err(SecretError::TooLarge);
        }
        let (key, value) = (r.as_str().to_owned(), value.to_owned());
        guarded(|| self.vault.set(key, value))
    }

    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
        let key = r.as_str().to_owned();
        guarded(|| self.vault.delete(key))
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::SecretVault;

    /// In-memory vault for tests; clones share the same map.
    #[derive(Default)]
    pub struct FakeVault {
        pub map: Mutex<HashMap<String, String>>,
        pub panic_on_get: std::sync::atomic::AtomicBool,
    }

    impl SecretVault for FakeVault {
        fn get(&self, key: String) -> Option<String> {
            if self.panic_on_get.load(std::sync::atomic::Ordering::SeqCst) {
                panic!("vault exploded");
            }
            self.map.lock().unwrap().get(&key).cloned()
        }
        fn set(&self, key: String, value: String) {
            self.map.lock().unwrap().insert(key, value);
        }
        fn delete(&self, key: String) {
            self.map.lock().unwrap().remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::fake::FakeVault;
    use super::*;

    fn store() -> (Arc<FakeVault>, VaultStore) {
        let vault = Arc::new(FakeVault::default());
        (vault.clone(), VaultStore::new(vault))
    }

    #[test]
    fn round_trip_uses_the_credential_ref_as_key() {
        let (vault, store) = store();
        let r = CredentialRef::lan("abc");
        store
            .set(&r, &SecretString::from("pw-1".to_owned()))
            .unwrap();
        assert_eq!(
            vault.map.lock().unwrap().get("lan/abc").map(String::as_str),
            Some("pw-1")
        );
        assert_eq!(store.get(&r).unwrap().expose_secret(), "pw-1");
        store.delete(&r).unwrap();
        assert_eq!(store.get(&r).unwrap_err(), SecretError::NotFound);
    }

    #[test]
    fn oversized_secret_is_rejected_before_the_vault() {
        let (vault, store) = store();
        let big = SecretString::from("x".repeat(MAX_SECRET_BYTES + 1));
        assert_eq!(
            store.set(&CredentialRef::lan("abc"), &big).unwrap_err(),
            SecretError::TooLarge
        );
        assert!(vault.map.lock().unwrap().is_empty());
    }

    #[test]
    fn a_panicking_vault_becomes_unavailable() {
        let (vault, store) = store();
        vault.panic_on_get.store(true, Ordering::SeqCst);
        let err = store.get(&CredentialRef::lan("abc")).unwrap_err();
        assert_eq!(
            err,
            SecretError::Unavailable("vault callback failed".into())
        );
    }
}
