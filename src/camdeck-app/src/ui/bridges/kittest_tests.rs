//! AccessKit-level tests of the bridges dialog body, driven by `egui_kittest`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use camdeck_bridge::host::{LoginField, LoginStep};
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
    /// Every URL the body asked the browser to open.
    opened: Vec<String>,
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
        opened: Vec::new(),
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
                let urls = ui.ctx().output(|o| {
                    o.commands
                        .iter()
                        .filter_map(|c| match c {
                            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                });
                hs.opened.extend(urls);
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
fn reopening_the_dialog_drops_an_unanswered_sign_out_question() {
    let mut h = open(1, &["account-one"], None);
    click_button(&mut h, SIGN_OUT);
    assert!(has_button(&h, YES), "the question is open");
    h.state_mut().mem.request_focus();
    h.run();
    assert!(!has_button(&h, YES), "a reopened dialog asks nothing");
    assert!(sign_outs(&h).is_empty());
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

/// Puts a sign-in step with a text and a secret field on the "ezviz" card.
fn start_sign_in(h: &mut Harness<'static, Hs>) {
    let field = |name: &str, label: &str, kind| LoginField {
        name: name.into(),
        label: label.into(),
        kind,
        image: None,
    };
    lock(&h.state().env.login_steps).insert(
        "ezviz".into(),
        LoginStep::UserInput {
            login_id: "login-1".into(),
            fields: vec![
                field("username", "Phone or email", FieldKind::Text),
                field("password", "Password", FieldKind::Secret),
            ],
            error: None,
        },
    );
    h.run();
}

/// Adds `d` to the cloud list and tells the name book its vendor name, as the app does.
fn list_cloud_device(h: &mut Harness<'static, Hs>, d: CloudDeviceView) {
    let hs = h.state_mut();
    hs.state.names.insert(
        d.id.clone(),
        crate::names::VendorInfo {
            name: Some(d.name.clone()),
            model: d.model.clone(),
            serial: d.serial.clone(),
        },
    );
    hs.cloud.devices.push(d);
}

fn cloud_device() -> CloudDeviceView {
    CloudDeviceView {
        bridge_id: "ezviz".into(),
        id: DeviceId::from("bridge:ezviz:cloud-one"),
        name: "Garage".into(),
        model: Some("C6N".into()),
        serial: None,
        online: true,
        ptz: false,
    }
}

#[test]
fn every_sign_in_field_is_named_for_a_screen_reader() {
    let mut h = open(1, &[], None);
    start_sign_in(&mut h);
    for label in ["Phone or email", "Password"] {
        let named = h
            .query_all_by_role_and_label(Role::TextInput, label)
            .count()
            + h.query_all_by_role_and_label(Role::PasswordInput, label)
                .count();
        assert_eq!(named, 1, "the field labelled {label:?} has that name");
    }
}

#[test]
fn submit_is_the_last_thing_on_the_card() {
    let mut h = open(1, &[], None);
    list_cloud_device(&mut h, cloud_device());
    start_sign_in(&mut h);
    let submit = h
        .get_by_role_and_label(Role::Button, i18n::t(i18n::Key::Submit))
        .rect();
    let camera = h.get_by_label("Garage").rect();
    assert!(
        submit.top() > camera.bottom(),
        "Submit ({submit:?}) sits below the cloud cameras ({camera:?})"
    );
}

#[test]
fn a_disabled_bridge_shows_where_its_log_is() {
    let h = open(1, &[], Some(BridgeState::Disabled));
    assert!(
        h.query_all_by_label_contains("bridge-ezviz.log").count() > 0,
        "the log file is named on screen, not only in a tooltip"
    );
}

#[test]
fn the_empty_state_offers_to_install_a_bridge() {
    let mut h = open(0, &[], None);
    assert!(h.query_by_label(i18n::t(i18n::Key::BridgesNone)).is_some());
    assert!(h.state().opened.is_empty());
    click_button(&mut h, i18n::t(i18n::Key::BridgesInstall));
    assert_eq!(
        h.state().opened,
        vec![crate::links::ProjectLink::Documentation.url().to_owned()],
        "the button opens the documentation"
    );
}

#[test]
fn a_camera_linked_to_a_lan_twin_says_what_that_means() {
    let mut h = open(1, &[], None);
    let linked = CloudDeviceView {
        serial: Some("SERIAL1234".into()),
        ..cloud_device()
    };
    list_cloud_device(&mut h, linked);
    h.state_mut().cloud.lan.push(LanCamera {
        id: DeviceId::from("lan-one"),
        name: "Porch".into(),
        serial: Some("SERIAL1234".into()),
    });
    h.run();
    assert!(
        h.query_by_label(i18n::cloud_matches_lan_tooltip())
            .is_some(),
        "the explanation is on screen, not only in a tooltip"
    );
}
