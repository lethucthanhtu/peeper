//! Cloud sync: sign-in, keys, devices and sync runs.

use crate::sync_flow::{Account, KeyDone, SyncFlow};

use super::effect::Effect;
use super::msg::Msg;
use super::{AppState, unrouted};

/// Drives the sync flow.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        // Local mode: no session restore, even when a token is stored.
        Msg::SyncStart if state.settings.cloud_off => Vec::new(),
        Msg::SyncStart => vec![Effect::SyncRestore],
        Msg::SyncRestored { available, account } => {
            // Local mode never has an account, whatever a service answers.
            let account = account.filter(|_| !state.settings.cloud_off);
            let next = state.sync.restored(available, account);
            sync_next(&state.sync, next)
        }
        Msg::SetCloudOff(on) => {
            let refused = on && (state.sync.account.is_some() || state.sync.busy());
            if state.settings.cloud_off == on || refused {
                return Vec::new();
            }
            state.settings.cloud_off = on;
            if on {
                vec![Effect::SaveConfig]
            } else {
                // Sync is back on: ask the service who is signed in, like at start-up.
                vec![Effect::SaveConfig, Effect::SyncRestore]
            }
        }
        Msg::SetSyncPasswords(on) if state.settings.sync_passwords == on => Vec::new(),
        Msg::SetSyncPasswords(on) => {
            state.settings.sync_passwords = on;
            vec![Effect::SaveConfig]
        }
        Msg::SyncSignIn(_) if state.settings.cloud_off => Vec::new(),
        Msg::SyncSignIn(mode) => {
            if state.sync.begin_sign_in() {
                // Recorded once per sign-in, with its time; kept across restarts.
                let now = time::OffsetDateTime::now_utc();
                state.settings.sync_choice = Some(crate::sync_flow::mode_choice(mode, now));
                vec![Effect::SaveConfig, Effect::SyncSignIn]
            } else {
                Vec::new()
            }
        }
        Msg::SyncCancelSignIn => {
            if state.sync.status == crate::sync_flow::SyncStatus::SigningIn {
                vec![Effect::SyncCancelSignIn]
            } else {
                Vec::new()
            }
        }
        // Signing in is followed by the keys and the first sync without another click.
        Msg::SyncSignedIn(result) => {
            let next = state.sync.signed_in(result);
            sync_next(&state.sync, next)
        }
        Msg::SyncNow => {
            let next = state.sync.begin_sync();
            sync_next(&state.sync, next)
        }
        Msg::SyncFinished(result) => {
            let mut fx = crate::record_sync::apply::round_finished(state, result);
            fx.extend(refresh_key_view(&state.sync));
            fx
        }
        Msg::SyncPulled(result) => crate::record_sync::apply::pulled(state, result),
        Msg::SyncTick => crate::record_sync::apply::tick(state).into_iter().collect(),
        Msg::SyncSoon => {
            state.sync_auto.soon();
            Vec::new()
        }
        Msg::BridgeSignInsUnsynced(list) => {
            state.unsynced_sign_ins = list;
            Vec::new()
        }
        Msg::SyncInventory(inv) => {
            state.sync_inventory = Some(inv);
            Vec::new()
        }
        Msg::BridgeSignInSettled(bridge, account) => {
            let u = &mut state.unsynced_sign_ins;
            u.retain(|s| s.bridge != bridge || s.account_id != account);
            Vec::new()
        }
        Msg::SyncKeysReady(result) => {
            let mut fx = match state.sync.keys_ready(result) {
                Some(a) => vec![Effect::SyncRun(a.clone()), Effect::SyncKeyView(a)],
                None => Vec::new(),
            };
            fx.extend(read_mode_if_due(&mut state.sync));
            fx
        }
        Msg::SyncRecoverySaved => {
            let next = state.sync.recovery_saved();
            let mut fx = sync_next(&state.sync, next);
            fx.extend(read_mode_if_due(&mut state.sync));
            fx
        }
        Msg::SyncCheckApproval => {
            let next = state.sync.check_approval();
            sync_next(&state.sync, next)
        }
        Msg::SyncKeyAction(action) => match state.sync.account.clone() {
            Some(a) if state.sync.begin_key_action() => {
                state.sync.note_key_action(&action);
                vec![Effect::SyncKeyAction(a, action)]
            }
            _ => Vec::new(),
        },
        Msg::SyncKeyDone(result) => {
            let confirmed = matches!(result, Ok(KeyDone::PairingConfirmed));
            let mut fx = match state.sync.key_done(result) {
                Some(a) => vec![Effect::SyncRun(a.clone()), Effect::SyncKeyView(a)],
                // Confirmed: the other device may have approved already, so look at once.
                None if confirmed => {
                    let next = state.sync.check_approval();
                    sync_next(&state.sync, next)
                }
                None => refresh_key_view(&state.sync),
            };
            fx.extend(read_mode_if_due(&mut state.sync));
            fx
        }
        Msg::SyncModeReady(epoch, result) => {
            state.sync.mode_read_done(epoch, result);
            Vec::new()
        }
        Msg::SyncModeRetry => {
            let epoch = state.sync.mode.epoch;
            state
                .sync
                .retry_mode_read()
                .map(|a| Effect::SyncMode(a, epoch))
                .into_iter()
                .collect()
        }
        Msg::SyncDeviceNoticeSeen => {
            state.sync.device_notice_seen();
            save_devices(&state.sync)
        }
        Msg::SyncDevicesSeen(account, ids) => {
            state.sync.devices_seen_before(&account, ids);
            Vec::new()
        }
        Msg::SyncKeyView(result) => {
            state.sync.key_view_ready(result);
            save_devices(&state.sync)
        }
        Msg::SyncRefreshDevices => refresh_key_view(&state.sync),
        Msg::SyncSignOut { forget_data } => {
            if state.sync.account.is_none() {
                return if forget_data {
                    vec![Effect::SyncForgetLocal]
                } else {
                    Vec::new()
                };
            }
            // A key action (a mode switch, a new recovery code) is still running on the server's
            // side: signing out now would leave it to finish for the next account.
            if state.sync.key_busy {
                return Vec::new();
            }
            state.sync.sign_out();
            state.sync_auto.stop();
            // What was known of the signed-out account's items no longer holds.
            state.sync_inventory = None;
            state.sync_anomaly = Default::default();
            vec![Effect::SyncSignOut { forget_data }]
        }
        other => unrouted(other),
    }
}

/// The step after the sync flow handed back `account`: the keys first when they are not usable
/// yet on this PC, else the sync itself.
fn sync_next(sync: &SyncFlow, account: Option<Account>) -> Vec<Effect> {
    match account {
        Some(a) if sync.needs_keys() => vec![Effect::SyncKeys(a)],
        Some(a) => vec![Effect::SyncRun(a)],
        None => Vec::new(),
    }
}

/// The one read of the account's mode, when it is due (see [`crate::sync_flow::ModeState`]).
fn read_mode_if_due(sync: &mut SyncFlow) -> Option<Effect> {
    let account = sync.mode_read_due()?;
    Some(Effect::SyncMode(account, sync.mode.epoch))
}

/// Saves the device list the user has seen, once no notice is waiting (see `devices_to_save`).
fn save_devices(sync: &SyncFlow) -> Vec<Effect> {
    let save = sync.devices_to_save();
    save.map(|(a, ids)| Effect::SyncDevicesSave(a, ids))
        .into_iter()
        .collect()
}

/// Fetches the device list again when the keys are usable here.
fn refresh_key_view(sync: &SyncFlow) -> Vec<Effect> {
    match &sync.account {
        Some(a) if !sync.needs_keys() => vec![Effect::SyncKeyView(a.clone())],
        _ => Vec::new(),
    }
}
