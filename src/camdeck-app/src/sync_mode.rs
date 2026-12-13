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
//! The flag names the account it was made for (a hash of the sign-in email: the account key
//! itself changes with every rotation, the email does not). Another account signing in on this
//! PC, or a switch that finished after a sign-out, therefore never opens the gate: the gate
//! compares the flag with the account that asks. The server may only close the gate (an Easy
//! answer clears the flag, see [`DirectoryKeys::mode`]), never open it.
//!
//! There is no `secret` record kind in `camdeck-sync` yet (`RecordKind::parse("secret")` is
//! `None`); when it lands, its push and pull must call [`secret_sync_allowed`] first.
//!
//! [`DirectoryKeys::set_mode`]: crate::sync_keys::DirectoryKeys::set_mode
//! [`DirectoryKeys::mode`]: crate::sync_keys::DirectoryKeys::mode

use camdeck_sync::keys::LocalKeyStore;
use sha2::{Digest as _, Sha256};

use crate::sync_flow::Account;

/// Where the flag lives, next to the other local sync state (see `forget_all_local`).
pub const STRICT_CONFIRMED_NAME: &str = "sync/strict-confirmed";

/// Who an account is, for the local flags that belong to one account: a hash of the email,
/// trimmed and lower-cased. A tag, not a secret: a hash of an email can be guessed with a dictionary.
pub fn account_tag(account: &Account) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"camdeck-account-v1:");
    hash.update(account.email.trim().to_lowercase().as_bytes());
    hash.finalize().into()
}

/// This device confirmed that `account` is Strict.
pub fn mark_strict(store: &dyn LocalKeyStore, account: &Account) {
    // A store that cannot save leaves the flag missing, which means "not Strict": safe.
    let _ = store.save(STRICT_CONFIRMED_NAME, &account_tag(account));
}

/// The account is not known to be Strict any more, or this device forgot it.
pub fn clear_strict(store: &dyn LocalKeyStore) {
    store.delete(STRICT_CONFIRMED_NAME);
}

/// May camera passwords of `account` sync from this PC? Only when this device confirmed Strict
/// for that same account. Reads local state only: no network and no server answer.
pub fn secret_sync_allowed(store: &dyn LocalKeyStore, account: &Account) -> bool {
    matches!(
        store.load(STRICT_CONFIRMED_NAME),
        Ok(Some(v)) if v.as_slice() == account_tag(account)
    )
}

#[cfg(test)]
mod tests;
