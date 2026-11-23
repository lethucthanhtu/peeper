//! Owner: T16. RTSP credential handling inside media.
//!
//! The pipeline never sees a `CredentialRef`; the caller resolves it here first.

use std::sync::Arc;

use camdeck_core::error::Error;
use camdeck_core::secret::{AuthSecret, RtspAuth, SecretError, SecretStore};
use secrecy::SecretString;

/// The secret for `auth`. A stored secret is read in `spawn_blocking` (the store is
/// blocking); an ephemeral one is passed through without touching the store.
///
/// A LAN camera may have no password (ADR-0007): a missing `lan/` secret resolves to `None`
/// and the stream connects without credentials. If the camera then answers 401, the session
/// asks the user for the password. Other refs (bridges) still require their secret.
pub async fn resolve(
    store: Arc<dyn SecretStore>,
    auth: &RtspAuth,
) -> Result<Option<SecretString>, Error> {
    let cref = match &auth.secret {
        AuthSecret::Ephemeral(s) => return Ok(Some(s.clone())),
        AuthSecret::Ref(r) => r.clone(),
    };
    let optional = cref.as_str().starts_with("lan/");
    let got = tokio::task::spawn_blocking(move || store.get(&cref))
        .await
        .map_err(|e| Error::Internal(format!("secret lookup task failed: {e}")))?;
    match got {
        Ok(s) => Ok(Some(s)),
        Err(SecretError::NotFound) if optional => Ok(None),
        Err(SecretError::NotFound) => Err(Error::Auth { user_action: true }),
        Err(SecretError::Unavailable(why)) => Err(Error::SecretStoreUnavailable(why)),
        Err(SecretError::TooLarge) => Err(Error::Internal("stored secret too large".into())),
    }
}
