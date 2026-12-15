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

/// One item per account of `cfg` that has synced sign-in fields stored here, salted with `salt`.
pub fn local_items(store: &dyn SecretStore, cfg: &Config, salt: &str) -> Vec<LocalItem> {
    let mut items = Vec::new();
    for (bridge, b) in &cfg.bridges {
        for a in b.accounts.iter().filter(|a| name_ok(&a.account_id)) {
            let Some(fields) = stored_fields(store, bridge, &a.account_id) else {
                continue;
            };
            if fields.is_empty() {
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
    items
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
    let mut values = Vec::new();
    for f in fields {
        let Ok(s) = store.get(&CredentialRef::bridge(IMOU, account, f)) else {
            return false;
        };
        let Some(v) = SecretValue::new(s.expose_secret()) else {
            return false;
        };
        values.push((*f, v));
    }
    for (i, (f, v)) in values.iter().enumerate() {
        if store
            .set(
                &login_ref(IMOU, account, f),
                &SecretString::from(v.expose()),
            )
            .is_err()
        {
            tracing::warn!("a cloud sign-in could not be kept for sync");
            for (done, _) in &values[..i] {
                let _ = store.delete(&login_ref(IMOU, account, done));
            }
            return false;
        }
    }
    true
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

    /// Store the pulled sign-in `payload` held under `local_id`. Skipped when unreadable or
    /// under another id. Returns whether every field was stored.
    pub fn apply(&self, store: &dyn SecretStore, local_id: &str, payload: &[u8]) -> bool {
        let Some(p) = BridgeLoginPayload::decode(payload).filter(|p| p.local_id() == local_id)
        else {
            return false;
        };
        let mut all = true;
        for (field, value) in &p.fields {
            let at = login_ref(&p.bridge, &p.account, field);
            if store.set(&at, &SecretString::from(value.expose())).is_err() {
                tracing::warn!("a synced cloud sign-in could not be stored");
                all = false;
            }
        }
        if all {
            let mut pulled = self.pulled();
            pulled.retain(|o| o.bridge != p.bridge || o.account != p.account);
            pulled.push(PulledLogin {
                bridge: p.bridge,
                account: p.account,
                label: p.label,
            });
        }
        all
    }

    /// The pulled sign-ins whose account `cfg` does not have yet; see [`pending_replays`].
    pub fn pending(&self, cfg: &Config) -> Vec<PulledLogin> {
        pending_replays(cfg, &self.pulled())
    }
}

#[cfg(test)]
#[path = "bridge_login_store_tests.rs"]
mod tests;
