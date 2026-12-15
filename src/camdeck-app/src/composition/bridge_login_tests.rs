use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use camdeck_bridge::host::{FieldKind, LoginField};
use camdeck_config::model::{AccountMeta, BridgeConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::InMemorySecretStore;
use camdeck_lan::provider::LanProvider;

use super::super::runtime::on_login_submitted;
use super::super::{Effect, apply};
use super::*;
use crate::cloud::diag::tests::capture as capture_logs;
use crate::state::Msg;

const PASSWORD: &str = "FAKE-PASSWORD";
/// The EZVIZ CAPTCHA field (the bridge keeps its name private).
const CAPTCHA_FIELD: &str = "imageCode";

struct Fixture {
    _home: tempfile::TempDir,
    _tokio: tokio::runtime::Runtime,
    rt: Runtime,
    state: AppState,
    mem: Arc<InMemorySecretStore>,
}

fn fixture(sync_passwords: bool) -> Fixture {
    let home = tempfile::tempdir().unwrap();
    let dir = DataDir::resolve(
        Some(home.path().join("data").into()),
        Path::new("E:\\unused"),
    );
    let tokio = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let mem = Arc::new(InMemorySecretStore::new());
    let store: Arc<dyn SecretStore> = mem.clone();
    let lan = Arc::new(LanProvider::new(store.clone(), None));
    let mut state = AppState::new(&dir, &Config::default(), Layout::default());
    state.settings.sync_passwords = sync_passwords;
    let rt = Runtime::new(
        tokio.handle().clone(),
        Arc::new(ConfigStore::new(dir)),
        store,
        lan,
        home.path().join("bridges"),
    );
    Fixture {
        _home: home,
        _tokio: tokio,
        rt,
        state,
        mem,
    }
}

fn notifier() -> (Notifier, mpsc::Receiver<Msg>) {
    let (tx, rx) = mpsc::channel();
    let n = Notifier {
        tx,
        repaint: Arc::new(|| {}),
    };
    (n, rx)
}

fn ask(login_id: &str, field: &str, kind: FieldKind) -> LoginStep {
    asks(login_id, &[field], kind)
}

fn asks(login_id: &str, names: &[&str], kind: FieldKind) -> LoginStep {
    let field = |name: &&str| LoginField {
        name: (*name).into(),
        label: (*name).into(),
        kind,
        image: None,
    };
    LoginStep::UserInput {
        login_id: login_id.into(),
        fields: names.iter().map(field).collect(),
        error: None,
    }
}

fn done(account: &str) -> LoginStep {
    LoginStep::Complete {
        login_id: "L1".into(),
        account_id: account.into(),
        display_name: None,
        credentials: Default::default(),
    }
}

fn typed(pairs: &[(&str, &str)]) -> BTreeMap<String, SecretString> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), SecretString::from((*v).to_owned())))
        .collect()
}

fn ezviz_typed() -> BTreeMap<String, SecretString> {
    typed(&[
        ("account", "fake-user"),
        ("password", PASSWORD),
        ("region", "eu"),
        ("smsCode", "123456"),
        ("sessionId", "fake-token"),
    ])
}

fn get(f: &Fixture, bridge: &str, account: &str, field: &str) -> Option<String> {
    let r = login_ref(bridge, account, field);
    f.mem.get(&r).ok().map(|v| v.expose_secret().to_owned())
}

/// Opens a sign-in on `bridge` that asks for every field of `first` and submits it the way
/// the submit effect does, answering with each of `steps` in turn; a `UserInput` answer is
/// submitted again with `next`.
fn sign_in(
    f: &Fixture,
    bridge: &str,
    first: BTreeMap<String, SecretString>,
    steps: Vec<Result<LoginStep, Error>>,
    next: BTreeMap<String, SecretString>,
) {
    let maps = LoginMaps::of(&f.rt);
    let (n, _rx) = notifier();
    let names: Vec<&str> = first.keys().map(String::as_str).collect();
    on_login_step(
        &maps,
        bridge,
        None,
        Ok(asks("L1", &names, FieldKind::Text)),
        &n,
    );
    let mut fields = first.clone();
    for step in steps {
        lock(&maps.steps).remove(bridge);
        let pending = take_pending(&f.state, &f.rt, bridge, &fields).expect("a pending sign-in");
        on_login_submitted(&maps, bridge, pending, step, &n);
        fields = next.clone();
    }
}

#[test]
fn a_completed_sign_in_keeps_exactly_the_allowed_fields() {
    let f = fixture(true);
    sign_in(
        &f,
        "ezviz",
        ezviz_typed(),
        vec![Ok(done("acc-1"))],
        BTreeMap::new(),
    );
    assert_eq!(
        get(&f, "ezviz", "acc-1", "account").as_deref(),
        Some("fake-user")
    );
    assert_eq!(
        get(&f, "ezviz", "acc-1", "password").as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(get(&f, "ezviz", "acc-1", "region").as_deref(), Some("eu"));
    assert_eq!(get(&f, "ezviz", "acc-1", "smsCode"), None);
    assert_eq!(get(&f, "ezviz", "acc-1", "sessionId"), None);
}

#[test]
fn imou_keeps_only_the_app_id_and_secret() {
    let f = fixture(true);
    let first = typed(&[
        ("appId", "fake-app"),
        ("appSecret", PASSWORD),
        ("extra", "x"),
    ]);
    sign_in(&f, "imou", first, vec![Ok(done("acc-2"))], BTreeMap::new());
    assert_eq!(
        get(&f, "imou", "acc-2", "appId").as_deref(),
        Some("fake-app")
    );
    assert_eq!(
        get(&f, "imou", "acc-2", "appSecret").as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(get(&f, "imou", "acc-2", "extra"), None);
}

#[test]
fn an_empty_region_is_not_kept() {
    let f = fixture(true);
    let stale = SecretString::from("eu".to_owned());
    f.mem
        .set(&login_ref("ezviz", "acc-1", "region"), &stale)
        .unwrap();
    let first = typed(&[
        ("account", "fake-user"),
        ("password", PASSWORD),
        ("region", ""),
    ]);
    sign_in(&f, "ezviz", first, vec![Ok(done("acc-1"))], BTreeMap::new());
    assert_eq!(
        get(&f, "ezviz", "acc-1", "password").as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(get(&f, "ezviz", "acc-1", "region"), None);
}

#[test]
fn a_code_step_then_completion_keeps_the_first_step_only() {
    let f = fixture(true);
    let steps = vec![
        Ok(ask("L1", "smsCode", FieldKind::Secret)),
        Ok(ask("L1", CAPTCHA_FIELD, FieldKind::Captcha)),
        Ok(done("acc-1")),
    ];
    let next = typed(&[
        ("smsCode", "123456"),
        (CAPTCHA_FIELD, "ab12"),
        ("password", "x"),
    ]);
    sign_in(
        &f,
        "ezviz",
        typed(&[("account", "fake-user"), ("password", PASSWORD)]),
        steps,
        next,
    );
    assert_eq!(
        get(&f, "ezviz", "acc-1", "account").as_deref(),
        Some("fake-user")
    );
    // A later step keeps only the fields it asked for, so a stray value cannot replace these.
    assert_eq!(
        get(&f, "ezviz", "acc-1", "password").as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(get(&f, "ezviz", "acc-1", "smsCode"), None);
    assert_eq!(get(&f, "ezviz", "acc-1", CAPTCHA_FIELD), None);
}

#[test]
fn a_dropped_cloud_keeps_the_capture_for_the_retry() {
    let f = fixture(true);
    let steps = vec![Err(Error::Timeout), Ok(done("acc-1"))];
    let corrected = typed(&[("password", "FAKE-PASSWORD-2")]);
    sign_in(&f, "ezviz", ezviz_typed(), steps, corrected);
    let password = get(&f, "ezviz", "acc-1", "password");
    assert_eq!(password.as_deref(), Some("FAKE-PASSWORD-2"));
    let account = get(&f, "ezviz", "acc-1", "account");
    assert_eq!(account.as_deref(), Some("fake-user"));
}

#[test]
fn a_captcha_field_is_never_kept_whatever_its_name() {
    let f = fixture(true);
    let maps = LoginMaps::of(&f.rt);
    let (n, _rx) = notifier();
    let step = ask("L1", "password", FieldKind::Captcha);
    on_login_step(&maps, "ezviz", None, Ok(step), &n);
    let answer = typed(&[("password", "ab12")]);
    let pending = take_pending(&f.state, &f.rt, "ezviz", &answer).unwrap();
    assert!(pending.capture.is_none());
}

#[test]
fn turning_the_switch_off_mid_sign_in_drops_what_was_kept() {
    let mut f = fixture(true);
    let maps = LoginMaps::of(&f.rt);
    let (n, _rx) = notifier();
    let first = ask("L1", "password", FieldKind::Secret);
    on_login_step(&maps, "ezviz", None, Ok(first), &n);
    let pending = take_pending(&f.state, &f.rt, "ezviz", &ezviz_typed()).unwrap();
    assert!(pending.capture.is_some());
    let code = Ok(ask("L1", "smsCode", FieldKind::Secret));
    finish_submit(&maps, "ezviz", pending.capture, code, &n);
    f.state.settings.sync_passwords = false;
    let answer = typed(&[("smsCode", "123456")]);
    let pending = take_pending(&f.state, &f.rt, "ezviz", &answer).unwrap();
    finish_submit(&maps, "ezviz", pending.capture, Ok(done("acc-1")), &n);
    assert_eq!(get(&f, "ezviz", "acc-1", "password"), None);
}

#[test]
fn nothing_is_kept_with_the_switch_off() {
    let f = fixture(false);
    sign_in(
        &f,
        "ezviz",
        ezviz_typed(),
        vec![Ok(done("acc-1"))],
        BTreeMap::new(),
    );
    assert_eq!(get(&f, "ezviz", "acc-1", "password"), None);
    assert_eq!(get(&f, "ezviz", "acc-1", "account"), None);
}

#[test]
fn nothing_is_kept_without_a_completed_sign_in() {
    let f = fixture(true);
    sign_in(
        &f,
        "ezviz",
        ezviz_typed(),
        vec![Err(Error::Auth { user_action: false })],
        BTreeMap::new(),
    );
    sign_in(
        &f,
        "ezviz",
        ezviz_typed(),
        vec![Ok(ask("L1", "smsCode", FieldKind::Secret))],
        BTreeMap::new(),
    );
    sign_in(
        &f,
        "ezviz",
        ezviz_typed(),
        vec![Ok(ask("L1", CAPTCHA_FIELD, FieldKind::Captcha))],
        BTreeMap::new(),
    );
    for field in ["account", "password", "region"] {
        assert_eq!(get(&f, "ezviz", "acc-1", field), None, "{field}");
    }
}

#[test]
fn a_bridge_without_allowed_fields_keeps_nothing() {
    let f = fixture(true);
    sign_in(
        &f,
        "fake",
        ezviz_typed(),
        vec![Ok(done("acc-1"))],
        BTreeMap::new(),
    );
    for field in ["account", "password", "region"] {
        assert_eq!(get(&f, "fake", "acc-1", field), None, "{field}");
    }
}

fn configured(f: &mut Fixture) {
    for (field, value) in [("account", "fake-user"), ("password", PASSWORD)] {
        let v = SecretString::from(value.to_owned());
        f.mem.set(&login_ref("ezviz", "acc-1", field), &v).unwrap();
    }
    let token = CredentialRef::new("bridge/ezviz/acc-1/sessionId");
    f.mem
        .set(&token, &SecretString::from("fake-token".to_owned()))
        .unwrap();
    let account = AccountMeta {
        account_id: "acc-1".into(),
        display_name: None,
        credential_refs: vec![token.as_str().to_owned()],
    };
    let cfg = BridgeConfig {
        enabled: true,
        accounts: vec![account],
    };
    f.state.settings.bridges.insert("ezviz".into(), cfg);
    f.rt.config.save_config(&f.state.to_config()).unwrap();
    // Another account and another bridge, which a sign-out of ezviz acc-1 must leave alone.
    let other = SecretString::from(PASSWORD.to_owned());
    f.mem
        .set(&login_ref("ezviz", "acc-2", "password"), &other)
        .unwrap();
    f.mem
        .set(&login_ref("imou", "acc-1", "appSecret"), &other)
        .unwrap();
}

#[test]
fn delete_synced_data_forgets_sign_ins_and_keeps_accounts_and_tokens() {
    let mut f = fixture(true);
    configured(&mut f);
    apply(Effect::SyncForgetLocal, &f.state, &mut f.rt);
    assert_eq!(get(&f, "ezviz", "acc-1", "account"), None);
    assert_eq!(get(&f, "ezviz", "acc-1", "password"), None);
    let token = CredentialRef::new("bridge/ezviz/acc-1/sessionId");
    assert!(f.mem.get(&token).is_ok(), "the vendor token stays");
    assert_eq!(f.state.settings.bridges["ezviz"].accounts.len(), 1);
}

#[test]
fn forget_sync_data_while_signed_in_forgets_the_sign_ins_too() {
    let mut f = fixture(true);
    configured(&mut f);
    let effect = Effect::SyncSignOut { forget_data: true };
    apply(effect, &f.state, &mut f.rt);
    assert_eq!(get(&f, "ezviz", "acc-1", "account"), None);
    assert_eq!(get(&f, "ezviz", "acc-1", "password"), None);
    let token = CredentialRef::new("bridge/ezviz/acc-1/sessionId");
    assert!(f.mem.get(&token).is_ok(), "the vendor token stays");
    assert_eq!(f.state.settings.bridges["ezviz"].accounts.len(), 1);
}

#[test]
fn a_plain_sign_out_of_sync_keeps_the_sign_ins() {
    let mut f = fixture(true);
    configured(&mut f);
    let effect = Effect::SyncSignOut { forget_data: false };
    apply(effect, &f.state, &mut f.rt);
    assert!(get(&f, "ezviz", "acc-1", "password").is_some());
}

#[test]
fn delete_synced_data_reads_the_accounts_saved_on_disk() {
    let mut f = fixture(true);
    configured(&mut f);
    // The state has not seen an account a bridge saved to the file since its last refresh.
    f.state.settings.bridges.clear();
    apply(Effect::SyncForgetLocal, &f.state, &mut f.rt);
    assert_eq!(get(&f, "ezviz", "acc-1", "password"), None);
    assert_eq!(get(&f, "ezviz", "acc-1", "account"), None);
}

#[test]
fn a_sign_out_forgets_that_account_only() {
    let mut f = fixture(true);
    configured(&mut f);
    let (n, _rx) = notifier();
    on_account_op(&f.rt, &n, "ezviz", "acc-1", AccountOp::Connect);
    on_account_op(&f.rt, &n, "ezviz", "acc-1", AccountOp::Disconnect);
    assert_eq!(
        get(&f, "ezviz", "acc-1", "password").as_deref(),
        Some(PASSWORD)
    );
    on_account_op(&f.rt, &n, "ezviz", "acc-1", AccountOp::Logout);
    assert_eq!(get(&f, "ezviz", "acc-1", "password"), None);
    assert_eq!(get(&f, "ezviz", "acc-1", "account"), None);
    assert!(
        get(&f, "ezviz", "acc-2", "password").is_some(),
        "another account"
    );
    assert!(
        get(&f, "imou", "acc-1", "appSecret").is_some(),
        "another bridge"
    );
}

#[test]
fn values_never_reach_debug_or_logs() {
    let f = fixture(true);
    let pending = {
        lock(&f.rt.logins).insert(
            "ezviz".into(),
            PendingLogin::of(
                "L1".into(),
                Default::default(),
                asks("L1", &["account", "password"], FieldKind::Secret),
            ),
        );
        take_pending(&f.state, &f.rt, "ezviz", &ezviz_typed()).unwrap()
    };
    let shown = format!("{:?}", pending.capture);
    assert!(
        shown.contains("password") && !shown.contains(PASSWORD),
        "{shown}"
    );
    assert!(!shown.contains("fake-user"), "{shown}");

    f.mem.set_unavailable(true);
    let maps = LoginMaps::of(&f.rt);
    let (n, rx) = notifier();
    let ((), logs) =
        capture_logs(|| finish_submit(&maps, "ezviz", pending.capture, Ok(done("acc-1")), &n));
    assert!(logs.contains("failed"), "a store fault is logged: {logs}");
    let shown = rx.try_iter().any(
        |m| matches!(m, Msg::Banner(b) if b.text == crate::i18n::sync_passwords::keep_failed()),
    );
    assert!(shown, "the user learns the sign-in itself worked");
    assert!(
        !logs.contains(PASSWORD) && !logs.contains("fake-user"),
        "{logs}"
    );
}

#[test]
fn unreachable_cloud_keeps_the_submitted_step_open() {
    let maps = LoginMaps {
        pending: Arc::new(Mutex::new(HashMap::new())),
        steps: Arc::new(Mutex::new(HashMap::new())),
    };
    let (n, rx) = notifier();
    on_login_step(
        &maps,
        "fake",
        None,
        Ok(ask("L1", "password", FieldKind::Secret)),
        &n,
    );
    // The dialog and the submit effect take both out when the user submits.
    let pending = lock(&maps.pending).remove("fake").unwrap();
    lock(&maps.steps).remove("fake");

    on_login_submitted(&maps, "fake", pending, Err(Error::Timeout), &n);
    assert!(matches!(
        lock(&maps.steps).get("fake"),
        Some(LoginStep::UserInput { login_id, .. }) if login_id == "L1"
    ));
    assert_eq!(lock(&maps.pending)["fake"].login_id, "L1");
    let msgs: Vec<Msg> = rx.try_iter().collect();
    assert!(!msgs.iter().any(|m| matches!(m, Msg::CloseDialog)));

    // Any other failure ends the sign-in.
    let pending = lock(&maps.pending).remove("fake").unwrap();
    lock(&maps.steps).remove("fake");
    let auth = Err(Error::Auth { user_action: false });
    on_login_submitted(&maps, "fake", pending, auth, &n);
    assert!(lock(&maps.steps).is_empty());
    assert!(lock(&maps.pending).is_empty());
}

#[path = "bridge_login_sync_tests.rs"]
mod sync;
