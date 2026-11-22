//! Owner: T2. Secret wrapper re-exported from secrecy and size limits.

pub use secrecy::SecretString;

use crate::ids::CredentialRef;

/// Largest secret Windows Credential Manager accepts (CRED_MAX_CREDENTIAL_BLOB_SIZE).
pub const MAX_SECRET_BYTES: usize = 2560;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("secret not found")]
    NotFound,
    /// Platform error code/text; never contains secret material.
    #[error("secret store unavailable: {0}")]
    Unavailable(String),
    #[error("secret larger than {MAX_SECRET_BYTES} bytes")]
    TooLarge,
}

/// Blocking API; async callers wrap it in `spawn_blocking`.
pub trait SecretStore: Send + Sync {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError>;
    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError>;
    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError>;
}

/// RTSP credentials for one source. The secret is never in the URL.
#[derive(Clone, Debug)]
pub struct RtspAuth {
    pub username: Option<String>,
    pub secret: AuthSecret,
}

#[derive(Clone, Debug)]
pub enum AuthSecret {
    /// Normal case: resolved through the `SecretStore` at connect time.
    Ref(CredentialRef),
    /// Session-only secret; never persisted, never serialized.
    Ephemeral(SecretString),
}

#[cfg(feature = "test-support")]
pub use in_memory::InMemorySecretStore;

#[cfg(feature = "test-support")]
mod in_memory {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, MutexGuard};

    use secrecy::ExposeSecret;

    use super::{CredentialRef, MAX_SECRET_BYTES, SecretError, SecretStore, SecretString};

    /// In-memory store for tests, with a fault switch that makes every call `Unavailable`.
    #[derive(Debug, Default)]
    pub struct InMemorySecretStore {
        map: Mutex<HashMap<CredentialRef, SecretString>>,
        unavailable: AtomicBool,
    }

    impl InMemorySecretStore {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn set_unavailable(&self, unavailable: bool) {
            self.unavailable.store(unavailable, Ordering::SeqCst);
        }

        fn check(&self) -> Result<(), SecretError> {
            if self.unavailable.load(Ordering::SeqCst) {
                Err(SecretError::Unavailable("fault injected".into()))
            } else {
                Ok(())
            }
        }

        fn map(&self) -> MutexGuard<'_, HashMap<CredentialRef, SecretString>> {
            self.map.lock().unwrap_or_else(|e| e.into_inner())
        }
    }

    impl SecretStore for InMemorySecretStore {
        fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
            self.check()?;
            self.map()
                .get(r)
                .map(|s| SecretString::from(s.expose_secret()))
                .ok_or(SecretError::NotFound)
        }

        fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
            self.check()?;
            if s.expose_secret().len() > MAX_SECRET_BYTES {
                return Err(SecretError::TooLarge);
            }
            self.map()
                .insert(r.clone(), SecretString::from(s.expose_secret()));
            Ok(())
        }

        fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
            self.check()?;
            self.map()
                .remove(r)
                .map(|_| ())
                .ok_or(SecretError::NotFound)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "test-support")]
    #[test]
    fn in_memory_store_limits_and_faults() {
        let s = InMemorySecretStore::new();
        let r = CredentialRef::lan("u1");
        assert!(matches!(s.get(&r), Err(SecretError::NotFound)));
        assert!(matches!(
            s.set(&r, &SecretString::from("x".repeat(2561))),
            Err(SecretError::TooLarge)
        ));
        s.set(&r, &SecretString::from("x".repeat(2560))).unwrap();
        s.set_unavailable(true);
        assert!(matches!(s.get(&r), Err(SecretError::Unavailable(_))));
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn in_memory_store_round_trips_and_deletes() {
        use secrecy::ExposeSecret;
        let s = InMemorySecretStore::new();
        let r = CredentialRef::lan("u2");
        s.set(&r, &SecretString::from("FAKE-CODE-123")).unwrap();
        assert_eq!(s.get(&r).unwrap().expose_secret(), "FAKE-CODE-123");
        s.delete(&r).unwrap();
        assert!(matches!(s.get(&r), Err(SecretError::NotFound)));
    }

    #[test]
    fn secret_debug_is_redacted() {
        assert!(!format!("{:?}", SecretString::from("FAKE-CODE-123")).contains("FAKE"));
        let auth = RtspAuth {
            username: Some("admin".into()),
            secret: AuthSecret::Ephemeral(SecretString::from("FAKE-CODE-123")),
        };
        assert!(!format!("{auth:?}").contains("FAKE"));
    }
}
