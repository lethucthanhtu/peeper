//! Bridge sign-ins between the credential store and a round (ADR-0083).
//!
//! [`local_items`] reads the synced sign-in fields of each account this device has into items,
//! and [`Logins::apply`] writes pulled ones to the same refs, noting each sign-in whose account
//! this device does not have yet. The caller checks `[sync] sync_passwords` first. Nothing here
//! logs or formats a value; errors are logged by a fixed message only.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use camdeck_config::model::Config;
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::LocalItem;
use secrecy::ExposeSecret;

use super::bridge_login::{
    BridgeLoginPayload, PulledLogin, allowed_fields, login_ref, name_ok, pending_replays,
};
use super::secret::SecretValue;

/// The stored synced fields of `account` on `bridge`, by name. `None` when a field could not be
/// read, so a store fault never syncs a partial sign-in over a whole one.
fn stored_fields(
    store: &dyn SecretStore,
    bridge: &str,
    account: &str,
) -> Option<BTreeMap<String, SecretValue>> {
    let mut out = BTreeMap::new();
    for field in allowed_fields(bridge) {
        match store.get(&login_ref(bridge, account, field)) {
            Ok(s) => {
                if let Some(v) = SecretValue::new(s.expose_secret()) {
                    out.insert((*field).to_owned(), v);
                }
            }
            Err(SecretError::NotFound) => {}
            Err(_) => {
                tracing::warn!("a cloud sign-in could not be read for sync");
                return None;
            }
        }
    }
    Some(out)
}

/// One item per account of `cfg` whose needed sign-in fields are all stored here, salted with
/// `salt`. An account with only some of them is left out, so a partial sign-in never replaces a
/// whole one on another device; how many were left out is logged, never which.
pub fn local_items(store: &dyn SecretStore, cfg: &Config, salt: &str) -> Vec<LocalItem> {
    let (items, partial) = login_items(store, cfg, salt);
    if partial > 0 {
        tracing::warn!(
            partial,
            "cloud sign-ins missing a needed field were not synced"
        );
    }
    items
}

/// [`local_items`] and the number of accounts left out because a needed field is missing.
fn login_items(store: &dyn SecretStore, cfg: &Config, salt: &str) -> (Vec<LocalItem>, usize) {
    let (mut items, mut partial) = (Vec::new(), 0);
    for (bridge, b) in &cfg.bridges {
        for a in b.accounts.iter().filter(|a| name_ok(&a.account_id)) {
            let Some(fields) = stored_fields(store, bridge, &a.account_id) else {
                continue;
            };
            if fields.is_empty() {
                continue;
            }
            if !needed_fields(bridge).all(|f| fields.contains_key(f)) {
                partial += 1;
                continue;
            }
            let label = a.display_name.as_deref().unwrap_or(&a.account_id);
            let p = BridgeLoginPayload::of(bridge, &a.account_id, label, salt, fields);
            items.push(LocalItem {
                kind: RecordKind::Secret,
                local_id: p.local_id(),
                payload: p.encode(),
            });
        }
    }
    (items, partial)
}

/// The fields an account needs synced before another device can sign in to it by itself:
/// EZVIZ needs no region, which the sign-in form leaves empty for the default one.
fn needed_fields(bridge: &str) -> impl Iterator<Item = &'static str> {
    allowed_fields(bridge)
        .iter()
        .copied()
        .filter(|f| *f != "region")
}

/// A configured cloud account whose sign-in is not stored for sync on this device, so another
/// device of the person cannot sign in to it by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsyncedSignIn {
    /// The bridge id, such as `ezviz`.
    pub bridge: String,
    /// The account id the bridge gave the account.
    pub account_id: String,
    /// The name the account is shown with: its display name, or the id when it has none.
    pub label: String,
}

/// Each account of `cfg`, on a bridge with synced sign-ins, that lacks a needed sign-in field.
/// An account whose fields cannot be read is left out: a store fault is not a missing sign-in.
pub fn unsynced_sign_ins(store: &dyn SecretStore, cfg: &Config) -> Vec<UnsyncedSignIn> {
    let mut out = Vec::new();
    for (bridge, b) in &cfg.bridges {
        if allowed_fields(bridge).is_empty() {
            continue;
        }
        for a in b.accounts.iter().filter(|a| name_ok(&a.account_id)) {
            let Some(fields) = stored_fields(store, bridge, &a.account_id) else {
                continue;
            };
            if needed_fields(bridge).all(|f| fields.contains_key(f)) {
                continue;
            }
            out.push(UnsyncedSignIn {
                bridge: bridge.clone(),
                account_id: a.account_id.clone(),
                label: a
                    .display_name
                    .clone()
                    .unwrap_or_else(|| a.account_id.clone()),
            });
        }
    }
    out
}

/// The Imou bridge id. Its sign-in fields are also kept as the bridge's own credentials.
const IMOU: &str = "imou";

/// Copies the Imou `appId` and `appSecret` of each account of `cfg` that has no synced sign-in
/// field yet from the bridge's own credentials (`bridge/imou/<account>/<field>`) to the synced
/// refs, so an account signed in before sign-ins synced can sync too. Only these two fields are
/// read, never a token. An account with any synced field already, or missing either value, is
/// left alone. Returns how many accounts were copied. No network; values are never logged.
pub fn backfill_imou(store: &dyn SecretStore, cfg: &Config) -> usize {
    let Some(b) = cfg.bridges.get(IMOU) else {
        return 0;
    };
    b.accounts
        .iter()
        .filter(|a| name_ok(&a.account_id) && backfill_one(store, &a.account_id))
        .count()
}

/// [`backfill_imou`] for one account. A failed write removes the fields written before it, so
/// a partial sign-in never syncs.
fn backfill_one(store: &dyn SecretStore, account: &str) -> bool {
    let fields = allowed_fields(IMOU);
    let untouched = fields.iter().all(|f| {
        matches!(
            store.get(&login_ref(IMOU, account, f)),
            Err(SecretError::NotFound)
        )
    });
    if !untouched {
        return false;
    }
    let mut writes = Vec::new();
    for f in fields {
        let Ok(s) = store.get(&CredentialRef::bridge(IMOU, account, f)) else {
            return false;
        };
        if SecretValue::new(s.expose_secret()).is_none() {
            return false;
        }
        writes.push((login_ref(IMOU, account, f), Some(s)));
    }
    match write_all(store, &writes) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("a cloud sign-in could not be kept for sync: {e}");
            false
        }
    }
}

/// Why [`write_all`] stored none of its fields. Names no field, ref or value.
#[derive(Debug, thiserror::Error)]
pub enum LoginWriteError {
    /// A field could not be read first, so nothing was written.
    #[error("a stored sign-in field could not be read")]
    Read,
    /// A field could not be stored; the fields written before it were put back.
    #[error("a sign-in field could not be stored")]
    Write,
    /// A field could not be stored, and putting back the fields written before it failed too.
    #[error("a sign-in field could not be stored, nor the earlier fields put back")]
    Rollback,
}

/// Stores every `(ref, value)` of `writes`, deleting a ref whose value is `None`, or, on a failed
/// write, puts each field written before it back as it was (its old value, or deleted when it
/// had none).
pub(crate) fn write_all(
    store: &dyn SecretStore,
    writes: &[(CredentialRef, Option<SecretString>)],
) -> Result<(), LoginWriteError> {
    let mut before = Vec::with_capacity(writes.len());
    for (at, _) in writes {
        match store.get(at) {
            Ok(s) => before.push(Some(s)),
            Err(SecretError::NotFound) => before.push(None),
            Err(_) => return Err(LoginWriteError::Read),
        }
    }
    for (i, (at, value)) in writes.iter().enumerate() {
        let done = match value {
            Some(v) => store.set(at, v),
            None => delete(store, at),
        };
        if done.is_err() {
            return Err(if restore(store, &writes[..i], &before) {
                LoginWriteError::Write
            } else {
                LoginWriteError::Rollback
            });
        }
    }
    Ok(())
}

/// Puts each ref of `written` back to its value in `before`; whether all of them were.
fn restore(
    store: &dyn SecretStore,
    written: &[(CredentialRef, Option<SecretString>)],
    before: &[Option<SecretString>],
) -> bool {
    let mut all = true;
    for ((at, _), old) in written.iter().zip(before).rev() {
        let undone = match old {
            Some(s) => store.set(at, s),
            None => delete(store, at),
        };
        all &= undone.is_ok();
    }
    all
}

/// Deletes `at`; one that was never stored is deleted too.
fn delete(store: &dyn SecretStore, at: &CredentialRef) -> Result<(), SecretError> {
    match store.delete(at) {
        Err(SecretError::NotFound) => Ok(()),
        r => r,
    }
}

/// The sign-ins pulled during this app run (memory only; empty again after a restart).
#[derive(Default)]
pub struct Logins {
    pulled: Mutex<Vec<PulledLogin>>,
}

impl Logins {
    fn pulled(&self) -> MutexGuard<'_, Vec<PulledLogin>> {
        self.pulled.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Store the pulled sign-in `payload` held under `local_id`, all its fields or none of them.
    /// Skipped when unreadable, under another id or missing a needed field. Returns whether it
    /// was stored; only a stored sign-in is listed for replay.
    pub fn apply(&self, store: &dyn SecretStore, local_id: &str, payload: &[u8]) -> bool {
        let Some(p) = BridgeLoginPayload::decode(payload)
            .filter(|p| p.local_id() == local_id)
            .filter(|p| needed_fields(&p.bridge).all(|f| p.fields.contains_key(f)))
        else {
            return false;
        };
        let writes: Vec<_> = (p.fields.iter())
            .map(|(field, value)| {
                let at = login_ref(&p.bridge, &p.account, field);
                (at, Some(SecretString::from(value.expose())))
            })
            .collect();
        if let Err(e) = write_all(store, &writes) {
            tracing::warn!("a synced cloud sign-in was not stored: {e}");
            if matches!(e, LoginWriteError::Rollback) {
                // Not listed anywhere, "Delete synced data" could not find a partial sign-in.
                for field in allowed_fields(&p.bridge) {
                    if delete(store, &login_ref(&p.bridge, &p.account, field)).is_err() {
                        tracing::warn!("a field of a synced cloud sign-in stayed");
                    }
                }
            }
            return false;
        }
        let mut pulled = self.pulled();
        pulled.retain(|o| o.bridge != p.bridge || o.account != p.account);
        pulled.push(PulledLogin {
            bridge: p.bridge,
            account: p.account,
            label: p.label,
        });
        true
    }

    /// The pulled sign-ins whose account `cfg` does not have yet; see [`pending_replays`].
    pub fn pending(&self, cfg: &Config) -> Vec<PulledLogin> {
        pending_replays(cfg, &self.pulled())
    }
}

#[cfg(test)]
#[path = "bridge_login_store_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bridge_login_store_write_tests.rs"]
mod write_tests;
