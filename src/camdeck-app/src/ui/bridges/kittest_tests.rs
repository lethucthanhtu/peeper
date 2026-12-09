//! AccessKit-level tests of the bridges dialog body, driven by `egui_kittest`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use camdeck_bridge::host::LoginStep;
use camdeck_config::model::{AccountMeta, BridgeConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;

/// Everything `show_body` needs besides the app state, kept alive for the harness.
struct Env {
    _home: tempfile::TempDir,
    data_dir: DataDir,
    store: Arc<dyn SecretStore>,
    tokio: tokio::runtime::Runtime,
    states: StateLookup,
    login_steps: Arc<Mutex<HashMap<String, LoginStep>>>,
    bridges_root: std::path::PathBuf,
}

impl Env {
    fn new(bridge_state: Option<BridgeState>) -> Self {
        let home = tempfile::tempdir().expect("tempdir");
        Self {
            data_dir: DataDir::resolve(Some(home.path().join("data").into()), home.path()),
            store: Arc::new(InMemorySecretStore::new()),
            tokio: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime"),
            states: Arc::new(move |_| bridge_state),
            login_steps: Arc::new(Mutex::new(HashMap::new())),
            bridges_root: home.path().join("bridges"),
            _home: home,
        }
    }

    fn dialogs(&self) -> DialogContext<'_> {
        DialogContext {
            data_dir: &self.data_dir,
            store: &self.store,
            discovery: None,
            runtime_handle: self.tokio.handle(),
            bridges_root: &self.bridges_root,
            bridge_states: &self.states,
            login_steps: &self.login_steps,
        }
    }
}

/// The state a bridges harness frame works on.
pub(super) struct Hs {
    state: AppState,
    mem: BridgesState,
    cloud: CloudSnapshot,
    /// Every message the body returned, in order.
    msgs: Vec<Msg>,
    env: Env,
}

/// One bridge row, English. `accounts` names the signed-in accounts; `rows` is how many bridges
/// are installed (0 for the empty state).
pub(super) fn open(
    rows: usize,
    accounts: &[&str],
    bridge_state: Option<BridgeState>,
) -> Harness<'static, Hs> {
    i18n::set_lang(i18n::Lang::En);
    let env = Env::new(bridge_state);
    let mut state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    state.settings.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts: accounts
                .iter()
                .map(|id| AccountMeta {
                    account_id: (*id).into(),
                    display_name: Some(format!("Name of {id}")),
                    credential_refs: Vec::new(),
                })
                .collect(),
        },
    );
    let rows = (0..rows)
        .map(|_| Row {
            id: "ezviz".into(),
            name: "EZVIZ".into(),
            version: "1.0".into(),
            login: LoginKind::CaptchaSms,
        })
        .collect();
    let hs = Hs {
        state,
        mem: BridgesState {
            rows: Some(rows),
            ..BridgesState::default()
        },
        cloud: CloudSnapshot::default(),
        msgs: Vec::new(),
        env,
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(560.0, 900.0))
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let dialogs = hs.env.dialogs();
                let msgs = show_body(ui, &hs.state, &dialogs, &hs.cloud, &mut hs.mem);
                hs.msgs.extend(msgs);
            },
            hs,
        );
    h.run();
    h
}

fn click_button(h: &mut Harness<'static, Hs>, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    h.run();
}

fn has_button(h: &Harness<'static, Hs>, label: &str) -> bool {
    h.query_by_role_and_label(Role::Button, label).is_some()
}

fn sign_outs<'a>(h: &'a Harness<'static, Hs>) -> Vec<&'a Msg> {
    h.state()
        .msgs
        .iter()
        .filter(|m| matches!(m, Msg::BridgeAccount(_, _, AccountOp::Logout)))
        .collect()
}

const SIGN_OUT: &str = "Sign out";
const YES: &str = "Yes, sign out of EZVIZ";

#[test]
fn signing_out_asks_before_it_sends_anything() {
    let mut h = open(1, &["account-one"], None);
    assert!(!has_button(&h, YES), "no question before the click");
    click_button(&mut h, SIGN_OUT);
    assert!(
        h.query_by_label(i18n::t(i18n::Key::BridgesSignOutQuestion))
            .is_some(),
        "the question is on screen"
    );
    assert!(has_button(&h, YES));
    assert!(has_button(&h, i18n::t(i18n::Key::Cancel)));
    assert!(sign_outs(&h).is_empty(), "the click alone signs nobody out");
}

#[test]
fn cancelling_the_sign_out_question_does_nothing() {
    let mut h = open(1, &["account-one"], None);
    click_button(&mut h, SIGN_OUT);
    click_button(&mut h, i18n::t(i18n::Key::Cancel));
    assert!(sign_outs(&h).is_empty());
    assert!(!has_button(&h, YES), "the question is gone");
    assert!(has_button(&h, SIGN_OUT), "the account is as before");
}

#[test]
fn confirming_the_sign_out_question_sends_the_sign_out() {
    let mut h = open(1, &["account-one", "account-two"], None);
    // Two accounts: the question is about the one whose button was pressed.
    h.get_all_by_role_and_label(Role::Button, SIGN_OUT)
        .nth(1)
        .expect("a second Sign out")
        .click();
    h.run();
    click_button(&mut h, YES);
    let sent = sign_outs(&h);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        matches!(sent[0], Msg::BridgeAccount(b, a, AccountOp::Logout) if b == "ezviz" && a == "account-two"),
        "{sent:?}"
    );
    assert!(!has_button(&h, YES), "the question closes after the answer");
}
