use std::collections::HashMap;

use camdeck_config::paths::DataDir;
use camdeck_core::secret::{InMemorySecretStore, SecretStore, SecretString};

use super::*;

fn dir(tmp: &tempfile::TempDir) -> DataDir {
    DataDir::resolve(Some(tmp.path().as_os_str().to_owned()), tmp.path())
}

fn pulled(account: &str) -> PulledLogin {
    PulledLogin {
        bridge: "ezviz".into(),
        account: account.into(),
        label: "fake-user".into(),
    }
}

fn store_login(store: &dyn SecretStore, account: &str, region: &str) {
    for (field, value) in [
        ("account", "fake-user"),
        ("password", "FAKE-PASSWORD"),
        ("region", region),
    ] {
        let r = login_ref("ezviz", account, field);
        store.set(&r, &SecretString::from(value)).expect("set");
    }
}

#[test]
fn a_restart_reads_back_the_pulled_sign_ins_and_their_stage() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-12b2ace6cd5e"), pulled("ezv-12b2ace6cd5e")]);
    ledger.set("ezviz", "ezv-12b2ace6cd5e", Stage::Tried);
    assert!(ledger.save(&dir(&tmp)));

    let read = Ledger::load(&dir(&tmp)).expect("readable");
    assert_eq!(read, ledger);
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].stage, Stage::Tried);
}

#[test]
fn merge_keeps_the_stage_of_a_known_sign_in() {
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-1")]);
    ledger.set("ezviz", "ezv-1", Stage::Tried);
    ledger.merge(&[pulled("ezv-1"), pulled("ezv-2")]);
    let stages: Vec<_> = ledger.entries.iter().map(|e| e.stage).collect();
    assert_eq!(stages, [Stage::Tried, Stage::Waiting]);
}

#[test]
fn a_missing_file_is_empty_and_a_broken_one_unreadable() {
    let tmp = tempfile::tempdir().expect("tmp");
    assert_eq!(Ledger::load(&dir(&tmp)), Some(Ledger::default()));
    std::fs::write(tmp.path().join(FILE), b"{not json").expect("write");
    assert_eq!(Ledger::load(&dir(&tmp)), None);
}

#[test]
fn a_failed_save_says_so() {
    let tmp = tempfile::tempdir().expect("tmp");
    let gone = DataDir::resolve(Some(tmp.path().join("missing").into()), tmp.path());
    assert!(!Ledger::default().save(&gone));
}

#[test]
fn merge_keeps_at_most_four_sign_ins_per_bridge() {
    let mut ledger = Ledger::default();
    let many: Vec<_> = (0..10).map(|i| pulled(&format!("ezv-{i}"))).collect();
    ledger.merge(&many);
    assert_eq!(ledger.entries.len(), 4);
}

#[test]
fn finished_sign_ins_do_not_count_toward_the_cap() {
    let mut ledger = Ledger::default();
    let first: Vec<_> = (0..4).map(|i| pulled(&format!("ezv-{i}"))).collect();
    ledger.merge(&first);
    ledger.set("ezviz", "ezv-0", Stage::Tried);
    ledger.set("ezviz", "ezv-1", Stage::Done);
    ledger.merge(&[pulled("ezv-new")]);
    assert!(
        ledger.has("ezviz", "ezv-new"),
        "room is left by the finished ones"
    );
    // Two Waiting and the new one; the fourth waiting slot is still free, the fifth is not.
    ledger.merge(&[pulled("ezv-x"), pulled("ezv-y")]);
    let waiting = ledger.entries.iter().filter(|e| e.stage == Stage::Waiting);
    assert_eq!(waiting.count(), 4);
    assert!(!ledger.has("ezviz", "ezv-y"));
}

#[test]
fn the_file_holds_names_only() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-1")]);
    ledger.save(&dir(&tmp));
    let text = std::fs::read_to_string(tmp.path().join(FILE)).expect("read");
    assert!(!text.contains("fake-user"), "{text}");
    assert!(!text.contains("FAKE-PASSWORD"), "{text}");
}

#[test]
fn only_fixed_ezviz_hosts_are_regions() {
    for ok in ["", "apiieu.ezvizlife.com", "apiirus.ezvizru.com"] {
        assert!(region_ok("ezviz", ok), "{ok}");
    }
    for bad in [
        "evil.example.com",
        "a.b.ezvizlife.com",
        "https://apiieu.ezvizlife.com",
        "apiieu.ezvizlife.com/path",
        "127.0.0.1",
        " apiieu.ezvizlife.com",
        "APIIEU.ezvizlife.com",
    ] {
        assert!(!region_ok("ezviz", bad), "{bad}");
    }
    assert!(!region_ok("imou", ""));
}

#[test]
fn stored_values_skip_missing_fields_and_report_store_faults() {
    let store = InMemorySecretStore::new();
    let r = login_ref("ezviz", "ezv-1", "account");
    store
        .set(&r, &SecretString::from("fake-user"))
        .expect("set");
    let values = stored_values(&store, "ezviz", "ezv-1").expect("values");
    assert_eq!(values.keys().collect::<Vec<_>>(), ["account"]);

    store.set_unavailable(true);
    assert!(stored_values(&store, "ezviz", "ezv-1").is_err());
}

#[test]
fn prefill_fills_empty_buffers_of_a_tried_sign_in() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = InMemorySecretStore::new();
    store_login(&store, "ezv-1", "apiieu.ezvizlife.com");
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-1")]);
    ledger.set("ezviz", "ezv-1", Stage::Tried);
    ledger.save(&dir(&tmp));

    let mut buffers = HashMap::from([(
        "ezviz".to_owned(),
        HashMap::from([("account".to_owned(), "typed".to_owned())]),
    )]);
    prefill(&dir(&tmp), &store, &mut buffers, "ezviz", true);
    let b = &buffers["ezviz"];
    assert_eq!(b["account"], "typed", "a typed value is kept");
    assert_eq!(b["password"], "FAKE-PASSWORD");
    assert_eq!(b["region"], "apiieu.ezvizlife.com");
}

#[test]
fn prefill_skips_an_unknown_region_and_untried_sign_ins() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = InMemorySecretStore::new();
    store_login(&store, "ezv-1", "evil.example.com");
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-1")]);
    ledger.save(&dir(&tmp));

    let mut buffers = HashMap::new();
    prefill(&dir(&tmp), &store, &mut buffers, "ezviz", true);
    assert!(buffers.is_empty(), "a waiting sign-in is not filled in");

    ledger.set("ezviz", "ezv-1", Stage::Tried);
    ledger.save(&dir(&tmp));
    prefill(&dir(&tmp), &store, &mut buffers, "ezviz", true);
    assert!(!buffers["ezviz"].contains_key("region"));
    assert_eq!(buffers["ezviz"]["password"], "FAKE-PASSWORD");
}

#[test]
fn prefill_fills_nothing_with_the_passwords_switch_off() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = InMemorySecretStore::new();
    store_login(&store, "ezv-1", "apiieu.ezvizlife.com");
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-1")]);
    ledger.set("ezviz", "ezv-1", Stage::Tried);
    ledger.save(&dir(&tmp));

    let mut buffers = HashMap::new();
    prefill(&dir(&tmp), &store, &mut buffers, "ezviz", false);
    assert!(buffers.is_empty(), "pulled values stay out of the form");
}
