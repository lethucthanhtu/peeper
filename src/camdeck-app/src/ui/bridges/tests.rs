//! Tests for the bridges dialog.

use std::io::Cursor;
use std::time::Duration;

use camdeck_bridge::host::LoginField;
use secrecy::ExposeSecret;

use super::*;

fn field(name: &str, label: &str, kind: FieldKind) -> LoginField {
    LoginField {
        name: name.into(),
        label: label.into(),
        kind,
        image: None,
    }
}

#[test]
fn an_account_offers_only_the_actions_that_apply() {
    use AccountOp::{Connect, Disconnect, Logout};
    let up = Some(BridgeState::Running);
    assert_eq!(account_link(up, true), AccountLink::Connected);
    assert_eq!(account_link(up, false), AccountLink::NotConnected);
    for down in [
        None,
        Some(BridgeState::Starting),
        Some(BridgeState::Crashed),
        Some(BridgeState::Incompatible),
        Some(BridgeState::Disabled),
        Some(BridgeState::Backoff(Duration::from_secs(4))),
    ] {
        // Cameras listed earlier do not make a dead bridge connected.
        assert_eq!(account_link(down, true), AccountLink::BridgeDown);
    }
    assert_eq!(
        account_actions(AccountLink::Connected),
        [Disconnect, Logout]
    );
    assert_eq!(
        account_actions(AccountLink::NotConnected),
        [Connect, Logout]
    );
    assert_eq!(account_actions(AccountLink::BridgeDown), [Logout]);
    for link in [
        AccountLink::Connected,
        AccountLink::NotConnected,
        AccountLink::BridgeDown,
    ] {
        let ops = account_actions(link);
        assert_eq!(ops.last(), Some(&Logout), "sign out is always last");
        assert!(
            !(ops.contains(&Connect) && ops.contains(&Disconnect)),
            "never both Connect and Disconnect"
        );
    }
}

#[test]
fn sign_in_label_names_the_only_bridge_with_accounts() {
    let row = |id: &str, name: &str, login| Row {
        id: id.into(),
        name: name.into(),
        version: "1.0".into(),
        login,
    };
    crate::i18n::set_lang(crate::i18n::Lang::Vi);
    let one = [
        row("a", "Alpha", LoginKind::CaptchaSms),
        row("n", "Nolog", LoginKind::None),
    ];
    assert_eq!(sign_in_label(&one), "Đăng nhập Alpha");
    let two = [
        row("a", "Alpha", LoginKind::CaptchaSms),
        row("b", "Beta", LoginKind::Password),
    ];
    assert_eq!(sign_in_label(&two), "Đăng nhập tài khoản đám mây");
    assert_eq!(sign_in_label(&[]), "Đăng nhập tài khoản đám mây");
}

#[test]
fn login_form_fields_from_step() {
    let step = LoginStep::UserInput {
        login_id: "l1".into(),
        fields: vec![
            field("username", "Tên đăng nhập", FieldKind::Text),
            field("password", "Mật khẩu", FieldKind::Secret),
        ],
        error: Some("Sai mật khẩu".into()),
    };
    let (fields, error) = login_form_fields(&step).unwrap();
    assert_eq!(
        fields,
        vec![
            LoginFormField {
                name: "username".into(),
                label: "Tên đăng nhập".into(),
                secret: false,
                image: None
            },
            LoginFormField {
                name: "password".into(),
                label: "Mật khẩu".into(),
                secret: true,
                image: None
            },
        ]
    );
    assert_eq!(error.as_deref(), Some("Sai mật khẩu"));

    let done = LoginStep::Complete {
        login_id: "l1".into(),
        account_id: "a1".into(),
        display_name: None,
        credentials: BTreeMap::new(),
    };
    assert_eq!(login_form_fields(&done), None);

    let mut buffers = HashMap::from([
        ("username".to_owned(), "someone".to_owned()),
        ("password".to_owned(), "FAKE-TOKEN".to_owned()),
    ]);
    let values = take_login_values(&fields, &mut buffers);
    assert_eq!(values["username"].expose_secret(), "someone");
    assert_eq!(values["password"].expose_secret(), "FAKE-TOKEN");
    assert!(buffers.values().all(String::is_empty));
}

#[test]
fn take_login_values_fills_missing_buffers_with_empty() {
    let fields = vec![LoginFormField {
        name: "code".into(),
        label: "Mã".into(),
        secret: true,
        image: None,
    }];
    let values = take_login_values(&fields, &mut HashMap::new());
    assert_eq!(values["code"].expose_secret(), "");
}

#[test]
fn log_path_only_when_disabled() {
    let logs = Path::new("logs");
    assert_eq!(
        log_path_if_disabled(logs, "demo", Some(BridgeState::Disabled)),
        Some(logs.join("bridge-demo.log"))
    );
    for s in [None, Some(BridgeState::Running), Some(BridgeState::Crashed)] {
        assert_eq!(log_path_if_disabled(logs, "demo", s), None);
    }
}

fn lan(name: &str, serial: Option<&str>) -> LanCamera {
    LanCamera {
        id: DeviceId::lan(name),
        name: name.into(),
        serial: serial.map(Into::into),
    }
}

#[test]
fn cloud_device_matching_lan_is_not_addable() {
    let cams = [lan("Sân sau", Some("ABC123")), lan("Cổng", None)];
    assert_eq!(
        cloud_row_state(Some(" abc123 "), false, &cams),
        CloudRowState::MatchesLan(DeviceId::lan("Sân sau"))
    );
    // The LAN match wins even when the cloud device already has a tile.
    assert_eq!(
        cloud_row_state(Some("ABC123"), true, &cams),
        CloudRowState::MatchesLan(DeviceId::lan("Sân sau"))
    );
    assert_eq!(
        cloud_row_state(Some("OTHER"), false, &cams),
        CloudRowState::Addable
    );
    assert_eq!(cloud_row_state(None, false, &cams), CloudRowState::Addable);
    assert_eq!(
        cloud_row_state(Some("OTHER"), true, &cams),
        CloudRowState::InGrid
    );
    assert_eq!(
        cloud_row_state(Some("ABC123"), false, &[]),
        CloudRowState::Addable
    );
}

#[test]
fn added_cloud_camera_uses_the_bridge_provider_and_vendor_id() {
    let d = CloudDeviceView {
        bridge_id: "ezviz".into(),
        id: DeviceId::bridge("ezviz", "FAKE-DEV-1"),
        name: "Phòng khách".into(),
        model: None,
        serial: None,
        online: true,
        ptz: true,
    };
    let c = cloud_camera(&d);
    assert_eq!(c.id.as_str(), "bridge:ezviz:FAKE-DEV-1");
    assert_eq!(c.provider.as_str(), "bridge:ezviz");
    assert_eq!(c.name, "Phòng khách");
}

#[test]
fn state_labels_come_from_the_catalogue() {
    use i18n::Key;
    assert_eq!(state_label(None), i18n::t(Key::BridgeStateNotRunning));
    assert_eq!(
        state_label(Some(BridgeState::Running)),
        i18n::t(Key::BridgeStateRunning)
    );
    assert_eq!(
        state_label(Some(BridgeState::Backoff(Duration::from_secs(8)))),
        i18n::bridge_backoff(8)
    );
    assert!(i18n::bridge_backoff(8).contains('8'));
    assert_eq!(
        state_label(Some(BridgeState::Disabled)),
        i18n::t(Key::BridgeStateDisabled)
    );
}

#[test]
fn bridges_state_redacts_and_clears_login_buffers() {
    let mut st = BridgesState::default();
    st.buffers
        .entry("ezviz".into())
        .or_default()
        .insert("password".into(), "FAKE-LOGIN-SECRET".into());
    st.focused_login.insert("ezviz".into(), "login-1".into());
    assert!(!format!("{st:?}").contains("FAKE-LOGIN-SECRET"));

    st.clear_buffers();
    assert!(st.buffers.is_empty());
    assert!(st.focused_login.is_empty());
}

/// Opens the dialog with `focus` as the sidebar's target and presses Space on whatever got
/// the focus; returns what the dialog sent.
fn space_on_the_focused_card(focus: Option<&str>) -> Vec<Msg> {
    use std::sync::Mutex;

    use camdeck_config::model::{Config, Layout as GridLayout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};

    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
    state.dialogs.bridge_focus = focus.map(str::to_owned);
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let dialogs_ctx = DialogContext {
        data_dir: &data_dir,
        store: &store,
        discovery: None,
        runtime_handle: tokio.handle(),
        bridges_root: &bridges_root,
        bridge_states: &states,
        login_steps: &login_steps,
    };
    let cloud = CloudSnapshot::default();
    let row = |id: &str, name: &str| Row {
        id: id.into(),
        name: name.into(),
        version: "1.0".into(),
        login: LoginKind::CaptchaSms,
    };
    let mut mem = BridgesState {
        rows: Some(vec![row("ezviz", "EZVIZ"), row("imou", "Imou")]),
        ..BridgesState::default()
    };
    mem.request_focus();

    let ctx = egui::Context::default();
    theme::install(&ctx);
    for _ in 0..3 {
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
        });
    }
    let mut sent = Vec::new();
    for pressed in [true, false] {
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Space,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        theme::run_headless(&ctx, input, |ui| {
            sent.extend(show(ui, &state, &dialogs_ctx, &cloud, &mut mem));
        });
    }
    sent
}

#[test]
fn a_sidebar_bridge_focuses_the_switch_of_its_own_card() {
    let enabled = |sent: &[Msg]| {
        sent.iter()
            .find_map(|m| match m {
                Msg::BridgeEnable(id, true) => Some(id.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no switch toggled: {sent:?}"))
    };
    assert_eq!(enabled(&space_on_the_focused_card(Some("imou"))), "imou");
    // No target, or one that is not installed: the first card.
    assert_eq!(enabled(&space_on_the_focused_card(None)), "ezviz");
    assert_eq!(enabled(&space_on_the_focused_card(Some("gone"))), "ezviz");
}

#[test]
fn login_form_focuses_first_field_when_user_input_appears() {
    use std::sync::Mutex;

    use camdeck_config::model::{Config, Layout as GridLayout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};

    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let dialogs_ctx = DialogContext {
        data_dir: &data_dir,
        store: &store,
        discovery: None,
        runtime_handle: tokio.handle(),
        bridges_root: &bridges_root,
        bridge_states: &states,
        login_steps: &login_steps,
    };
    let cloud = CloudSnapshot::default();
    let mut mem = BridgesState {
        rows: Some(vec![Row {
            id: "ezviz".into(),
            name: "EZVIZ".into(),
            version: "1.0".into(),
            login: LoginKind::CaptchaSms,
        }]),
        ..BridgesState::default()
    };

    let ctx = egui::Context::default();
    theme::install(&ctx);

    // Frame 1: no login step yet, nothing focused.
    let mut focused_before = true;
    theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
        let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
        assert!(msgs.is_empty());
        focused_before = ui.memory(|m| m.focused().is_some());
    });
    assert!(!focused_before);

    // LoginStep::UserInput appears for ezviz.
    lock(&login_steps).insert(
        "ezviz".into(),
        LoginStep::UserInput {
            login_id: "login-1".into(),
            fields: vec![
                field("username", "Tên đăng nhập", FieldKind::Text),
                field("password", "Mật khẩu", FieldKind::Secret),
            ],
            error: None,
        },
    );

    // Frame 2: login form requests focus on its first field.
    theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
        let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
        assert!(msgs.is_empty());
    });

    // Frame 3: focus takes effect on the first field; typing goes into "username".
    let type_input = egui::RawInput {
        events: vec![egui::Event::Text("alice".into())],
        ..egui::RawInput::default()
    };
    let mut focused_after = false;
    theme::run_headless(&ctx, type_input, |ui| {
        let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
        assert!(msgs.is_empty());
        focused_after = ui.memory(|m| m.focused().is_some());
    });
    assert!(
        focused_after,
        "first login field should hold focus on the next frame"
    );
    assert_eq!(
        mem.buffers["ezviz"]["username"], "alice",
        "typed text should land in the first login field"
    );
    assert!(
        mem.buffers["ezviz"]["password"].is_empty(),
        "second login field should remain untouched"
    );
}

#[test]
fn login_form_enter_submits_and_clears_buffers() {
    use std::sync::Mutex;

    use camdeck_config::model::{Config, Layout as GridLayout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};

    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::from([(
        "ezviz".to_owned(),
        LoginStep::UserInput {
            login_id: "login-1".into(),
            fields: vec![
                field("username", "Tên đăng nhập", FieldKind::Text),
                field("password", "Mật khẩu", FieldKind::Secret),
            ],
            error: None,
        },
    )])));
    let bridges_root = home.path().join("bridges");
    let dialogs_ctx = DialogContext {
        data_dir: &data_dir,
        store: &store,
        discovery: None,
        runtime_handle: tokio.handle(),
        bridges_root: &bridges_root,
        bridge_states: &states,
        login_steps: &login_steps,
    };
    let cloud = CloudSnapshot::default();
    let mut mem = BridgesState {
        rows: Some(vec![Row {
            id: "ezviz".into(),
            name: "EZVIZ".into(),
            version: "1.0".into(),
            login: LoginKind::CaptchaSms,
        }]),
        buffers: HashMap::from([(
            "ezviz".to_owned(),
            HashMap::from([
                ("username".to_owned(), "fake-user".to_owned()),
                ("password".to_owned(), "FAKE-PASS".to_owned()),
            ]),
        )]),
        ..BridgesState::default()
    };

    let ctx = egui::Context::default();
    theme::install(&ctx);

    // Frame 1: login form requests focus on the first field.
    theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
        let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
        assert!(msgs.is_empty());
    });
    // Frame 2: focus lands on the first field.
    theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
        let msgs = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
        assert!(msgs.is_empty());
    });

    // Frame 3: pressing Enter submits Msg::BridgeLoginSubmit and empties the buffers.
    let enter_input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..egui::RawInput::default()
    };
    let mut sent = Vec::new();
    theme::run_headless(&ctx, enter_input, |ui| {
        sent = show(ui, &state, &dialogs_ctx, &cloud, &mut mem);
    });
    assert_eq!(sent.len(), 1);
    match &sent[0] {
        Msg::BridgeLoginSubmit(id, values) => {
            assert_eq!(id, "ezviz");
            assert_eq!(values["username"].expose_secret(), "fake-user");
            assert_eq!(values["password"].expose_secret(), "FAKE-PASS");
        }
        other => panic!("expected BridgeLoginSubmit, got {other:?}"),
    }
    assert!(
        mem.buffers["ezviz"].values().all(String::is_empty),
        "buffers must be emptied after submit"
    );
    assert!(lock(&login_steps).get("ezviz").is_none());
    assert!(!mem.focused_login.contains_key("ezviz"));
}

fn png_base64(width: u32, height: u32) -> String {
    let mut png = Vec::new();
    image::RgbaImage::new(width, height)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    B64.encode(png)
}

fn captcha_step(image: Option<LoginImage>) -> LoginStep {
    LoginStep::UserInput {
        login_id: "l1".into(),
        fields: vec![LoginField {
            image,
            ..field("imageCode", "Nhập mã trong ảnh", FieldKind::Captcha)
        }],
        error: None,
    }
}

#[test]
fn captcha_field_is_plain_text_with_its_picture() {
    let picture = LoginImage {
        mime: "image/png".into(),
        data: png_base64(4, 2),
    };
    let (fields, _) = login_form_fields(&captcha_step(Some(picture.clone()))).unwrap();
    assert!(!fields[0].secret);
    assert_eq!(fields[0].image, Some(picture));

    let (plain, _) = login_form_fields(&LoginStep::UserInput {
        login_id: "l1".into(),
        fields: vec![LoginField {
            image: Some(LoginImage {
                mime: "image/png".into(),
                data: png_base64(1, 1),
            }),
            ..field("smsCode", "Mã", FieldKind::Secret)
        }],
        error: None,
    })
    .unwrap();
    assert_eq!(plain[0].image, None);
}

#[test]
fn refresh_sends_an_empty_captcha_answer() {
    let (fields, _) = login_form_fields(&captcha_step(Some(LoginImage {
        mime: "image/png".into(),
        data: png_base64(4, 2),
    })))
    .unwrap();
    let mut buffers = HashMap::from([("imageCode".to_owned(), "7K4P".to_owned())]);
    let values = take_refresh_values(&fields, &mut buffers);
    assert_eq!(values["imageCode"].expose_secret(), "");
    assert!(buffers.values().all(String::is_empty));
}

#[test]
fn decode_login_image_accepts_small_png_only() {
    let decoded = decode_login_image(&LoginImage {
        mime: "image/png".into(),
        data: png_base64(4, 2),
    })
    .unwrap();
    assert_eq!(decoded.size, [4, 2]);

    for bad in [
        LoginImage {
            mime: "image/gif".into(),
            data: png_base64(4, 2),
        },
        LoginImage {
            mime: "image/png".into(),
            data: "not base64!".into(),
        },
        LoginImage {
            mime: "image/jpeg".into(),
            data: png_base64(4, 2),
        },
        LoginImage {
            mime: "image/png".into(),
            data: png_base64(CAPTCHA_MAX_SIDE + 1, 1),
        },
    ] {
        assert!(decode_login_image(&bad).is_none(), "{bad:?}");
    }
}

#[test]
fn captcha_texture_is_reused_until_the_login_or_a_submit_changes_it() {
    let ctx = egui::Context::default();
    let mut cache = HashMap::new();
    let first = LoginImage {
        mime: "image/png".into(),
        data: png_base64(4, 2),
    };
    let a = captcha_texture(&ctx, &mut cache, "ezviz", "l1", &first).unwrap();
    let b = captcha_texture(&ctx, &mut cache, "ezviz", "l1", &first).unwrap();
    assert_eq!(a.id(), b.id());

    let second = LoginImage {
        mime: "image/png".into(),
        data: png_base64(5, 2),
    };
    let c = captcha_texture(&ctx, &mut cache, "ezviz", "l2", &second).unwrap();
    assert_ne!(a.id(), c.id());
    assert_eq!(c.size(), [5, 2]);

    // A submit drops the entry, so the next picture of the same login is decoded.
    cache.remove("ezviz");
    let d = captcha_texture(&ctx, &mut cache, "ezviz", "l2", &first).unwrap();
    assert_eq!(d.size(), [4, 2]);
}

#[test]
fn cancelling_a_captcha_login_drops_its_picture() {
    let ctx = egui::Context::default();
    let mut mem = BridgesState::default();
    let image = LoginImage {
        mime: "image/png".into(),
        data: png_base64(4, 2),
    };
    mem.focused_login.insert("ezviz".into(), "l1".into());
    assert!(captcha_texture(&ctx, &mut mem.captcha, "ezviz", "l1", &image).is_some());
    mem.forget_login("ezviz");
    assert!(mem.captcha.is_empty());
    assert!(mem.focused_login.is_empty());
}

#[test]
fn bridge_tone_reads_the_supervisor_state() {
    assert_eq!(bridge_tone(Some(BridgeState::Running)), StatusTone::Good);
    for s in [
        BridgeState::Starting,
        BridgeState::Backoff(Duration::from_secs(5)),
    ] {
        assert_eq!(bridge_tone(Some(s)), StatusTone::Warn);
    }
    for s in [BridgeState::Crashed, BridgeState::Incompatible] {
        assert_eq!(bridge_tone(Some(s)), StatusTone::Bad);
    }
    assert_eq!(bridge_tone(Some(BridgeState::Disabled)), StatusTone::Idle);
    assert_eq!(bridge_tone(None), StatusTone::Idle);
}

/// Puts the process-wide language back when the test ends, also when an assertion panics.
struct RestoreLang(i18n::Lang);

impl Drop for RestoreLang {
    fn drop(&mut self) {
        i18n::set_lang(self.0);
    }
}

#[test]
fn the_dialog_renders_in_both_languages_and_widths_for_every_state() {
    use std::sync::Mutex;

    use camdeck_config::model::{AccountMeta, BridgeConfig, Config, Layout as GridLayout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};

    let _restore = RestoreLang(i18n::current());
    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
    state.settings.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts: vec![AccountMeta {
                account_id: "account-one".into(),
                display_name: Some("A fairly long account display name".into()),
                credential_refs: Vec::new(),
            }],
        },
    );
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    lock(&login_steps).insert(
        "ezviz".to_owned(),
        LoginStep::UserInput {
            login_id: "login-1".into(),
            fields: vec![
                field("username", "Tên đăng nhập", FieldKind::Text),
                field("password", "Mật khẩu", FieldKind::Secret),
            ],
            error: Some("A reasonably long error message from the bridge".into()),
        },
    );
    let bridges_root = home.path().join("bridges");
    let device = |n: u8, online: bool, ptz: bool, serial: &str| CloudDeviceView {
        bridge_id: "ezviz".into(),
        id: DeviceId::new(format!("bridge:ezviz:FAKEDEV{n}")),
        name: format!("Cloud camera {n}"),
        model: Some("CS-FAKE".into()),
        serial: Some(serial.into()),
        online,
        ptz,
    };
    let cloud = CloudSnapshot {
        devices: vec![
            device(1, true, true, "FAKESN0001"),
            device(2, false, false, "FAKESN0002"),
            device(3, true, false, "FAKESN0003"),
        ],
        lan: vec![lan("Gate", Some("FAKESN0003"))],
    };
    let ctx = egui::Context::default();
    theme::install(&ctx);

    for lang in [i18n::Lang::En, i18n::Lang::Vi] {
        i18n::set_lang(lang);
        for (w, h) in [(380.0_f32, 700.0_f32), (540.0, 700.0)] {
            for bridge_state in [
                None,
                Some(BridgeState::Running),
                Some(BridgeState::Backoff(Duration::from_secs(30))),
                Some(BridgeState::Crashed),
                Some(BridgeState::Disabled),
            ] {
                let states: StateLookup = Arc::new(move |_| bridge_state);
                let dialogs_ctx = DialogContext {
                    data_dir: &data_dir,
                    store: &store,
                    discovery: None,
                    runtime_handle: tokio.handle(),
                    bridges_root: &bridges_root,
                    bridge_states: &states,
                    login_steps: &login_steps,
                };
                let mut mem = BridgesState {
                    rows: Some(vec![Row {
                        id: "ezviz".into(),
                        name: "EZVIZ".into(),
                        version: "1.0".into(),
                        login: LoginKind::CaptchaSms,
                    }]),
                    ..BridgesState::default()
                };
                let mut used = 0.0_f32;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w + 40.0, h + 40.0),
                    )),
                    ..Default::default()
                };
                let mut msgs = Vec::new();
                theme::run_headless(&ctx, input, |ui| {
                    let body = ui.scope(|ui| {
                        ui.set_max_size(egui::vec2(w, h));
                        show_body(ui, &state, &dialogs_ctx, &cloud, &mut mem)
                    });
                    used = body.response.rect.width();
                    msgs = body.inner;
                });
                assert!(
                    used <= w + 0.5,
                    "{lang:?} {w} {bridge_state:?}: body is {used} px wide"
                );
                assert!(msgs.is_empty(), "drawing alone sends nothing");
            }
        }
    }
}
