use super::*;
use camdeck_sync::memory::MemoryKeyStore;

fn account(email: &str) -> Account {
    Account {
        email: email.into(),
    }
}

#[test]
fn nothing_saved_means_not_strict() {
    assert!(!secret_sync_allowed(
        &MemoryKeyStore::new(),
        &account("a@b.c")
    ));
}

#[test]
fn the_flag_set_here_allows_and_clearing_it_forbids() {
    let store = MemoryKeyStore::new();
    let a = account("a@b.c");
    mark_strict(&store, &a);
    assert!(secret_sync_allowed(&store, &a));
    clear_strict(&store);
    assert!(!secret_sync_allowed(&store, &a));
}

#[test]
fn another_accounts_flag_does_not_open_the_gate() {
    let store = MemoryKeyStore::new();
    mark_strict(&store, &account("a@b.c"));
    assert!(!secret_sync_allowed(&store, &account("x@y.z")));
}

#[test]
fn the_same_account_is_the_same_whatever_the_case_or_spaces() {
    let store = MemoryKeyStore::new();
    mark_strict(&store, &account("A@B.c "));
    assert!(secret_sync_allowed(&store, &account("a@b.C")));
}

#[test]
fn any_other_value_is_not_strict() {
    let store = MemoryKeyStore::new();
    let a = account("a@b.c");
    store.save(STRICT_CONFIRMED_NAME, b"1").unwrap();
    assert!(!secret_sync_allowed(&store, &a));
    store.save(STRICT_CONFIRMED_NAME, b"yes").unwrap();
    assert!(!secret_sync_allowed(&store, &a));
}
