//! Keeping each data folder's sync account apart (ADR-0063, "One account per data folder").
//!
//! The OS credential store is shared by every Peeper profile of a Windows user, so a global
//! entry name would let a second data folder (`CAMDECK_HOME`) open signed in to the first one's
//! account, with its keys. Each data folder therefore gets a random profile id, kept in the folder
//! itself, and [`ProfileSecrets`] files every `camdeck-sync/` credential under that id. The id is
//! not secret and carries nothing about the folder: never log the folder path in its place.

use std::io;
use std::path::Path;
use std::sync::Arc;

use camdeck_config::atomic::write_atomic;
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_sync::keys;

use super::session::SESSION_REF;
use crate::sync_keys::DEVICE_ID_NAME;

/// File in the data folder that holds its profile id.
pub const PROFILE_ID_FILE: &str = "sync-profile-id";

/// Credentials under this prefix belong to one profile; everything else is shared as before.
const SYNC_PREFIX: &str = "camdeck-sync/";

/// The profile id of the data folder `home`, created on first use. A file that is there but does
/// not hold an id is an error, not a reason to start over: replacing it would silently sign the
/// profile out and orphan its keys.
pub fn profile_id(home: &Path) -> io::Result<String> {
    let path = home.join(PROFILE_ID_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => uuid::Uuid::try_parse(text.trim())
            .map(|id| id.to_string())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "sync profile id is damaged")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let id = uuid::Uuid::new_v4().to_string();
            write_atomic(&path, id.as_bytes())?;
            Ok(id)
        }
        Err(e) => Err(e),
    }
}

/// A [`SecretStore`] that files `camdeck-sync/<name>` as `camdeck-sync/<profile id>/<name>` and
/// passes every other credential through unchanged.
pub struct ProfileSecrets {
    inner: Arc<dyn SecretStore>,
    profile: String,
}

impl ProfileSecrets {
    pub fn new(inner: Arc<dyn SecretStore>, profile: String) -> ProfileSecrets {
        ProfileSecrets { inner, profile }
    }

    fn scoped(&self, r: &CredentialRef) -> CredentialRef {
        match r.as_str().strip_prefix(SYNC_PREFIX) {
            Some(rest) => CredentialRef::new(format!("{SYNC_PREFIX}{}/{rest}", self.profile)),
            None => r.clone(),
        }
    }
}

impl SecretStore for ProfileSecrets {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
        self.inner.get(&self.scoped(r))
    }

    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
        self.inner.set(&self.scoped(r), s)
    }

    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
        self.inner.delete(&self.scoped(r))
    }
}

/// The fixed-name sync credentials written before entries were kept per profile. Pairing
/// replies (`sync/pair-resp/...`) are short-lived and not carried over.
fn legacy_names() -> Vec<String> {
    let session = SESSION_REF.strip_prefix(SYNC_PREFIX).unwrap_or(SESSION_REF);
    [
        session,
        DEVICE_ID_NAME,
        keys::DEVICE_SECRET_NAME,
        keys::KEYRING_NAME,
        keys::ACCOUNT_PIN_NAME,
        keys::PAIR_NONCE_NAME,
        keys::PAIR_APPROVER_NAME,
        keys::PAIR_CONFIRMED_NAME,
    ]
    .iter()
    .map(|n| format!("{SYNC_PREFIX}{n}"))
    .collect()
}

/// Moves the global sync credentials of an older version into `scoped`. Call it for the default
/// data folder only: a separate profile must start signed out. An entry the profile already has
/// is kept and the global one left alone; a global entry is removed only once its copy is stored.
/// Returns how many entries moved.
pub fn adopt_global(global: &dyn SecretStore, scoped: &ProfileSecrets) -> usize {
    let mut moved = 0;
    for name in legacy_names() {
        let r = CredentialRef::new(name);
        let Ok(secret) = global.get(&r) else { continue };
        if !matches!(scoped.get(&r), Err(SecretError::NotFound)) {
            continue;
        }
        if scoped.set(&r, &secret).is_ok() && global.delete(&r).is_ok() {
            moved += 1;
        }
    }
    moved
}

/// The secret store sync uses for the data folder `home`. `default_home` is true when no
/// `CAMDECK_HOME` is set; only then are an older version's global entries taken over.
pub fn sync_secrets(
    inner: Arc<dyn SecretStore>,
    home: &Path,
    default_home: bool,
) -> io::Result<Arc<dyn SecretStore>> {
    let scoped = ProfileSecrets::new(inner.clone(), profile_id(home)?);
    if default_home {
        let moved = adopt_global(inner.as_ref(), &scoped);
        if moved > 0 {
            tracing::info!(
                moved,
                "sync credentials moved to this data folder's profile"
            );
        }
    }
    Ok(Arc::new(scoped))
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
