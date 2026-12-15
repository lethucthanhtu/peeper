//! Cloud sign-ins made before they synced (ADR-0083): at startup and after each record round,
//! this device looks at its configured cloud accounts.
//!
//! An Imou account keeps its `appId` and `appSecret` as the bridge's own credentials, so they are
//! copied to the synced refs without asking anyone ([`backfill_imou`]), and a round is asked for.
//! An EZVIZ account keeps only session tokens, so it cannot sync until the person signs in to it
//! once more; the state gets the list of such accounts and the UI shows a notice. No network.

use camdeck_config::model::Config;
use camdeck_core::secret::SecretStore;

use super::Runtime;
use super::runtime::Notifier;
use crate::record_sync::bridge_login_store::{backfill_imou, unsynced_sign_ins};
use crate::state::{AppState, Msg};

/// Copies what can be copied and sends the accounts still without a synced sign-in, off the UI
/// thread. Nothing runs while the cloud is off; nothing is copied while passwords do not sync or
/// no Peeper account is signed in, so a sign-in forgotten by "Delete synced data" stays forgotten.
pub(super) fn refresh(state: &AppState, rt: &Runtime) {
    if state.settings.cloud_off {
        return;
    }
    let copy = state.settings.sync_passwords && state.sync.account.is_some();
    let store = rt.store.clone();
    let (cfg, file) = (state.to_config(), rt.config.clone());
    let n = rt.notifier();
    rt.handle.spawn_blocking(move || {
        // Bridges save new accounts to the file directly, so the state may not list them yet.
        let cfg = super::records::with_disk_accounts(cfg, &file.load_config().value);
        check(&*store, &cfg, copy, &n);
    });
}

/// [`refresh`] once the config is read: backfill when `copy`, ask for a round when something was
/// copied, then send the list.
fn check(store: &dyn SecretStore, cfg: &Config, copy: bool, n: &Notifier) {
    if copy && backfill_imou(store, cfg) > 0 {
        n.send(Msg::SyncSoon);
    }
    n.send(Msg::BridgeSignInsUnsynced(unsynced_sign_ins(store, cfg)));
}

#[cfg(test)]
#[path = "bridge_backfill_tests.rs"]
mod tests;
