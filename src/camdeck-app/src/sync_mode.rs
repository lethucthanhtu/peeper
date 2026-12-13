//! The local half of the Easy/Strict switch (ADR-0077, decision 2A): whether this PC may sync
//! camera passwords.
//!
//! Camera passwords (the `secret` kind of ADR-0066) sync only while the account is Strict. The
//! answer must not come from the server: [`crate::sync_keys::DirectoryKeys::mode`] is what the
//! server says, and a server that turned Easy on behind the user's back (or a stale row) would
//! then switch password sync on. So the gate rests on a flag that only this device writes, after
//! this device itself made the account Strict: by [`DirectoryKeys::set_mode`] or by setting up a
//! build without escrow. A missing, unreadable or odd flag means "not Strict".
//!
//! There is no `secret` record kind in `camdeck-sync` yet (`RecordKind::parse("secret")` is
//! `None`); when it lands, its push and pull must call [`secret_sync_allowed`] first.
//!
//! [`DirectoryKeys::set_mode`]: crate::sync_keys::DirectoryKeys::set_mode

use camdeck_sync::keys::LocalKeyStore;

/// Where the flag lives, next to the other local sync state (see `forget_all_local`).
pub const STRICT_CONFIRMED_NAME: &str = "sync/strict-confirmed";

const SET: &[u8] = b"1";

/// This device confirmed that the account is Strict.
pub fn mark_strict(store: &dyn LocalKeyStore) {
    // A store that cannot save leaves the flag missing, which means "not Strict": safe.
    let _ = store.save(STRICT_CONFIRMED_NAME, SET);
}

/// The account is not known to be Strict any more, or this device forgot it.
pub fn clear_strict(store: &dyn LocalKeyStore) {
    store.delete(STRICT_CONFIRMED_NAME);
}

/// May camera passwords sync from this PC? Only when this device confirmed Strict. Reads local
/// state only: no network and no server answer.
pub fn secret_sync_allowed(store: &dyn LocalKeyStore) -> bool {
    matches!(store.load(STRICT_CONFIRMED_NAME), Ok(Some(v)) if v.as_slice() == SET)
}

#[cfg(test)]
mod tests;
