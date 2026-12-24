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
