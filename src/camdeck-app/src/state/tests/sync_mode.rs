//! Reducer tests: the recovery mode is read once, switched through a key action and kept.

use super::*;
use crate::sync_escrow::{EscrowMode, EscrowStatus};
use crate::sync_flow::{KeyPhase, ModeRead, ModeView, RecoveryText};

fn account() -> Account {
    Account {
        email: "a@b.c".into(),
    }
}

fn restored() -> AppState {
    let mut st = plain_state();
    update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: Some(account()),
        },
    );
    st
}

fn reads(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|e| matches!(e, Effect::SyncMode(..)))
        .count()
}

fn easy_read() -> Result<ModeRead, SyncError> {
    Ok(ModeRead {
        mode: EscrowMode::Easy,
        escrow: EscrowStatus::Stored,
    })
}

/// Unlocked, the one read answered with Easy.
fn known_easy() -> AppState {
    let mut st = restored();
    update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    {
        let e = st.sync.mode.epoch;
        update(&mut st, Msg::SyncModeReady(e, easy_read()));
    }
    st
}

#[test]
fn the_mode_is_read_once_after_the_keys_are_ready_and_never_again_by_a_poll() {
    let mut st = restored();
    let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    assert_eq!(reads(&fx), 1);
    assert_eq!(st.sync.mode.view, ModeView::Reading);

    {
        let e = st.sync.mode.epoch;
        update(&mut st, Msg::SyncModeReady(e, easy_read()));
    }
    assert_eq!(st.sync.mode.view, ModeView::Known(EscrowMode::Easy));

    // Device refreshes, syncs and finished device actions do not ask again.
    for msg in [
        Msg::SyncNow,
        Msg::SyncFinished(Ok(SyncReport::default())),
        Msg::SyncCheckApproval,
        Msg::SyncKeyAction(KeyAction::Approve("x".into())),
        Msg::SyncKeyDone(Ok(KeyDone::Approved)),
    ] {
        assert_eq!(reads(&update(&mut st, msg)), 0);
    }
    assert_eq!(st.sync.mode.view, ModeView::Known(EscrowMode::Easy));
}

#[test]
fn a_failed_read_shows_unknown_and_retry_reads_once_more() {
    let mut st = restored();
    update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    {
        let e = st.sync.mode.epoch;
        update(&mut st, Msg::SyncModeReady(e, Err(SyncError::Network)));
    }
    assert_eq!(st.sync.mode.view, ModeView::Unknown);
    assert_eq!(
        st.sync.keys,
        KeyPhase::Ready,
        "the rest of the UI is unchanged"
    );

    assert_eq!(reads(&update(&mut st, Msg::SyncModeRetry)), 1);
    assert_eq!(st.sync.mode.view, ModeView::Reading);
    assert_eq!(
        reads(&update(&mut st, Msg::SyncModeRetry)),
        0,
        "a second tap while reading does nothing"
    );
}

#[test]
fn a_switch_runs_as_a_key_action_and_sets_the_cache_without_a_read() {
    let mut st = known_easy();
    let fx = update(
        &mut st,
        Msg::SyncKeyAction(KeyAction::SetMode(EscrowMode::Strict)),
    );
    assert!(matches!(
        fx.as_slice(),
        [Effect::SyncKeyAction(
            _,
            KeyAction::SetMode(EscrowMode::Strict)
        )]
    ));
    assert_eq!(st.sync.mode.switching, Some(EscrowMode::Strict));

    let done = KeyDone::ModeSet {
        mode: EscrowMode::Strict,
        code: RecoveryText::new("C".into()),
        escrowed: false,
    };
    let fx = update(&mut st, Msg::SyncKeyDone(Ok(done)));
    assert_eq!(reads(&fx), 0);
    assert_eq!(st.sync.mode.view, ModeView::Known(EscrowMode::Strict));
    assert_eq!(st.sync.mode.switching, None);
    assert!(
        matches!(st.sync.keys, KeyPhase::ShowRecovery { replaced: true, .. }),
        "Strict shows its new code"
    );
}

#[test]
fn a_rotation_pending_switch_is_half_done_and_retry_runs_the_same_switch() {
    let mut st = known_easy();
    update(
        &mut st,
        Msg::SyncKeyAction(KeyAction::SetMode(EscrowMode::Strict)),
    );
    update(
        &mut st,
        Msg::SyncKeyDone(Ok(KeyDone::ModeHalfDone(SyncError::Network))),
    );
    assert!(st.sync.mode.half_done);
    assert_eq!(st.sync.mode.switching, None);
    assert_eq!(st.sync.keys, KeyPhase::Ready, "nothing hides the retry");

    let fx = update(
        &mut st,
        Msg::SyncKeyAction(KeyAction::SetMode(EscrowMode::Strict)),
    );
    assert!(matches!(
        fx.as_slice(),
        [Effect::SyncKeyAction(
            _,
            KeyAction::SetMode(EscrowMode::Strict)
        )]
    ));
    assert!(!st.sync.mode.half_done, "cleared while the retry runs");
}

#[test]
fn a_failed_switch_changes_nothing_and_says_why() {
    let mut st = known_easy();
    update(
        &mut st,
        Msg::SyncKeyAction(KeyAction::SetMode(EscrowMode::Strict)),
    );
    update(&mut st, Msg::SyncKeyDone(Err(SyncError::Network)));
    assert_eq!(st.sync.mode.view, ModeView::Known(EscrowMode::Easy));
    assert_eq!(st.sync.mode.switching, None);
    assert_eq!(st.sync.key_error, Some(SyncError::Network));
}

#[test]
fn a_new_easy_account_whose_code_is_stored_goes_straight_to_ready_without_a_read() {
    let mut st = restored();
    let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Escrowed)));
    assert_eq!(st.sync.keys, KeyPhase::Ready);
    assert_eq!(reads(&fx), 0);
    assert_eq!(st.sync.mode.view, ModeView::Known(EscrowMode::Easy));
}

#[test]
fn a_regenerated_code_asks_again_once() {
    let mut st = known_easy();
    update(&mut st, Msg::SyncKeyAction(KeyAction::RegenerateRecovery));
    let fx = update(
        &mut st,
        Msg::SyncKeyDone(Ok(KeyDone::NewRecovery(RecoveryText::new("C".into())))),
    );
    assert_eq!(st.sync.mode.view, ModeView::Unread);
    assert_eq!(reads(&fx), 0, "the card is up; the read waits for Ready");
    let fx = update(&mut st, Msg::SyncRecoverySaved);
    assert_eq!(reads(&fx), 1);
}

#[test]
fn an_answer_from_before_a_sign_out_is_dropped_even_if_it_arrives_first() {
    let mut st = restored();
    let old = {
        let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
        assert_eq!(reads(&fx), 1);
        st.sync.mode.epoch
    };
    // Signed out and straight in again, as someone else, before the first read came back.
    update(&mut st, Msg::SyncSignOut { forget_data: false });
    update(
        &mut st,
        Msg::SyncRestored {
            available: true,
            account: Some(Account {
                email: "x@y.z".into(),
            }),
        },
    );
    let fx = update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    assert_eq!(reads(&fx), 1);
    let new = st.sync.mode.epoch;
    assert_ne!(old, new);

    update(&mut st, Msg::SyncModeReady(old, easy_read()));
    assert_eq!(
        st.sync.mode.view,
        ModeView::Reading,
        "the old account's answer is not this account's"
    );
    update(&mut st, Msg::SyncModeReady(new, easy_read()));
    assert_eq!(st.sync.mode.view, ModeView::Known(EscrowMode::Easy));
}

#[test]
fn a_change_while_a_read_is_on_its_way_starts_a_new_read_and_drops_the_old_answer() {
    let mut st = restored();
    update(&mut st, Msg::SyncKeysReady(Ok(KeyOutcome::Ready)));
    let old = st.sync.mode.epoch;
    assert_eq!(st.sync.mode.view, ModeView::Reading);

    update(&mut st, Msg::SyncKeyAction(KeyAction::RegenerateRecovery));
    update(
        &mut st,
        Msg::SyncKeyDone(Ok(KeyDone::NewRecovery(RecoveryText::new("C".into())))),
    );
    let fx = update(&mut st, Msg::SyncRecoverySaved);
    assert!(
        matches!(fx.as_slice(), [.., Effect::SyncMode(_, e)] if *e != old),
        "the new read carries the new epoch"
    );

    update(&mut st, Msg::SyncModeReady(old, easy_read()));
    assert_eq!(
        st.sync.mode.view,
        ModeView::Reading,
        "the old answer is dropped"
    );
    let new = st.sync.mode.epoch;
    update(&mut st, Msg::SyncModeReady(new, easy_read()));
    assert_eq!(st.sync.mode.view, ModeView::Known(EscrowMode::Easy));
}
