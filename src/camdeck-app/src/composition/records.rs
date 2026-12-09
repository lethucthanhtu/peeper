//! Record sync effects (ADR-0063): both phases of a round off the UI thread, the hint that a
//! local edit should sync soon, and the round timer.
//!
//! Nothing here reads or logs the synced values: the config goes from the UI thread to
//! [`crate::record_sync::runner::RecordSync`] and the pulled changes come back as
//! [`Pulled`], whose `Debug` prints only a count.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use camdeck_core::ids::DeviceId;

use super::Runtime;
use crate::record_sync::apply::Pulled;
use crate::record_sync::schedule::TICK_SECS;
use crate::state::{AppState, Msg};
use crate::sync_flow::Account;

/// Phase one: check the session, then pull and merge. Answers with [`Msg::SyncPulled`].
pub(super) fn run(state: &AppState, rt: &Runtime, account: Account) {
    let service = rt.sync.clone();
    let records = rt.records.clone();
    let cfg = state.to_config();
    let n = rt.notifier();
    rt.handle.spawn_blocking(move || {
        let result = service
            .check(&account)
            .and_then(|()| records.pull(&cfg))
            .map(Pulled);
        n.send(Msg::SyncPulled(result));
    });
}

/// Phase two: push the config the pulled changes left. Answers with [`Msg::SyncFinished`].
pub(super) fn push(state: &AppState, rt: &Runtime) {
    let records = rt.records.clone();
    let cfg = state.to_config();
    let n = rt.notifier();
    rt.handle.spawn_blocking(move || {
        n.send(Msg::SyncFinished(records.push(&cfg)));
    });
}

/// The config was saved: if a synced field changed, ask for a round soon.
pub(super) fn saved(state: &AppState, rt: &Runtime) {
    if state.settings.cloud_off || state.sync.account.is_none() {
        return;
    }
    if rt.records.dirty(&state.to_config()) {
        rt.notifier().send(Msg::SyncSoon);
    }
}

/// The account signed out: drop the round in flight now, so a phase still running cannot
/// finish it under the next account, and with `forget_data` the record sync state too.
pub(super) fn signed_out(rt: &Runtime, forget_data: bool) {
    rt.records.cancel();
    if forget_data {
        forget(rt);
    }
}

/// Drops the round in flight and this data folder's record sync state.
pub(super) fn forget(rt: &Runtime) {
    let records = rt.records.clone();
    rt.handle.spawn_blocking(move || records.forget());
}

/// Deletes the stored password of LAN camera `id` now, on this thread: the save and tile restart
/// that follow must not find it.
pub(super) fn forget_lan_secret(rt: &Runtime, id: &DeviceId) {
    if crate::ui::add_camera::clear_secret(id, &*rt.store).is_err() {
        tracing::warn!("could not delete a camera password after its address changed");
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
