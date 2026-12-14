//! The mode picked on the sign-in form (ADR-0077): it shapes only a new account, and Strict never
//! publishes the recovery code. Fake credentials only.

use super::*;

fn first(keys: &DirectoryKeys, mode: EscrowMode) -> KeyOutcome {
    keys.prepare_first(&account(), mode).unwrap()
}

#[test]
fn a_new_strict_account_never_publishes_its_code() {
    let w = World::new();
    let a = w.pc("desk", true);
    assert!(matches!(
        first(&a, EscrowMode::Strict),
        KeyOutcome::NewRecovery(_)
    ));
    assert_eq!(w.escrow.puts(), 0, "no escrow upload");
    assert!(w.escrow.row().is_none());
    assert_eq!(a.mode(), Ok(EscrowMode::Strict));
    assert_eq!(a.escrow_status(), EscrowStatus::NotUsed);
    assert!(
        a.secret_sync_allowed(&account()),
        "this PC confirmed Strict"
    );
}

#[test]
fn a_new_easy_account_stores_its_code() {
    let w = World::new();
    let a = w.pc("desk", true);
    let KeyOutcome::NewRecovery(code) = first(&a, EscrowMode::Easy) else {
        panic!("expected a recovery code");
    };
    assert!(w.escrow.holds(&code, 1));
    assert_eq!(a.mode(), Ok(EscrowMode::Easy));
    assert_eq!(a.escrow_status(), EscrowStatus::Stored);
}

#[test]
fn an_existing_strict_account_stays_strict_when_easy_was_picked() {
    let w = World::new();
    first(&w.pc("desk", true), EscrowMode::Strict);
    let b = w.pc("laptop", true);
    assert!(matches!(
        first(&b, EscrowMode::Easy),
        KeyOutcome::AwaitingApproval { .. }
    ));
    assert_eq!(
        w.escrow.puts(),
        0,
        "the pick does not touch an existing account"
    );
    assert_eq!(b.mode(), Ok(EscrowMode::Strict));
}

#[test]
fn an_existing_easy_account_stays_easy_when_strict_was_picked() {
    let w = World::new();
    let (_, code) = w.started();
    let b = w.pc("laptop", true);
    first(&b, EscrowMode::Strict);
    assert!(w.escrow.holds(&code, 1), "the escrowed code is untouched");
    assert_eq!(w.escrow.puts(), 1, "only the first PC published");
    assert_eq!(b.mode(), Ok(EscrowMode::Easy));
}

#[test]
fn a_new_account_without_a_pick_is_strict() {
    let w = World::new();
    let a = w.pc("desk", true);
    assert!(matches!(
        a.prepare(&account()).unwrap(),
        KeyOutcome::NewRecovery(_)
    ));
    assert_eq!(w.escrow.puts(), 0, "fails closed: no escrow upload");
    assert_eq!(a.mode(), Ok(EscrowMode::Strict));
}
