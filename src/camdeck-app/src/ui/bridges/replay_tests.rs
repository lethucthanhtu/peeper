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
    ledger.set("ezviz", "ezv-12b2ace6cd5e", Stage::GaveUp);
    assert!(ledger.save(&dir(&tmp)));

    let read = Ledger::load(&dir(&tmp)).expect("readable");
    assert_eq!(read, ledger);
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].stage, Stage::GaveUp);
}

#[test]
fn merge_keeps_the_stage_of_a_known_sign_in() {
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-1")]);
    ledger.set("ezviz", "ezv-1", Stage::GaveUp);
    ledger.merge(&[pulled("ezv-1"), pulled("ezv-2")]);
    let stages: Vec<_> = ledger.entries.iter().map(|e| e.stage).collect();
    assert_eq!(stages, [Stage::GaveUp, Stage::Waiting]);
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
fn merge_keeps_every_pulled_sign_in() {
    let mut ledger = Ledger::default();
    let six: Vec<_> = (0..6).map(|i| pulled(&format!("ezv-{i}"))).collect();
    ledger.merge(&six);
    assert_eq!(ledger.entries.len(), 6, "no account is dropped");
    assert!(ledger.entries.iter().all(|e| e.stage == Stage::Waiting));
}

#[test]
fn a_tried_entry_of_an_older_version_loads_as_given_up_and_saves_the_same() {
    let old = br#"{"entries":[{"bridge":"ezviz","account":"ezv-1","stage":"tried"}],"shells_checked":true}"#;
    let ledger: Ledger = serde_json::from_slice(old).expect("old file");
    let e = &ledger.entries[0];
    assert_eq!((e.stage, e.attempts, e.at), (Stage::GaveUp, 0, 0));
    assert!(!e.open(u64::MAX), "an older version spent its try");
    let text = String::from_utf8(serde_json::to_vec(&ledger).expect("json")).expect("utf8");
    assert!(text.contains(r#""stage":"tried""#), "{text}");
    assert!(!text.contains("attempts"), "{text}");
}

#[test]
fn a_failed_try_waits_longer_each_time_then_gives_up() {
    let mut e = Entry::new("ezviz", "ezv-1");
    e.start(1_000);
    assert_eq!(e.stage, Stage::InProgress);
    assert!(!e.open(1_000), "a running sign-in is not started again");
    e.fail(1_000, true);
    assert_eq!((e.stage, e.attempts), (Stage::Failed, 1));
    assert!(!e.open(1_000 + BACKOFF_SECS - 1));
    assert!(e.open(1_000 + BACKOFF_SECS));
    e.fail(2_000, true);
    assert_eq!(e.at, 2_000 + 2 * BACKOFF_SECS, "the wait doubles");
    for _ in 2..MAX_ATTEMPTS {
        e.fail(3_000, true);
    }
    assert_eq!(e.stage, Stage::GaveUp, "no try is left");
    assert!(!e.open(u64::MAX));
}

#[test]
fn an_interrupted_try_is_due_at_once_and_a_lease_goes_stale() {
    let mut e = Entry::new("ezviz", "ezv-1");
    e.start(1_000);
    assert!(!e.stale(1_000, true), "a running job holds its lease");
    assert!(e.stale(1_000, false), "no job runs it in this process");
    assert!(e.stale(1_000 + LEASE_SECS, true), "the lease ran out");
    e.fail(1_000, false);
    assert_eq!((e.stage, e.attempts), (Stage::Failed, 1));
    assert!(e.open(1_000));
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
fn prefill_fills_empty_buffers_of_a_sign_in_that_did_not_finish() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = InMemorySecretStore::new();
    store_login(&store, "ezv-1", "apiieu.ezvizlife.com");
    let mut ledger = Ledger::default();
    ledger.merge(&[pulled("ezv-1")]);
    ledger.set("ezviz", "ezv-1", Stage::GaveUp);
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

    ledger.set("ezviz", "ezv-1", Stage::GaveUp);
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
    ledger.set("ezviz", "ezv-1", Stage::GaveUp);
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
fn reopening_shells_reopens_every_done_shell_and_keeps_given_up_ones() {
    let mut ledger = Ledger::default();
    let ids = ["ezv-1", "ezv-2", "ezv-3", "ezv-4", "ezv-5", "ezv-6"];
    ledger.merge(&ids.map(pulled));
    for id in ids {
        ledger.set("ezviz", id, Stage::Done);
    }
    ledger.set("ezviz", "ezv-6", Stage::GaveUp);
    assert_eq!(ledger.reopen_shells(|_| true), 5);
    assert_eq!(ledger.entries[5].stage, Stage::GaveUp);
}
