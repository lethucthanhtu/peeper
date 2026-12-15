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
fn only_accounts_that_are_on_the_device_leave_room_under_the_cap() {
    let mut ledger = Ledger::default();
    let first: Vec<_> = (0..4).map(|i| pulled(&format!("ezv-{i}"))).collect();
    ledger.merge(&first);
    ledger.set("ezviz", "ezv-0", Stage::Tried);
    ledger.set("ezviz", "ezv-1", Stage::Done);
    // A spent try keeps its slot; a Done account frees one.
    ledger.merge(&[pulled("ezv-new"), pulled("ezv-more")]);
    assert!(ledger.has("ezviz", "ezv-new"), "the Done entry left room");
    assert!(
        !ledger.has("ezviz", "ezv-more"),
        "a Tried entry must not leave room for a forged one"
    );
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

#[test]
fn a_done_shell_from_an_older_version_is_offered_once_more_and_only_once() {
    // A ledger written before ADR-0084 shells were told apart has no `shells_checked` field.
    let old = br#"{"entries":[{"bridge":"ezviz","account":"ezv-1","stage":"done"}]}"#;
    let mut ledger: Ledger = serde_json::from_slice(old).expect("old file");
    assert_eq!(ledger.reopen_shells(|_| true), 1);
    assert_eq!(ledger.entries[0].stage, Stage::Waiting);

    // Once checked, a later Done entry stays Done, also after a restart.
    ledger.set("ezviz", "ezv-1", Stage::Done);
    let tmp = tempfile::tempdir().expect("tmp");
    assert!(ledger.save(&dir(&tmp)));
    let mut read = Ledger::load(&dir(&tmp)).expect("readable");
    assert_eq!(read.reopen_shells(|_| true), 0);
    assert_eq!(read.entries[0].stage, Stage::Done);
}

#[test]
fn reopening_shells_keeps_tried_entries_and_the_cap() {
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-1"), pulled("ezv-2")]);
    ledger.set("ezviz", "ezv-1", Stage::Done);
    ledger.set("ezviz", "ezv-2", Stage::Tried);
    assert_eq!(ledger.clone().reopen_shells(|e| e.account == "ezv-2"), 0);

    let ids = ["ezv-3", "ezv-4", "ezv-5"];
    ledger.merge(&ids.map(pulled));
    assert_eq!(ledger.reopen_shells(|_| true), 0);
    assert_eq!(ledger.entries[0].stage, Stage::Done);
}

#[test]
fn reopening_shells_fills_the_cap_and_stops() {
    let mut ledger = Ledger::default();
    ledger.merge(&["ezv-1", "ezv-2", "ezv-3", "ezv-4"].map(pulled));
    for id in ["ezv-1", "ezv-2", "ezv-3"] {
        ledger.set("ezviz", id, Stage::Done);
    }
    // Two open (ezv-4, ezv-5) leave room for two of the three done shells.
    ledger.merge(&[pulled("ezv-5")]);
    assert_eq!(ledger.reopen_shells(|_| true), 2);
    let done = (ledger.entries.iter()).filter(|e| e.stage == Stage::Done);
    assert_eq!(done.count(), 1);
}
