//! The camera-password gate (decision 2A, security rule M1): it rests on what this PC itself
//! confirmed, never on the mode the server reports. Fake credentials only.

use super::*;

#[test]
fn a_build_without_escrow_is_strict_here_after_setup() {
    let w = World::new();
    let a = w.pc("desk", false);
    assert!(!a.secret_sync_allowed(&account()), "nothing before setup");
    a.prepare(&account()).unwrap();
    assert!(a.secret_sync_allowed(&account()));
}

#[test]
fn a_new_easy_account_allows_it_only_after_a_switch_to_strict_here() {
    let w = World::new();
    let (a, _) = w.started();
    assert_eq!(a.mode(), Ok(EscrowMode::Easy));
    assert!(!a.secret_sync_allowed(&account()));

    a.set_mode(&account(), EscrowMode::Strict).unwrap();
    assert!(a.secret_sync_allowed(&account()));

    a.set_mode(&account(), EscrowMode::Easy).unwrap();
    assert!(!a.secret_sync_allowed(&account()));
}

#[test]
fn a_server_that_says_strict_is_not_enough() {
    let w = World::new();
    let (a, _) = w.started();
    a.set_mode(&account(), EscrowMode::Strict).unwrap();

    // Another PC sees Strict on the server but never confirmed it itself.
    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    assert_eq!(b.mode(), Ok(EscrowMode::Strict));
    assert!(!b.secret_sync_allowed(&account()));
}

#[test]
fn a_failed_switch_to_easy_still_clears_the_flag() {
    let w = World::new();
    let (a, _) = w.started();
    a.set_mode(&account(), EscrowMode::Strict).unwrap();
    assert!(a.secret_sync_allowed(&account()));
    FakeEscrow::fail(&w.escrow.fail_put, true);
    let change = a.set_mode(&account(), EscrowMode::Easy).unwrap();
    assert!(!change.escrowed, "the upload failed");
    assert!(!a.secret_sync_allowed(&account()));
}

#[test]
fn signing_out_or_forgetting_everything_clears_it() {
    let w = World::new();
    let a = w.pc("desk", false);
    a.prepare(&account()).unwrap();
    assert!(a.secret_sync_allowed(&account()));
    a.forget_local();
    assert!(!a.secret_sync_allowed(&account()));

    let w = World::new();
    let b = w.pc("desk", false);
    b.prepare(&account()).unwrap();
    assert!(b.secret_sync_allowed(&account()));
    b.forget_all_local();
    assert!(!b.secret_sync_allowed(&account()));
}

#[test]
fn the_action_reports_a_finished_switch_and_a_half_done_one() {
    let w = World::new();
    let (a, _) = w.started();
    match a.act(&account(), &KeyAction::SetMode(EscrowMode::Strict)) {
        Ok(KeyDone::ModeSet {
            mode: EscrowMode::Strict,
            escrowed: false,
            ..
        }) => {}
        other => panic!("expected a finished switch, got {other:?}"),
    }

    // Back to Easy, then a Strict switch whose rotation fails halfway.
    a.act(&account(), &KeyAction::SetMode(EscrowMode::Easy))
        .unwrap();
    w.dir.fail_commit.store(true, Ordering::SeqCst);
    let done = a.act(&account(), &KeyAction::SetMode(EscrowMode::Strict));
    assert!(matches!(done, Ok(KeyDone::ModeHalfDone(_))), "got {done:?}");
    assert!(
        !a.secret_sync_allowed(&account()),
        "not confirmed until it finishes"
    );

    w.dir.fail_commit.store(false, Ordering::SeqCst);
    let done = a.act(&account(), &KeyAction::SetMode(EscrowMode::Strict));
    assert!(matches!(done, Ok(KeyDone::ModeSet { .. })), "got {done:?}");
    assert!(a.secret_sync_allowed(&account()));
}

#[test]
fn another_accounts_email_never_opens_the_gate() {
    let w = World::new();
    let a = w.pc("desk", false);
    a.prepare(&account()).unwrap();
    let other = Account {
        email: "other@b.c".into(),
    };
    assert!(a.secret_sync_allowed(&account()));
    assert!(
        !a.secret_sync_allowed(&other),
        "the flag is bound to the account"
    );
}

#[test]
fn a_sign_out_during_a_switch_to_strict_leaves_the_gate_closed() {
    let w = World::new();
    let (a, _) = w.started();
    let a = Arc::new(a);
    let hook = a.clone();
    *w.dir.on_commit.lock().unwrap() = Some(Box::new(move || hook.forget_local()));
    let _ = a.set_mode(&account(), EscrowMode::Strict);
    *w.dir.on_commit.lock().unwrap() = None;
    assert!(
        !a.secret_sync_allowed(&account()),
        "the switch finished after the sign-out and must not write the flag"
    );
}

/// Runs `forget_local` on `keys` inside the next commit: a sign-out in the middle of a change.
fn sign_out_during_next_commit(w: &World, keys: &Arc<DirectoryKeys>) {
    let hook = keys.clone();
    *w.dir.on_commit.lock().unwrap() = Some(Box::new(move || hook.forget_local()));
}

#[test]
fn a_sign_out_during_setup_does_not_carry_stored_into_the_next_session() {
    let w = World::new();
    let a = Arc::new(w.pc("desk", true));
    sign_out_during_next_commit(&w, &a);
    let _ = a.prepare(&account());
    *w.dir.on_commit.lock().unwrap() = None;
    assert_eq!(a.escrow_status(), EscrowStatus::NotUsed);
}

#[test]
fn a_sign_out_during_a_switch_to_easy_does_not_carry_stored_either() {
    let w = World::new();
    let (a, _) = w.started();
    a.set_mode(&account(), EscrowMode::Strict).unwrap();
    let a = Arc::new(a);
    sign_out_during_next_commit(&w, &a);
    let _ = a.set_mode(&account(), EscrowMode::Easy);
    *w.dir.on_commit.lock().unwrap() = None;
    assert_eq!(a.escrow_status(), EscrowStatus::NotUsed);
}

#[test]
fn a_mode_read_that_says_easy_clears_the_flag() {
    let w = World::new();
    let (a, _) = w.started();
    let change = a.set_mode(&account(), EscrowMode::Strict).unwrap();
    assert!(a.secret_sync_allowed(&account()));

    // The account went back to Easy from another PC: the server now holds the live code.
    w.escrow
        .set_row(change.code.reveal().as_bytes(), u64::from(w.generation()));
    assert_eq!(a.mode(), Ok(EscrowMode::Easy));
    assert!(!a.secret_sync_allowed(&account()));
}

#[test]
fn forgetting_this_pc_forgets_whether_the_code_was_stored() {
    let w = World::new();
    let (a, _) = w.started();
    assert_eq!(a.escrow_status(), EscrowStatus::Stored);
    a.forget_local();
    assert_eq!(a.escrow_status(), EscrowStatus::NotUsed);
}
