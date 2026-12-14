use super::*;
use crate::sync_flow::{RecoveryText, SyncStatus};

fn account() -> Account {
    Account {
        email: "a@b.c".into(),
    }
}

/// Signed in with ready keys and the first read not yet sent.
fn ready() -> SyncFlow {
    let mut f = SyncFlow {
        available: true,
        ..SyncFlow::default()
    };
    f.restored(true, Some(account()));
    f.keys_ready(Ok(KeyOutcome::Ready));
    f
}

fn read(mode: EscrowMode, escrow: EscrowStatus) -> Result<ModeRead, SyncError> {
    Ok(ModeRead { mode, escrow })
}

fn code(text: &str) -> RecoveryText {
    RecoveryText::new(text.into())
}

#[test]
fn the_mode_is_read_once_and_then_served_from_the_cache() {
    let mut f = ready();
    assert_eq!(f.mode_read_due(), Some(account()), "the first read is due");
    assert_eq!(f.mode.view, ModeView::Reading);
    assert_eq!(f.mode_read_due(), None, "not twice while it is on its way");
    f.mode_read_done(f.mode.epoch, read(EscrowMode::Easy, EscrowStatus::Stored));
    assert_eq!(f.mode.mode(), Some(EscrowMode::Easy));
    for _ in 0..50 {
        // The UI's per-frame look, a device-list refresh and a sync tick never ask again.
        assert_eq!(f.mode_read_due(), None);
        assert_eq!(f.retry_mode_read(), None);
    }
}

#[test]
fn no_read_before_the_keys_are_usable() {
    let mut f = SyncFlow::default();
    f.restored(true, Some(account()));
    assert_eq!(f.mode_read_due(), None, "the keys come first");
    assert_eq!(f.mode.view, ModeView::Unread);
}

#[test]
fn a_failed_read_shows_unknown_and_only_a_retry_asks_again() {
    let mut f = ready();
    f.mode_read_due();
    f.mode_read_done(f.mode.epoch, Err(SyncError::Network));
    assert_eq!(f.mode.view, ModeView::Unknown);
    assert_eq!(f.mode.mode(), None, "nothing is guessed");
    assert_eq!(f.mode_read_due(), None, "no read by itself");
    assert_eq!(f.retry_mode_read(), Some(account()));
    assert_eq!(f.mode.view, ModeView::Reading);
    f.mode_read_done(
        f.mode.epoch,
        read(EscrowMode::Strict, EscrowStatus::NotUsed),
    );
    assert_eq!(f.mode.mode(), Some(EscrowMode::Strict));
}

#[test]
fn an_answer_nobody_asked_for_is_dropped() {
    let mut f = ready();
    f.mode_read_done(f.mode.epoch, read(EscrowMode::Easy, EscrowStatus::Stored));
    assert_eq!(f.mode.view, ModeView::Unread);
    f.sign_out();
    f.mode_read_done(f.mode.epoch, read(EscrowMode::Easy, EscrowStatus::Stored));
    assert_eq!(f.mode.view, ModeView::Unread);
}

#[test]
fn a_removed_device_or_a_new_code_asks_for_one_more_read() {
    for done in [KeyDone::NewRecovery(code("N")), KeyDone::Recovered] {
        let mut f = ready();
        f.mode_read_due();
        f.mode_read_done(f.mode.epoch, read(EscrowMode::Easy, EscrowStatus::Stored));
        assert!(f.begin_key_action());
        f.key_done(Ok(done));
        assert_eq!(f.mode.view, ModeView::Unread);
    }
}

#[test]
fn a_switch_sets_the_cache_from_its_answer_without_a_read() {
    let mut f = ready();
    f.mode_read_due();
    f.mode_read_done(
        f.mode.epoch,
        read(EscrowMode::Strict, EscrowStatus::NotUsed),
    );
    assert!(f.begin_key_action());
    f.note_key_action(&KeyAction::SetMode(EscrowMode::Easy));
    assert_eq!(f.mode.switching, Some(EscrowMode::Easy));
    f.key_done(Ok(KeyDone::ModeSet {
        mode: EscrowMode::Easy,
        code: code("NEW"),
        escrowed: true,
    }));
    assert_eq!(
        f.mode,
        ModeState::known(EscrowMode::Easy, EscrowStatus::Stored)
    );
    assert_eq!(f.mode_read_due(), None);
}

#[test]
fn easy_with_the_code_on_the_server_shows_no_code_to_save() {
    let mut f = ready();
    assert!(f.begin_key_action());
    f.note_key_action(&KeyAction::SetMode(EscrowMode::Easy));
    f.key_done(Ok(KeyDone::ModeSet {
        mode: EscrowMode::Easy,
        code: code("NEW"),
        escrowed: true,
    }));
    assert_eq!(f.keys, KeyPhase::Ready);
}

#[test]
fn strict_and_an_unstored_easy_code_are_shown_once() {
    for (mode, escrowed, status) in [
        (EscrowMode::Strict, false, EscrowStatus::NotUsed),
        (EscrowMode::Easy, false, EscrowStatus::NotStored),
    ] {
        let mut f = ready();
        assert!(f.begin_key_action());
        f.note_key_action(&KeyAction::SetMode(mode));
        f.key_done(Ok(KeyDone::ModeSet {
            mode,
            code: code("NEW"),
            escrowed,
        }));
        assert!(matches!(
            f.keys,
            KeyPhase::ShowRecovery { replaced: true, .. }
        ));
        assert_eq!(f.mode, ModeState::known(mode, status));
    }
}

#[test]
fn a_half_done_switch_to_strict_is_kept_for_a_retry() {
    let mut f = ready();
    f.mode_read_due();
    f.mode_read_done(f.mode.epoch, read(EscrowMode::Easy, EscrowStatus::Stored));
    assert!(f.begin_key_action());
    f.note_key_action(&KeyAction::SetMode(EscrowMode::Strict));
    assert_eq!(
        f.key_done(Ok(KeyDone::ModeHalfDone(SyncError::Network))),
        None
    );
    assert!(f.mode.half_done);
    assert_eq!(f.mode.switching, None);
    assert_eq!(
        f.key_error, None,
        "it is its own state, not a generic error"
    );
    assert_eq!(f.keys, KeyPhase::Ready);
    assert_eq!(f.status, SyncStatus::Syncing);

    // Retry: the flag clears while it runs, and finishing settles the mode.
    assert!(f.begin_key_action());
    f.note_key_action(&KeyAction::SetMode(EscrowMode::Strict));
    assert!(!f.mode.half_done);
    f.key_done(Ok(KeyDone::ModeSet {
        mode: EscrowMode::Strict,
        code: code("NEW"),
        escrowed: false,
    }));
    assert!(!f.mode.half_done);
    assert_eq!(f.mode.mode(), Some(EscrowMode::Strict));
}

#[test]
fn a_failed_switch_changes_nothing_and_says_why() {
    let mut f = ready();
    f.mode_read_due();
    f.mode_read_done(
        f.mode.epoch,
        read(EscrowMode::Strict, EscrowStatus::NotUsed),
    );
    assert!(f.begin_key_action());
    f.note_key_action(&KeyAction::SetMode(EscrowMode::Easy));
    f.key_done(Err(SyncError::Network));
    assert_eq!(f.mode.mode(), Some(EscrowMode::Strict));
    assert_eq!(f.mode.switching, None);
    assert_eq!(f.key_error, Some(SyncError::Network));
}

#[test]
fn a_new_account_that_is_escrowed_skips_the_saved_step() {
    let stored = skip_saved_step(Ok(KeyOutcome::NewRecovery(code("C"))), EscrowStatus::Stored);
    assert_eq!(stored, Ok(KeyOutcome::Escrowed));
    for status in [EscrowStatus::NotStored, EscrowStatus::NotUsed] {
        let shown = skip_saved_step(Ok(KeyOutcome::NewRecovery(code("C"))), status);
        assert!(
            matches!(shown, Ok(KeyOutcome::NewRecovery(_))),
            "{status:?}"
        );
    }
    assert_eq!(
        skip_saved_step(Ok(KeyOutcome::Ready), EscrowStatus::Stored),
        Ok(KeyOutcome::Ready)
    );

    let mut f = SyncFlow::default();
    f.restored(true, Some(account()));
    assert_eq!(f.keys_ready(stored), Some(account()));
    assert_eq!(f.keys, KeyPhase::Ready, "no recovery card in Easy");
    assert_eq!(f.status, SyncStatus::Syncing);
    assert_eq!(
        f.mode,
        ModeState::known(EscrowMode::Easy, EscrowStatus::Stored)
    );
}

#[test]
fn strict_setup_still_shows_the_recovery_card() {
    let mut f = SyncFlow::default();
    f.restored(true, Some(account()));
    let shown = skip_saved_step(
        Ok(KeyOutcome::NewRecovery(code("C"))),
        EscrowStatus::NotUsed,
    );
    assert_eq!(f.keys_ready(shown), None);
    assert!(matches!(f.keys, KeyPhase::ShowRecovery { .. }));
    assert_eq!(f.status, SyncStatus::NeedsKey);
}

#[test]
fn removing_a_device_shows_no_code_when_the_server_holds_it_but_a_new_code_still_does() {
    let remove = KeyAction::Remove("d".into());
    let stored = skip_saved_step_done(
        &remove,
        Ok(KeyDone::NewRecovery(code("C"))),
        EscrowStatus::Stored,
    );
    assert_eq!(stored, Ok(KeyDone::Rotated));
    for status in [EscrowStatus::NotStored, EscrowStatus::NotUsed] {
        let shown = skip_saved_step_done(&remove, Ok(KeyDone::NewRecovery(code("C"))), status);
        assert!(matches!(shown, Ok(KeyDone::NewRecovery(_))), "{status:?}");
    }
    let asked = skip_saved_step_done(
        &KeyAction::RegenerateRecovery,
        Ok(KeyDone::NewRecovery(code("C"))),
        EscrowStatus::Stored,
    );
    assert!(
        matches!(asked, Ok(KeyDone::NewRecovery(_))),
        "asked for: shown"
    );

    let mut f = ready();
    f.mode_read_due();
    f.mode_read_done(f.mode.epoch, read(EscrowMode::Easy, EscrowStatus::Stored));
    assert!(f.begin_key_action());
    assert_eq!(f.key_done(Ok(KeyDone::Rotated)), None);
    assert_eq!(f.keys, KeyPhase::Ready, "no recovery card");
    assert_eq!(f.mode.view, ModeView::Unread, "the escrow is read again");
}

#[test]
fn an_answer_with_an_old_epoch_is_dropped() {
    let mut f = ready();
    f.mode_read_due();
    let old = f.mode.epoch;
    f.sign_out();
    f.restored(true, Some(account()));
    f.keys_ready(Ok(KeyOutcome::Ready));
    assert_eq!(f.mode_read_due(), Some(account()));
    f.mode_read_done(old, read(EscrowMode::Strict, EscrowStatus::NotUsed));
    assert_eq!(f.mode.view, ModeView::Reading);
    f.mode_read_done(f.mode.epoch, read(EscrowMode::Easy, EscrowStatus::Stored));
    assert_eq!(f.mode.mode(), Some(EscrowMode::Easy));
}

#[test]
fn no_recorded_choice_starts_a_new_account_strict() {
    let at = time::macros::datetime!(2026-12-14 02:30 UTC);
    assert_eq!(first_mode(None), EscrowMode::Strict);
    let easy = mode_choice(EscrowMode::Easy, at);
    assert_eq!(first_mode(Some(&easy)), EscrowMode::Easy);
    let strict = mode_choice(EscrowMode::Strict, at);
    assert_eq!(first_mode(Some(&strict)), EscrowMode::Strict);
    assert_eq!(strict.chosen_at, "2026-12-14T02:30:00Z");
}
