//! The end-to-end key effects (ADR-0051, ADR-0077): each runs off the UI thread and answers with
//! one message. Nothing here reads or logs a key or a recovery code.

use super::Runtime;
use super::runtime::Notifier;
use crate::state::Msg;
use crate::sync_flow::{Account, KeyAction, ModeRead};

/// Opens or makes the keys. Easy: a code the server now holds is not shown (ADR-0077).
pub(super) fn prepare(rt: &Runtime, n: Notifier, account: Account) {
    let keys = rt.sync_keys.clone();
    rt.handle.spawn_blocking(move || {
        let outcome = keys.prepare(&account);
        let outcome = crate::sync_flow::skip_saved_step(outcome, keys.escrow_status());
        n.send(Msg::SyncKeysReady(outcome));
    });
}

/// The one read of the account's recovery mode. The answer carries `epoch` back, so the state
/// can tell it from a read that began before a sign-out.
pub(super) fn read_mode(rt: &Runtime, n: Notifier, epoch: u64) {
    let keys = rt.sync_keys.clone();
    rt.handle.spawn_blocking(move || {
        let read = keys.mode().map(|mode| ModeRead {
            mode,
            escrow: keys.escrow_status(),
        });
        n.send(Msg::SyncModeReady(epoch, read));
    });
}

/// The device lists and the pending requests.
pub(super) fn view(rt: &Runtime, n: Notifier, account: Account) {
    let keys = rt.sync_keys.clone();
    rt.handle.spawn_blocking(move || {
        // Before the fetch, which saves the new list over the old one.
        if let Some(ids) = keys.devices_seen(&account) {
            n.send(Msg::SyncDevicesSeen(account.clone(), ids));
        }
        n.send(Msg::SyncKeyView(keys.view(&account)));
    });
}

/// One key action: approve, recover, switch the mode and so on.
pub(super) fn act(rt: &Runtime, n: Notifier, account: Account, action: KeyAction) {
    let keys = rt.sync_keys.clone();
    rt.handle.spawn_blocking(move || {
        let done = keys.act(&account, &action);
        let done = crate::sync_flow::skip_saved_step_done(&action, done, keys.escrow_status());
        n.send(Msg::SyncKeyDone(done));
    });
}
