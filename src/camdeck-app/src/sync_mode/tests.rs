use super::*;
use camdeck_sync::memory::MemoryKeyStore;

#[test]
fn nothing_saved_means_not_strict() {
    assert!(!secret_sync_allowed(&MemoryKeyStore::new()));
}

#[test]
fn the_flag_set_here_allows_and_clearing_it_forbids() {
    let store = MemoryKeyStore::new();
    mark_strict(&store);
    assert!(secret_sync_allowed(&store));
    clear_strict(&store);
    assert!(!secret_sync_allowed(&store));
}

#[test]
fn any_other_value_is_not_strict() {
    let store = MemoryKeyStore::new();
    store.save(STRICT_CONFIRMED_NAME, b"0").unwrap();
    assert!(!secret_sync_allowed(&store));
    store.save(STRICT_CONFIRMED_NAME, b"yes").unwrap();
    assert!(!secret_sync_allowed(&store));
}
