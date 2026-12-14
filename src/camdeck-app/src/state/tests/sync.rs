//! Reducer tests: Cloud sync: sign-in, keys, device list and cloud-off.

use super::*;
use crate::sync_escrow::EscrowMode::{Easy, Strict};

fn sync_account() -> Account {
    Account {
        email: "a@b.c".into(),
    }
}

/// Signed in, keys ready, first sync running.
fn signed_in_state() -> AppState {
    let mut st = plain_state();
    update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: Some(sync_account()),
        },
    );
    update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    st
}

#[test]
fn the_app_start_asks_the_service_and_a_left_over_account_syncs_at_once() {
    let mut st = plain_state();
    assert!(matches!(
        update(&mut st, Msg::SyncStart).as_slice(),
        [Effect::SyncRestore]
    ));
    let fx = update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: Some(sync_account()),
        },
    );
    assert!(
        matches!(fx.as_slice(), [Effect::SyncKeys(a)] if *a == sync_account()),
        "the keys come first"
    );
    assert_eq!(st.sync.status, crate::sync_flow::SyncStatus::Syncing);
    let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SyncRun(a), Effect::SyncKeyView(b), Effect::SyncMode(c, _)]
            if *a == sync_account() && *b == sync_account() && *c == sync_account()
    ));
}

#[test]
fn a_build_without_sync_does_nothing_on_start() {
    let mut st = plain_state();
    let fx = update(
        &mut st,
        Msg::SyncRestored {
            available: false,
            account: None,
        },
    );
    assert!(fx.is_empty());
    assert!(!st.sync.available);
}

#[test]
fn cloud_off_is_saved_and_turning_it_back_on_asks_the_service() {
    let mut st = plain_state();
    assert!(!st.settings.cloud_off);
    let fx = update(&mut st, Msg::SetCloudOff(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(st.settings.cloud_off);
    assert!(st.to_config().sync.cloud_off);
    assert!(
        update(&mut st, Msg::SetCloudOff(true)).is_empty(),
        "no change"
    );
    let fx = update(&mut st, Msg::SetCloudOff(false));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::SyncRestore]
    ));
    assert!(!st.to_config().sync.cloud_off);
}

#[test]
fn camera_passwords_sync_by_default_and_the_switch_is_only_saved() {
    let mut st = signed_in_state();
    assert!(st.settings.sync_passwords, "on by default");
    assert!(st.to_config().sync.sync_passwords);
    assert!(
        update(&mut st, Msg::SetSyncPasswords(true)).is_empty(),
        "no change, no effects"
    );
    let fx = update(&mut st, Msg::SetSyncPasswords(false));
    assert!(
        matches!(fx.as_slice(), [Effect::SaveConfig]),
        "saved, and no sync run"
    );
    assert!(!st.settings.sync_passwords);
    assert!(!st.to_config().sync.sync_passwords);
    assert!(update(&mut st, Msg::SetSyncPasswords(false)).is_empty());
    let fx = update(&mut st, Msg::SetSyncPasswords(true));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(st.settings.sync_passwords);
}

#[test]
fn cloud_off_is_refused_while_signed_in() {
    let mut st = signed_in_state();
    assert!(update(&mut st, Msg::SetCloudOff(true)).is_empty());
    assert!(!st.settings.cloud_off);
}

#[test]
fn with_cloud_off_nothing_asks_the_service() {
    let mut st = plain_state();
    update(&mut st, Msg::SetCloudOff(true));
    assert!(
        update(&mut st, Msg::SyncStart).is_empty(),
        "no session restore"
    );
    assert!(
        update(&mut st, Msg::SyncSignIn(Easy)).is_empty(),
        "no sign-in"
    );
    assert_eq!(st.settings.sync_choice, None, "nothing recorded");
    // Even a service that answers with an account does not sign anyone in.
    let fx = update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: Some(sync_account()),
        },
    );
    assert!(fx.is_empty());
    assert!(st.sync.account.is_none());
    assert!(update(&mut st, Msg::SyncNow).is_empty());
}

#[test]
fn signing_in_syncs_without_another_click() {
    let mut st = plain_state();
    update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: None,
        },
    );
    let fx = update(&mut st, Msg::SyncSignIn(Strict));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::SyncSignIn]
    ));
    assert_eq!(st.sync.status, crate::sync_flow::SyncStatus::SigningIn);
    assert!(matches!(
        update(&mut st, Msg::SyncCancelSignIn).as_slice(),
        [Effect::SyncCancelSignIn]
    ));
    assert_eq!(
        st.sync.status,
        crate::sync_flow::SyncStatus::SigningIn,
        "the running sign-in answers Cancelled by itself"
    );
    let preview = Preview {
        cameras: 2,
        accounts: 1,
        preferences: 6,
    };
    let fx = update(&mut st, Msg::SyncSignedIn(Ok((sync_account(), preview))));
    assert!(matches!(fx.as_slice(), [Effect::SyncKeys(_)]));
    assert_eq!(st.sync.preview, Some(preview));
    let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    assert!(matches!(
        fx.as_slice(),
        [
            Effect::SyncRun(_),
            Effect::SyncKeyView(_),
            Effect::SyncMode(..)
        ]
    ));
    let fx = update(&mut st, Msg::SyncFinished(Ok(SyncReport::default())));
    assert!(
        matches!(fx.as_slice(), [Effect::SyncKeyView(_)]),
        "the device list is refreshed after each sync"
    );
    assert!(matches!(
        st.sync.status,
        crate::sync_flow::SyncStatus::UpToDate(_)
    ));
}

#[test]
fn a_second_sign_in_while_busy_or_signed_in_is_ignored() {
    let mut st = signed_in_state();
    assert!(update(&mut st, Msg::SyncSignIn(Easy)).is_empty());
    assert_eq!(
        st.settings.sync_choice, None,
        "an ignored click records nothing"
    );
    assert!(
        update(&mut st, Msg::SyncCancelSignIn).is_empty(),
        "nothing to cancel once signed in"
    );
}

#[test]
fn a_failed_sync_is_retried_with_sync_now_and_never_twice_at_once() {
    let mut st = signed_in_state();
    update(&mut st, Msg::SyncFinished(Err(SyncError::Network)));
    assert_eq!(
        st.sync.status,
        crate::sync_flow::SyncStatus::Failed(SyncError::Network)
    );
    assert!(matches!(
        update(&mut st, Msg::SyncNow).as_slice(),
        [Effect::SyncRun(_)]
    ));
    assert!(update(&mut st, Msg::SyncNow).is_empty(), "already syncing");
}

#[test]
fn signing_out_forgets_the_account_and_a_late_result_is_dropped() {
    let mut st = signed_in_state();
    assert!(matches!(
        update(&mut st, Msg::SyncSignOut { forget_data: false }).as_slice(),
        [Effect::SyncSignOut { forget_data: false }]
    ));
    assert!(update(&mut st, Msg::SyncSignOut { forget_data: false }).is_empty());
    assert!(
        matches!(
            update(&mut st, Msg::SyncSignOut { forget_data: true }).as_slice(),
            [Effect::SyncForgetLocal]
        ),
        "signed out, forget only cleans up this PC"
    );
    update(&mut st, Msg::SyncFinished(Ok(SyncReport::default())));
    assert_eq!(st.sync.status, crate::sync_flow::SyncStatus::SignedOut);
    assert!(update(&mut st, Msg::SyncNow).is_empty());
}

/// Signed in and stopped at the key step with `outcome`.
fn keys_waiting(outcome: KeyOutcome) -> AppState {
    let mut st = plain_state();
    update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: Some(sync_account()),
        },
    );
    assert!(update(&mut st, Msg::SyncKeysReady(Ok(outcome))).is_empty());
    st
}

#[test]
fn the_first_sync_waits_until_the_recovery_code_is_saved() {
    use crate::sync_flow::RecoveryText;
    let mut st = keys_waiting(KeyOutcome::NewRecovery(RecoveryText::new("C".into())));
    assert!(update(&mut st, Msg::SyncNow).is_empty());
    assert!(matches!(
        update(&mut st, Msg::SyncRecoverySaved).as_slice(),
        [Effect::SyncRun(_), Effect::SyncMode(..)]
    ));
    assert_eq!(st.sync.keys, crate::sync_flow::KeyPhase::Ready);
}

#[test]
fn checking_for_approval_runs_the_key_step_again() {
    let mut st = keys_waiting(KeyOutcome::AwaitingApproval {
        code: Some("A".into()),
        confirmed: false,
    });
    assert!(matches!(
        update(&mut st, Msg::SyncCheckApproval).as_slice(),
        [Effect::SyncKeys(_)]
    ));
}

#[test]
fn confirming_the_codes_checks_for_the_approval_at_once() {
    let mut st = keys_waiting(KeyOutcome::AwaitingApproval {
        code: Some("A".into()),
        confirmed: false,
    });
    assert!(matches!(
        update(&mut st, Msg::SyncKeyAction(KeyAction::ConfirmPairing)).as_slice(),
        [Effect::SyncKeyAction(_, KeyAction::ConfirmPairing)]
    ));
    assert!(matches!(
        update(&mut st, Msg::SyncKeyDone(Ok(KeyDone::PairingConfirmed))).as_slice(),
        [Effect::SyncKeys(_)]
    ));
    assert_eq!(
        st.sync.keys,
        crate::sync_flow::KeyPhase::AwaitingApproval {
            code: Some("A".into()),
            confirmed: true
        }
    );
}

#[test]
fn a_recovery_code_unlocks_then_syncs_and_lists_the_devices() {
    let mut st = keys_waiting(KeyOutcome::AwaitingApproval {
        code: Some("A".into()),
        confirmed: false,
    });
    let fx = update(
        &mut st,
        Msg::SyncKeyAction(KeyAction::Recover(SecretString::from("x".to_owned()))),
    );
    assert!(matches!(
        fx.as_slice(),
        [Effect::SyncKeyAction(a, KeyAction::Recover(_))] if *a == sync_account()
    ));
    assert!(
        update(&mut st, Msg::SyncKeyAction(KeyAction::RegenerateRecovery)).is_empty(),
        "one key action at a time"
    );
    let fx = update(&mut st, Msg::SyncKeyDone(Ok(KeyDone::Recovered)));
    assert!(matches!(
        fx.as_slice(),
        [
            Effect::SyncRun(_),
            Effect::SyncKeyView(_),
            Effect::SyncMode(..)
        ]
    ));
}

#[test]
fn a_device_action_refreshes_the_device_list() {
    let mut st = signed_in_state();
    update(&mut st, Msg::SyncKeyAction(KeyAction::Approve("d2".into())));
    assert!(matches!(
        update(&mut st, Msg::SyncKeyDone(Ok(KeyDone::Approved))).as_slice(),
        [Effect::SyncKeyView(_)]
    ));
    update(&mut st, Msg::SyncKeyAction(KeyAction::Remove("d1".into())));
    update(&mut st, Msg::SyncKeyDone(Err(SyncError::LastDevice)));
    assert_eq!(st.sync.key_error, Some(SyncError::LastDevice));
}

#[test]
fn check_again_on_a_request_refetches_the_device_list() {
    let mut st = signed_in_state();
    assert!(matches!(
        update(&mut st, Msg::SyncRefreshDevices).as_slice(),
        [Effect::SyncKeyView(a)] if *a == sync_account()
    ));
}

#[test]
fn no_key_action_runs_when_signed_out() {
    let mut st = plain_state();
    assert!(update(&mut st, Msg::SyncKeyAction(KeyAction::RegenerateRecovery)).is_empty());
    assert!(update(&mut st, Msg::SyncRecoverySaved).is_empty());
    assert!(update(&mut st, Msg::SyncCheckApproval).is_empty());
}

#[test]
fn signing_out_is_refused_while_a_key_action_runs() {
    let mut st = signed_in_state();
    assert!(st.sync.begin_key_action());
    assert!(
        update(&mut st, Msg::SyncSignOut { forget_data: false }).is_empty(),
        "a switch to Strict must not outlive its account"
    );
    assert!(st.sync.account.is_some());
}

fn listing(rows: &[(&str, &str)]) -> crate::sync_flow::KeyView {
    use crate::sync_flow::{DeviceRow, KeyView};
    KeyView {
        devices: rows
            .iter()
            .map(|(id, name)| DeviceRow {
                id: (*id).into(),
                name: (*name).into(),
                this_device: *id == "me",
            })
            .collect(),
        pending: Vec::new(),
    }
}

#[test]
fn a_device_added_while_the_pc_was_closed_shows_in_the_first_list_after_sign_in() {
    let mut st = signed_in_state();
    update(
        &mut st,
        Msg::SyncDevicesSeen(sync_account(), vec!["me".into()]),
    );
    update(
        &mut st,
        Msg::SyncKeyView(Ok(listing(&[("me", "desk"), ("b", "laptop")]))),
    );
    let notice = st.sync.device_notice.clone().expect("a notice");
    assert_eq!(notice.added, vec!["laptop".to_owned()]);
    assert!(notice.removed.is_empty());
}

#[test]
fn nothing_saved_or_nothing_new_shows_no_notice_on_the_first_list() {
    // The first list ever: nothing was saved.
    let mut st = signed_in_state();
    update(
        &mut st,
        Msg::SyncKeyView(Ok(listing(&[("me", "desk"), ("b", "laptop")]))),
    );
    assert_eq!(st.sync.device_notice, None);
    // Nothing changed since the last session.
    let mut st = signed_in_state();
    update(
        &mut st,
        Msg::SyncDevicesSeen(sync_account(), vec!["me".into(), "b".into()]),
    );
    update(
        &mut st,
        Msg::SyncKeyView(Ok(listing(&[("me", "desk"), ("b", "laptop")]))),
    );
    assert_eq!(st.sync.device_notice, None);
}

#[test]
fn a_saved_list_for_another_account_or_after_sign_out_is_ignored() {
    let mut st = signed_in_state();
    let other = Account {
        email: "x@y.z".into(),
    };
    update(&mut st, Msg::SyncDevicesSeen(other, vec!["me".into()]));
    update(
        &mut st,
        Msg::SyncKeyView(Ok(listing(&[("me", "desk"), ("b", "laptop")]))),
    );
    assert_eq!(st.sync.device_notice, None, "another account's list");

    let mut st = signed_in_state();
    update(&mut st, Msg::SyncSignOut { forget_data: false });
    update(
        &mut st,
        Msg::SyncDevicesSeen(sync_account(), vec!["me".into()]),
    );
    assert_eq!(st.sync.devices_before, None, "nobody is signed in");
}

fn saves(fx: &[Effect]) -> Vec<Vec<String>> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::SyncDevicesSave(_, ids) => Some(ids.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn overlapping_fetches_at_sign_in_keep_the_first_baseline() {
    let mut st = signed_in_state();
    update(
        &mut st,
        Msg::SyncDevicesSeen(sync_account(), vec!["me".into()]),
    );
    // A second fetch answers before the first list is shown, with a fresher saved list.
    update(
        &mut st,
        Msg::SyncDevicesSeen(sync_account(), vec!["me".into(), "b".into()]),
    );
    update(
        &mut st,
        Msg::SyncKeyView(Ok(listing(&[("me", "desk"), ("b", "laptop")]))),
    );
    let notice = st
        .sync
        .device_notice
        .clone()
        .expect("the first baseline holds");
    assert_eq!(notice.added, vec!["laptop".to_owned()]);
}

#[test]
fn the_seen_list_is_saved_only_when_no_notice_is_waiting() {
    // A pending notice: nothing is saved, so a restart shows the notice again.
    let mut st = signed_in_state();
    update(
        &mut st,
        Msg::SyncDevicesSeen(sync_account(), vec!["me".into()]),
    );
    let fx = update(
        &mut st,
        Msg::SyncKeyView(Ok(listing(&[("me", "desk"), ("b", "laptop")]))),
    );
    assert!(st.sync.device_notice.is_some());
    assert!(saves(&fx).is_empty(), "a pending notice saves nothing");

    // The user dismisses it: the list on screen is now the seen one.
    let fx = update(&mut st, Msg::SyncDeviceNoticeSeen);
    assert_eq!(
        saves(&fx),
        vec![vec!["b".to_owned()]],
        "this PC is left out"
    );

    // A list with nothing new is saved at once.
    let mut st = signed_in_state();
    let fx = update(&mut st, Msg::SyncKeyView(Ok(listing(&[("me", "desk")]))));
    assert_eq!(saves(&fx), vec![Vec::<String>::new()]);
}

#[test]
fn the_sign_in_choice_is_recorded_once_with_its_time_and_saved() {
    let mut st = plain_state();
    update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: None,
        },
    );
    let before = time::OffsetDateTime::now_utc();
    update(&mut st, Msg::SyncSignIn(Easy));
    let choice = st.settings.sync_choice.clone().expect("recorded");
    assert_eq!(choice.mode, camdeck_config::model::RecoveryMode::Easy);
    let at = time::OffsetDateTime::parse(
        &choice.chosen_at,
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    assert_eq!(at.offset(), time::UtcOffset::UTC);
    assert!(at >= before - time::Duration::seconds(1));
    // It reaches config.toml and comes back unchanged on the next start.
    let config = st.to_config();
    assert_eq!(config.sync.first_mode, Some(choice.clone()));
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let again = AppState::new(&dir, &config, Layout::default());
    assert_eq!(again.settings.sync_choice, Some(choice.clone()));
    // A start-up restore does not stamp it again.
    let mut again = again;
    update(&mut again, Msg::SyncStart);
    update(
        &mut again,
        Msg::SyncRestored {
            available: true,
            account: Some(sync_account()),
        },
    );
    assert_eq!(again.settings.sync_choice, Some(choice));
}

#[test]
fn an_old_config_has_no_recorded_choice() {
    let st = plain_state();
    assert_eq!(st.settings.sync_choice, None);
    assert_eq!(st.to_config().sync.first_mode, None);
}
