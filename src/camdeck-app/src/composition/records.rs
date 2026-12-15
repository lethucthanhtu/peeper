//! Record sync effects (ADR-0063): both phases of a round off the UI thread, the hint that a
//! local edit should sync soon, and the round timer.
//!
//! Nothing here reads or logs the synced values: the config goes from the UI thread to
//! [`crate::record_sync::runner::RecordSync`] and the pulled changes come back as
//! [`Pulled`], whose `Debug` prints only a count.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use camdeck_config::model::Config;
use camdeck_config::store::ConfigStore;
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::SecretStore;
use camdeck_lan::provider::LanProvider;
use camdeck_sync::records::merge::Change;

use super::Runtime;
use crate::record_sync::apply::Pulled;
use crate::record_sync::bridge_account;
use crate::record_sync::guard::Base;
use crate::record_sync::mapper;
use crate::record_sync::schedule::TICK_SECS;
use crate::state::{AppState, Msg};
use crate::sync_flow::Account;

/// Phase one: check the session, then pull and merge. Answers with [`Msg::SyncPulled`].
pub(super) fn run(state: &AppState, rt: &Runtime, account: Account) {
    let service = rt.sync.clone();
    let records = rt.records.clone();
    let (cfg, file) = (state.to_config(), rt.config.clone());
    let cloud_off = state.settings.cloud_off;
    let n = rt.notifier();
    rt.handle.spawn_blocking(move || {
        // The app guards its own edits against the items as the app state holds them.
        let edits = Base::of(&mapper::edit_items(&cfg));
        let result = service
            .check(&account)
            .and_then(|()| records.pull(&synced(cfg, &file)))
            .inspect(|(changes, _)| {
                if !cloud_off {
                    keep_accounts(&file, changes);
                }
            })
            .map(|(changes, _)| Pulled(changes, edits));
        n.send(Msg::SyncPulled(result));
    });
}

/// Phase two: push the config the pulled changes left. Answers with [`Msg::SyncFinished`].
/// Pulled cloud sign-ins are replayed first (ADR-0083).
pub(super) fn push(state: &AppState, rt: &Runtime) {
    super::bridge_replay::after_round(state, rt);
    let records = rt.records.clone();
    let (cfg, file) = (state.to_config(), rt.config.clone());
    let n = rt.notifier();
    rt.handle.spawn_blocking(move || {
        n.send(Msg::SyncFinished(records.push(&synced(cfg, &file))));
    });
}

/// The config was saved: if a synced field changed, ask for a round soon.
pub(super) fn saved(state: &AppState, rt: &Runtime) {
    if state.settings.cloud_off || state.sync.account.is_none() {
        return;
    }
    let records = rt.records.clone();
    let (cfg, file) = (state.to_config(), rt.config.clone());
    let n = rt.notifier();
    rt.handle.spawn_blocking(move || {
        if records.dirty(&synced(cfg, &file)) {
            n.send(Msg::SyncSoon);
        }
    });
}

/// Writes the pulled cloud accounts (as shells, never credentials) and camera links to the
/// config file, where bridges keep their accounts (ADR-0084), after keeping the links this device
/// inferred before them. Saves only when something changed.
fn keep_accounts(file: &ConfigStore, changes: &[Change]) {
    let keep =
        |disk: &mut Config| bridge_account::keep_links(disk) + bridge_account::apply(disk, changes);
    if keep(&mut file.load_config().value) == 0 {
        return;
    }
    if file
        .modify_config(|disk| {
            keep(disk);
        })
        .is_err()
    {
        tracing::warn!("could not save the pulled cloud accounts");
    }
}

/// `cfg` with the bridge accounts and camera links of `disk`, the config file: bridges save
/// accounts there directly through [`ConfigStore`]'s
/// [`BridgeAccountStore`](camdeck_bridge::host::provider::BridgeAccountStore) impl, so the copy
/// in the state may be stale.
pub(super) fn with_disk_accounts(mut cfg: Config, disk: &Config) -> Config {
    cfg.camera_accounts = disk.camera_accounts.clone();
    // A link outlives its camera only until the next save.
    let cameras = &cfg.camera;
    cfg.camera_accounts
        .retain(|id, _| cameras.iter().any(|c| c.id.as_str() == id));
    for (id, b) in &mut cfg.bridges {
        b.accounts = disk
            .bridges
            .get(id)
            .map(|d| d.accounts.clone())
            .unwrap_or_default();
    }
    for (id, d) in &disk.bridges {
        cfg.bridges.entry(id.clone()).or_insert_with(|| d.clone());
    }
    cfg
}

/// `cfg` as a round syncs it: with the bridge accounts of the config file.
fn synced(cfg: Config, file: &ConfigStore) -> Config {
    with_disk_accounts(cfg, &file.load_config().value)
}

/// The account signed out: drop the round in flight now, so a phase still running cannot
/// finish it under the next account, and with `forget_data` the record sync state too.
pub(super) fn signed_out(rt: &Runtime, forget_data: bool) {
    rt.records.cancel();
    if forget_data {
        forget(rt);
    }
}

/// Drops the round in flight and this data folder's record sync state, the cloud sign-ins kept
/// for sync (ADR-0083) and the pulled camera verification codes (ADR-0084), also when the
/// account is signed in.
pub(super) fn forget(rt: &Runtime) {
    super::bridge_replay::forget(rt);
    super::bridge_login::forget_all(rt);
    crate::record_sync::device_key::forget_pulled(&*rt.store);
    let records = rt.records.clone();
    rt.handle.spawn_blocking(move || records.forget());
}

/// Deletes the stored password of LAN camera `id` now, on this thread: the save and tile restart
/// that follow must not find it.
pub(super) fn forget_lan_secret(rt: &Runtime, id: &DeviceId) {
    forget_secret(&*rt.store, &rt.lan, id);
}

/// Deletes the stored password of `id`. When the store refuses, the old password is still there,
/// so the live device is told at once that it belongs to an old target and must not be used:
/// it opens no stream with it and the ONVIF client does not read it. The saved camera already
/// asks for a new password, which replaces the old one.
fn forget_secret(store: &dyn SecretStore, lan: &LanProvider, id: &DeviceId) {
    if crate::ui::add_camera::clear_secret(id, store).is_ok() {
        return;
    }
    tracing::warn!("could not delete a camera password after its address changed");
    if let Some(device) = lan.device(id) {
        device.set_needs_secret(true);
    }
}

/// Sends [`Msg::SyncTick`] every `period` while `planned` is set.
async fn run_sync_ticker(
    notifier: super::runtime::Notifier,
    planned: Arc<AtomicBool>,
    period: Duration,
) {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        if planned.load(Ordering::Acquire) {
            notifier.send(Msg::SyncTick);
        }
    }
}

impl Runtime {
    /// Starts the record sync timer. It stays silent while no round is planned
    /// ([`Self::set_sync_planned`]), so an idle app does not wake up for it.
    pub fn start_sync_ticker(&mut self) {
        if self.sync_task.is_some() {
            return;
        }
        let handle = self.handle.spawn(run_sync_ticker(
            self.notifier(),
            self.sync_planned.clone(),
            Duration::from_secs(TICK_SECS),
        ));
        self.sync_task = Some(handle.abort_handle());
    }

    /// Whether an automatic round is planned, so the timer ticks.
    pub fn set_sync_planned(&self, planned: bool) {
        self.sync_planned.store(planned, Ordering::Release);
    }
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod disk_tests;

#[cfg(test)]
mod tests {
    use camdeck_core::ids::{CredentialRef, PresetKey};
    use camdeck_core::secret::{InMemorySecretStore, SecretError, SecretString};
    use camdeck_core::traits::DeviceSpec;
    use camdeck_lan::provider::LanDeviceConfig;

    use super::*;

    fn provider_with_a_password(store: &Arc<InMemorySecretStore>) -> (LanProvider, DeviceId) {
        let id = DeviceId::new("lan:aa");
        store
            .set(&CredentialRef::lan("aa"), &SecretString::from("OLD-FAKE"))
            .expect("store the old password");
        let lan = LanProvider::new(store.clone(), None);
        lan.load([LanDeviceConfig {
            id: id.clone(),
            spec: DeviceSpec {
                name: "Front door".into(),
                host: "192.0.2.10".into(),
                rtsp_port: 554,
                onvif_port: 80,
                username: Some("viewer".into()),
                preset: PresetKey::new("generic"),
                main_path: None,
                sub_path: None,
                secret: None,
            },
            needs_secret: false,
        }]);
        (lan, id)
    }

    #[test]
    fn a_forgotten_password_is_gone_from_the_store() {
        let store = Arc::new(InMemorySecretStore::new());
        let (lan, id) = provider_with_a_password(&store);
        forget_secret(&*store, &lan, &id);
        assert_eq!(
            store.get(&CredentialRef::lan("aa")).err(),
            Some(SecretError::NotFound)
        );
    }

    #[test]
    fn a_failed_delete_stops_the_device_using_the_old_password() {
        let store = Arc::new(InMemorySecretStore::new());
        let (lan, id) = provider_with_a_password(&store);
        store.set_unavailable(true);
        forget_secret(&*store, &lan, &id);
        let device = lan.device(&id).expect("device");
        assert!(device.needs_secret(), "the old password must not be used");
    }
}
