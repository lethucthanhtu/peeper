//! Deleting the stored password of a LAN camera.

use camdeck_core::ids::{CredentialRef, DeviceId};
use camdeck_core::secret::{SecretError, SecretStore};

/// Deletes the stored secret of an existing LAN camera. A missing secret is not an error; the
/// error text never contains the secret.
pub fn clear(id: &DeviceId, store: &dyn SecretStore) -> Result<(), String> {
    let uuid = id
        .as_str()
        .strip_prefix("lan:")
        .ok_or_else(|| "not a LAN camera".to_owned())?;
    match store.delete(&CredentialRef::lan(uuid)) {
        Ok(()) | Err(SecretError::NotFound) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use camdeck_core::secret::InMemorySecretStore;
    use secrecy::SecretString;

    use super::*;

    fn store_with_secret(r: &CredentialRef) -> InMemorySecretStore {
        let store = InMemorySecretStore::new();
        store.set(r, &SecretString::from("fake-secret")).unwrap();
        store
    }

    #[test]
    fn a_stored_secret_is_deleted() {
        let r = CredentialRef::lan("cam");
        let store = store_with_secret(&r);
        assert_eq!(clear(&DeviceId::new("lan:cam"), &store), Ok(()));
        assert!(matches!(store.get(&r), Err(SecretError::NotFound)));
    }

    #[test]
    fn nothing_stored_is_not_an_error() {
        let store = InMemorySecretStore::new();
        assert_eq!(clear(&DeviceId::new("lan:cam"), &store), Ok(()));
    }

    #[test]
    fn a_camera_that_is_not_lan_is_refused_and_keeps_its_secret() {
        let r = CredentialRef::lan("cam");
        let store = store_with_secret(&r);
        assert_eq!(
            clear(&DeviceId::new("ezviz:cam"), &store),
            Err("not a LAN camera".to_owned())
        );
        assert!(store.get(&r).is_ok());
    }

    #[test]
    fn a_store_error_is_passed_on_without_the_secret() {
        let store = store_with_secret(&CredentialRef::lan("cam"));
        store.set_unavailable(true);
        let error = clear(&DeviceId::new("lan:cam"), &store).unwrap_err();
        assert!(error.contains("fault injected"), "{error}");
        assert!(!error.contains("fake-secret"), "{error}");
    }
}
