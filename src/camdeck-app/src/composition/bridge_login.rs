//! Bridge sign-ins kept for sync, app side (ADR-0083): what a person typed to sign in to a
//! cloud account is stored under `bridge-login/<bridge>/<account>/<field>` once the sign-in
//! completes, so the next record round can carry it to their other devices.
//!
//! Only the fields [`allowed_fields`] names are kept, and only while `[sync] sync_passwords` is
//! on; codes, CAPTCHA answers and tokens never are. **Delete synced data** and a local sign-out
//! of an account delete these refs on this device only; vendor sessions and tokens stay.
//! Values never reach a log or `Debug` output.
//!
//! The switch is read when a step is submitted: turning it off drops what was kept so far,
//! but a submit already on its way still stores (sync checks the switch again before a push).
//! **Delete synced data** reaches the accounts in the config file only; sign-ins pulled for an
//! account this device does not have yet are deleted by `bridge_replay::forget` from the pulled
//! list and the ledger (the secret store cannot list refs by prefix).

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::Arc;

use camdeck_bridge::host::{FieldKind, LoginStep};
use camdeck_core::error::Error;
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_core::sync::lock;
use secrecy::ExposeSecret;

use super::Runtime;
use super::runtime::{LoginMaps, Notifier, PendingLogin, on_login_step};
use crate::i18n;
use crate::record_sync::bridge_login::{allowed_fields, login_ref};
use crate::record_sync::bridge_login_store::{LoginWriteError, write_all};
use crate::state::{AccountOp, AppState, BannerKind, Msg};

/// The allowed fields typed during one sign-in, kept until it completes or ends.
pub(super) struct Capture {
    store: Arc<dyn SecretStore>,
    fields: BTreeMap<String, SecretString>,
}

impl fmt::Debug for Capture {
    /// Names only, never values.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Capture")
            .field("fields", &self.fields.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl PendingLogin {
    /// A sign-in waiting on `step`, with nothing typed yet.
    pub(super) fn of(login_id: String, secret_fields: HashSet<String>, step: LoginStep) -> Self {
        Self {
            login_id,
            secret_fields,
            step,
            capture: None,
        }
    }
}

/// Takes the pending sign-in of `bridge` for a submit of `typed`. While `[sync]
/// sync_passwords` is on it keeps the allowed fields the shown step asked for, next to those
/// of earlier steps, for [`finish_submit`]; while it is off it keeps none.
pub(super) fn take_pending(
    state: &AppState,
    rt: &Runtime,
    bridge: &str,
    typed: &BTreeMap<String, SecretString>,
) -> Option<PendingLogin> {
    let mut pending = lock(&rt.logins).remove(bridge)?;
    let kept = pending.capture.take();
    pending.capture = if state.settings.sync_passwords {
        capture(&rt.store, bridge, &pending.step, kept, typed)
    } else {
        None
    };
    Some(pending)
}

fn capture(
    store: &Arc<dyn SecretStore>,
    bridge: &str,
    shown: &LoginStep,
    kept: Option<Capture>,
    typed: &BTreeMap<String, SecretString>,
) -> Option<Capture> {
    let LoginStep::UserInput { fields: asked, .. } = shown else {
        return kept;
    };
    let mut c = kept.unwrap_or_else(|| Capture {
        store: store.clone(),
        fields: BTreeMap::new(),
    });
    let allowed = allowed_fields(bridge);
    // A CAPTCHA answer is never kept, whatever its field is called.
    let asked = asked.iter().filter(|f| f.kind != FieldKind::Captcha);
    for name in asked.map(|f| f.name.as_str()) {
        if let (true, Some(value)) = (allowed.contains(&name), typed.get(name)) {
            c.fields.insert(name.to_owned(), value.clone());
        }
    }
    (!c.fields.is_empty()).then_some(c)
}

/// Hands the answer to a submit on to [`on_login_step`]. A completed sign-in first stores the
/// kept fields under its account; a step that asks for more keeps them with its pending
/// sign-in for the next submit.
pub(super) fn finish_submit(
    maps: &LoginMaps,
    bridge: &str,
    capture: Option<Capture>,
    step: Result<LoginStep, Error>,
    n: &Notifier,
) {
    let carry = match (&step, capture) {
        (Ok(LoginStep::Complete { account_id, .. }), Some(c)) => {
            keep(&c, bridge, account_id, n);
            None
        }
        (Ok(LoginStep::UserInput { .. }), c) => c,
        _ => None,
    };
    on_login_step(maps, bridge, carry, step, n);
}

impl Capture {
    /// Stores the kept fields of `account`, and deletes an allowed field this sign-in left
    /// empty so the stored set matches the last sign-in. All of it or, on a refusal, none:
    /// the fields changed before it are put back.
    fn store_for(&self, bridge: &str, account: &str) -> Result<(), LoginWriteError> {
        let writes: Vec<_> = (allowed_fields(bridge).iter())
            .map(|name| {
                let value = self.fields.get(*name);
                let value = value.filter(|v| !v.expose_secret().is_empty()).cloned();
                (login_ref(bridge, account, name), value)
            })
            .collect();
        write_all(&*self.store, &writes)
    }
}

/// Stores the kept sign-in of `account`, trying once more when the store refuses, and asks for
/// a round soon. When it still refuses, the user sees why; signing in again tries anew. A
/// sign-in whose old fields could not be put back is forgotten, so a mix never syncs.
fn keep(c: &Capture, bridge: &str, account: &str, n: &Notifier) {
    let first = c.store_for(bridge, account);
    let torn = matches!(first, Err(LoginWriteError::Rollback));
    match first.or_else(|_| c.store_for(bridge, account)) {
        Ok(()) => {
            n.send(Msg::BridgeSignInSettled(bridge.into(), account.into()));
            n.send(Msg::SyncSoon);
        }
        Err(e) => {
            if torn || matches!(e, LoginWriteError::Rollback) {
                forget(&*c.store, bridge, account);
            }
            tracing::warn!("keeping a cloud sign-in for sync failed: {e}");
            n.banner(BannerKind::Warning, i18n::sync_passwords::keep_failed());
        }
    }
}

/// **Delete synced data**: deletes the kept sign-ins of every configured account, read from the
/// config file (bridges save new accounts to it directly, so the state may not list them yet).
/// Accounts, vendor sessions and tokens stay (ADR-0083 decision 3).
pub(super) fn forget_all(rt: &Runtime) {
    for (bridge, cfg) in &rt.config.load_config().value.bridges {
        for account in &cfg.accounts {
            forget(&*rt.store, bridge, &account.account_id);
        }
    }
}

/// A sign-out of `account` forgets its kept sign-in on this device only (ADR-0083 decision 4),
/// and asks for a round soon.
pub(super) fn on_account_op(
    rt: &Runtime,
    n: &Notifier,
    bridge: &str,
    account: &str,
    op: AccountOp,
) {
    if op == AccountOp::Logout {
        forget(&*rt.store, bridge, account);
        n.send(Msg::BridgeSignInSettled(bridge.into(), account.into()));
        n.send(Msg::SyncSoon);
    }
}

fn forget(store: &dyn SecretStore, bridge: &str, account: &str) {
    for name in allowed_fields(bridge) {
        if gone(store.delete(&login_ref(bridge, account, name))).is_err() {
            tracing::warn!("forgetting a kept cloud sign-in failed");
        }
    }
}

/// A cloud camera's verification code was saved: the user is told, and a round soon carries it
/// to their other devices (ADR-0084).
pub(super) fn device_key_saved(n: &Notifier) {
    n.banner(BannerKind::Success, i18n::verify_code_saved());
    n.send(Msg::SyncSoon);
}

/// A delete of a ref that was never stored is done too.
fn gone(r: Result<(), SecretError>) -> Result<(), SecretError> {
    match r {
        Err(SecretError::NotFound) => Ok(()),
        r => r,
    }
}

#[cfg(test)]
#[path = "bridge_login_tests.rs"]
mod tests;
