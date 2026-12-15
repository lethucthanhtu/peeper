//! State left by 0.5.54, which kept no cloud sign-in for sync: an Imou account is backfilled
//! from its bridge credentials and pushed by the next round; an EZVIZ account, which keeps only
//! session tokens, is listed for the sign-in notice and syncs nothing. Every value is fake.

use std::path::Path;
use std::sync::{Arc, mpsc};

use camdeck_config::model::{AccountMeta, BridgeConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{InMemorySecretStore, SecretStore, SecretString};
use camdeck_sync::RecordKind;
use secrecy::ExposeSecret;

use super::Notifier;
use super::check;
use crate::record_sync::bridge_login::{BridgeLoginPayload, login_ref};
use crate::record_sync::bridge_login_store::{UnsyncedSignIn, backfill_imou, unsynced_sign_ins};
use crate::record_sync::secret_store::Secrets;
use crate::state::{AppState, Msg, update};

const IMOU: &str = "imo-0123456789ab";
const EZVIZ: &str = "ezv-0123456789ab";
const TOKEN: &str = "FAKE-IMOU-TOKEN";

fn account(id: &str, label: &str) -> AccountMeta {
    AccountMeta {
        account_id: id.to_owned(),
        display_name: Some(label.to_owned()),
        credential_refs: Vec::new(),
    }
}

/// A config as 0.5.54 left it: one EZVIZ and one Imou account.
fn old_config(sync_passwords: bool) -> Config {
    let mut cfg = Config::default();
    cfg.sync.sync_passwords = sync_passwords;
    for (bridge, id, label) in [("ezviz", EZVIZ, "f***@example.com"), ("imou", IMOU, "Shop")] {
        let accounts = vec![account(id, label)];
        let b = BridgeConfig {
            enabled: true,
            accounts,
        };
        cfg.bridges.insert(bridge.into(), b);
    }
    cfg
}

fn put(store: &InMemorySecretStore, at: &CredentialRef, value: &str) {
    store.set(at, &SecretString::from(value)).expect("set");
}

/// The bridges' own credentials as 0.5.54 left them: vendor values and tokens only.
fn old_store() -> Arc<InMemorySecretStore> {
    let store = Arc::new(InMemorySecretStore::new());
    for (field, value) in [
        ("appId", "FAKE-APP-ID"),
        ("appSecret", "FAKE-APP-SECRET"),
        ("accessToken", TOKEN),
        ("apiDomain", "https://imou.invalid"),
    ] {
        put(&store, &CredentialRef::bridge("imou", IMOU, field), value);
    }
    for (field, value) in [
        ("sessionId", "FAKE-SESSION"),
        ("refreshSessionId", "FAKE-R"),
    ] {
        put(&store, &CredentialRef::bridge("ezviz", EZVIZ, field), value);
    }
    store
}

fn synced(store: &InMemorySecretStore, bridge: &str, account: &str, field: &str) -> Option<String> {
    let s = store.get(&login_ref(bridge, account, field)).ok()?;
    Some(s.expose_secret().to_owned())
}

fn run(store: &InMemorySecretStore, cfg: &Config, copy: bool) -> Vec<Msg> {
    let (tx, rx) = mpsc::channel();
    let n = Notifier {
        tx,
        repaint: Arc::new(|| {}),
    };
    check(store, cfg, copy, &n);
    rx.try_iter().collect()
}

fn ezviz_notice() -> UnsyncedSignIn {
    UnsyncedSignIn {
        bridge: "ezviz".into(),
        account_id: EZVIZ.into(),
        label: "f***@example.com".into(),
    }
}

#[test]
fn old_state_backfills_imou_for_the_next_round_and_lists_ezviz() {
    let store = old_store();
    let cfg = old_config(true);
    let msgs = run(&store, &cfg, true);
    assert!(matches!(msgs.first(), Some(Msg::SyncSoon)), "{msgs:?}");
    assert!(
        matches!(msgs.last(), Some(Msg::BridgeSignInsUnsynced(l)) if *l == [ezviz_notice()]),
        "{msgs:?}"
    );
    // The next round pushes the Imou sign-in with its two allowed fields, and nothing of EZVIZ.
    let items = Secrets::new(store.clone()).local(&cfg, &[]).items();
    let secrets: Vec<_> = items
        .iter()
        .filter(|i| i.kind == RecordKind::Secret)
        .collect();
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].local_id, format!("bridge-login:imou:{IMOU}"));
    let p = BridgeLoginPayload::decode(&secrets[0].payload).expect("decode");
    let names: Vec<&str> = p.fields.keys().map(String::as_str).collect();
    assert_eq!(names, ["appId", "appSecret"]);
    let raw = String::from_utf8_lossy(&secrets[0].payload);
    assert!(!raw.contains(TOKEN) && !raw.contains("imou.invalid"));
    assert_eq!(synced(&store, "imou", IMOU, "accessToken"), None);
}

#[test]
fn backfill_is_idempotent_and_keeps_a_typed_value() {
    let store = old_store();
    let cfg = old_config(true);
    assert_eq!(backfill_imou(&*store, &cfg), 1);
    assert_eq!(backfill_imou(&*store, &cfg), 0);
    let again = run(&store, &cfg, true);
    assert!(!again.iter().any(|m| matches!(m, Msg::SyncSoon)));
    // A sign-in typed since then is newer: never overwritten, never completed from the bridge.
    let typed = old_store();
    put(&typed, &login_ref("imou", IMOU, "appId"), "TYPED-APP-ID");
    assert_eq!(backfill_imou(&*typed, &cfg), 0);
    assert_eq!(
        synced(&typed, "imou", IMOU, "appId").as_deref(),
        Some("TYPED-APP-ID")
    );
    assert_eq!(synced(&typed, "imou", IMOU, "appSecret"), None);
}

#[test]
fn nothing_is_copied_while_passwords_do_not_sync() {
    let store = old_store();
    let msgs = run(&store, &old_config(false), false);
    assert!(!msgs.iter().any(|m| matches!(m, Msg::SyncSoon)));
    assert_eq!(synced(&store, "imou", IMOU, "appId"), None);
    assert_eq!(synced(&store, "imou", IMOU, "appSecret"), None);
}

#[test]
fn an_ezviz_account_leaves_the_notice_once_its_sign_in_is_kept() {
    let store = old_store();
    let cfg = old_config(true);
    backfill_imou(&*store, &cfg);
    assert_eq!(unsynced_sign_ins(&*store, &cfg), [ezviz_notice()]);
    put(&store, &login_ref("ezviz", EZVIZ, "account"), "fake-user");
    assert_eq!(unsynced_sign_ins(&*store, &cfg), [ezviz_notice()]);
    put(
        &store,
        &login_ref("ezviz", EZVIZ, "password"),
        "FAKE-PASSWORD",
    );
    assert!(unsynced_sign_ins(&*store, &cfg).is_empty());
}

#[test]
fn the_state_drops_an_account_whose_sign_in_settled() {
    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    let mut state = AppState::new(&dir, &Config::default(), Layout::default());
    update(&mut state, Msg::BridgeSignInsUnsynced(vec![ezviz_notice()]));
    assert_eq!(state.unsynced_sign_ins, [ezviz_notice()]);
    update(
        &mut state,
        Msg::BridgeSignInSettled("ezviz".into(), EZVIZ.into()),
    );
    assert!(state.unsynced_sign_ins.is_empty());
}

#[test]
fn only_a_sign_in_the_vendor_asked_a_code_for_waits_for_a_code() {
    use crate::ui::bridges::replay::{Entry, Ledger, Stage};
    let tmp = tempfile::tempdir().expect("tmp");
    let dir = DataDir::resolve(Some(tmp.path().into()), Path::new("E:\\unused"));
    let stages = [
        Stage::NeedsCode,
        Stage::Failed,
        Stage::GaveUp,
        Stage::InProgress,
    ];
    let mut ledger = Ledger::default();
    for (i, stage) in stages.into_iter().enumerate() {
        ledger.entries.push(Entry {
            stage,
            ..Entry::new("ezviz", &format!("ezv-{i}"))
        });
    }
    assert!(ledger.save(&dir));
    let want: std::collections::BTreeSet<_> = [("ezviz".to_owned(), "ezv-0".to_owned())].into();
    assert_eq!(super::asking_code(&dir), want);
}
