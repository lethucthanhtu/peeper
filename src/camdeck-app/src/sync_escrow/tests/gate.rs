//! The camera-password gate (decision 2A, security rule M1): it rests on what this PC itself
//! confirmed, never on the mode the server reports. Fake credentials only.

use super::*;

#[test]
fn a_build_without_escrow_is_strict_here_after_setup() {
    let w = World::new();
    let a = w.pc("desk", false);
    assert!(!a.secret_sync_allowed(), "nothing before setup");
    a.prepare(&account()).unwrap();
    assert!(a.secret_sync_allowed());
}

#[test]
fn a_new_easy_account_allows_it_only_after_a_switch_to_strict_here() {
    let w = World::new();
    let (a, _) = w.started();
    assert_eq!(a.mode(), Ok(EscrowMode::Easy));
    assert!(!a.secret_sync_allowed());

    a.set_mode(EscrowMode::Strict).unwrap();
    assert!(a.secret_sync_allowed());

    a.set_mode(EscrowMode::Easy).unwrap();
    assert!(!a.secret_sync_allowed());
}

#[test]
fn a_server_that_says_strict_is_not_enough() {
    let w = World::new();
    let (a, _) = w.started();
    a.set_mode(EscrowMode::Strict).unwrap();

    // Another PC sees Strict on the server but never confirmed it itself.
    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    assert_eq!(b.mode(), Ok(EscrowMode::Strict));
    assert!(!b.secret_sync_allowed());
}

#[test]
fn a_failed_switch_to_easy_still_clears_the_flag() {
    let w = World::new();
    let (a, _) = w.started();
    a.set_mode(EscrowMode::Strict).unwrap();
    assert!(a.secret_sync_allowed());
    FakeEscrow::fail(&w.escrow.fail_put, true);
    let change = a.set_mode(EscrowMode::Easy).unwrap();
    assert!(!change.escrowed, "the upload failed");
    assert!(!a.secret_sync_allowed());
}

#[test]
fn signing_out_or_forgetting_everything_clears_it() {
    let w = World::new();
    let a = w.pc("desk", false);
    a.prepare(&account()).unwrap();
    assert!(a.secret_sync_allowed());
    a.forget_local();
    assert!(!a.secret_sync_allowed());

    let w = World::new();
    let b = w.pc("desk", false);
    b.prepare(&account()).unwrap();
    assert!(b.secret_sync_allowed());
    b.forget_all_local();
    assert!(!b.secret_sync_allowed());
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
    assert!(!a.secret_sync_allowed(), "not confirmed until it finishes");

    w.dir.fail_commit.store(false, Ordering::SeqCst);
    let done = a.act(&account(), &KeyAction::SetMode(EscrowMode::Strict));
    assert!(matches!(done, Ok(KeyDone::ModeSet { .. })), "got {done:?}");
    assert!(a.secret_sync_allowed());
}
