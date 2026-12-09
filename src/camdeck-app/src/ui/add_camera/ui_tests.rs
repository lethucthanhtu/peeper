//! The Add camera dialog as a person meets it: widgets found by their accessible name and role,
//! clicked, and the messages and the secret store looked at afterwards.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use camdeck_bridge::host::LoginStep;
use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::ids::{CredentialRef, DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::{InMemorySecretStore, SecretError, SecretStore, SecretString};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{AddCameraState, AddMethod, AddStep, ScanState, TestState, begin_edit, show_body};
use crate::i18n::{self, Key};
use crate::state::{AppState, CameraView, Msg};
use crate::ui::bridges::StateLookup;
use crate::ui::{DialogContext, theme};

const FAKE: &str = "FAKE-CODE-123";

/// Everything one dialog needs, owned, so the harness can borrow it frame by frame.
struct Rig {
    app: AppState,
    mem: AddCameraState,
    msgs: Vec<Msg>,
    store: Arc<dyn SecretStore>,
    data_dir: DataDir,
    bridges_root: PathBuf,
    states: StateLookup,
    login_steps: Arc<Mutex<HashMap<String, LoginStep>>>,
    tokio: tokio::runtime::Runtime,
    _home: tempfile::TempDir,
}

fn cam(uuid: &str, needs_secret: bool) -> CameraView {
    CameraView {
        id: DeviceId::lan(uuid),
        name: format!("Cam {uuid}"),
        provider: ProviderId::lan(),
        preset: PresetKey::from("ezviz-h8c"),
        host: "192.0.2.10".into(),
        rtsp_port: 554,
        onvif_port: 80,
        username: Some("admin".into()),
        main_path: None,
        sub_path: None,
        needs_secret,
    }
}

fn open(cameras: Vec<CameraView>, mem: AddCameraState) -> Harness<'static, Rig> {
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let mut app = AppState::new(&data_dir, &Config::default(), Layout::default());
    app.cameras = cameras;
    let rig = Rig {
        app,
        mem,
        msgs: Vec::new(),
        store: Arc::new(InMemorySecretStore::new()),
        bridges_root: home.path().join("bridges"),
        data_dir,
        states: Arc::new(|_| None),
        login_steps: Arc::new(Mutex::new(HashMap::new())),
        tokio: tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime"),
        _home: home,
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(640.0, 900.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, rig: &mut Rig| {
                let dialogs = DialogContext {
                    data_dir: &rig.data_dir,
                    store: &rig.store,
                    discovery: None,
                    runtime_handle: rig.tokio.handle(),
                    bridges_root: &rig.bridges_root,
                    bridge_states: &rig.states,
                    login_steps: &rig.login_steps,
                };
                let body = show_body(ui, &rig.app, &dialogs, &mut rig.mem);
                rig.msgs.extend(body.msgs);
            },
            rig,
        );
    h.run();
    h
}

fn editing(cameras: Vec<CameraView>, which: &str) -> Harness<'static, Rig> {
    let mut mem = AddCameraState::default();
    let target = cameras
        .iter()
        .find(|c| c.id == DeviceId::lan(which))
        .expect("camera to edit");
    begin_edit(&mut mem, target);
    open(cameras, mem)
}

fn click(h: &mut Harness<'_, Rig>, role: egui::Role, label: &str) {
    h.get_by_role_and_label(role, label).click();
    h.run();
}

fn stored(h: &Harness<'_, Rig>, uuid: &str) -> Option<String> {
    use secrecy::ExposeSecret;
    match h.state().store.get(&CredentialRef::lan(uuid)) {
        Ok(s) => Some(s.expose_secret().to_owned()),
        Err(SecretError::NotFound) => None,
        Err(e) => panic!("{e}"),
    }
}

fn give(h: &Harness<'_, Rig>, uuid: &str, password: &str) {
    h.state()
        .store
        .set(&CredentialRef::lan(uuid), &SecretString::from(password))
        .expect("set");
}

fn retried(h: &Harness<'_, Rig>) -> Vec<String> {
    h.state()
        .msgs
        .iter()
        .filter_map(|m| match m {
            Msg::Retry(id) => Some(id.as_str().to_owned()),
            _ => None,
        })
        .collect()
}

fn on_connect_step(method: AddMethod) -> AddCameraState {
    AddCameraState {
        step: AddStep::Connect,
        method,
        ..AddCameraState::default()
    }
}

fn on_finish_step(preset: &str, test: TestState) -> AddCameraState {
    let mut mem = AddCameraState {
        step: AddStep::Finish,
        method: AddMethod::Manual,
        test: Arc::new(Mutex::new(test)),
        ..AddCameraState::default()
    };
    mem.form.host = "192.0.2.10".into();
    mem.form.preset = preset.into();
    mem
}

// --- delete ----------------------------------------------------------------------------

fn open_delete_question(h: &mut Harness<'_, Rig>) {
    h.get_by_label_contains(&i18n::add_cam_manage_existing(1))
        .click();
    h.run();
    click(h, egui::Role::Button, i18n::t(Key::Delete));
    h.run();
}

#[test]
fn delete_asks_first_with_cancel_focused_and_cancel_keeps_the_camera() {
    let mut h = open(vec![cam("a", false)], AddCameraState::default());
    open_delete_question(&mut h);
    let question = i18n::add_cam_delete_ask("Cam a");
    h.get_by_label(&question);
    assert!(
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::Cancel))
            .accesskit_node()
            .is_focused(),
        "Enter must be the safe answer"
    );
    click(&mut h, egui::Role::Button, i18n::t(Key::Cancel));
    assert!(h.query_by_label(&question).is_none(), "the question closes");
    assert!(h.state().msgs.is_empty(), "nothing was deleted");
}

#[test]
fn delete_is_sent_only_after_the_confirm_button() {
    let mut h = open(vec![cam("a", false)], AddCameraState::default());
    open_delete_question(&mut h);
    assert!(h.state().msgs.is_empty(), "the first click only asks");
    click(&mut h, egui::Role::Button, i18n::t(Key::AddCamDeleteYes));
    assert!(matches!(
        h.state().msgs.as_slice(),
        [Msg::RemoveCamera(id)] if *id == DeviceId::lan("a")
    ));
}

// --- clear password --------------------------------------------------------------------

fn open_password_section(h: &mut Harness<'_, Rig>) {
    h.get_by_label(i18n::t(Key::AddCamPasswordSection)).click();
    h.run();
}

#[test]
fn clear_password_keeps_the_secret_until_it_is_confirmed() {
    let mut h = editing(vec![cam("a", false)], "a");
    give(&h, "a", FAKE);
    open_password_section(&mut h);
    click(
        &mut h,
        egui::Role::Button,
        i18n::t(Key::AddCamClearPassword),
    );
    h.run();
    h.get_by_label(i18n::t(Key::AddCamClearAsk));
    assert_eq!(
        stored(&h, "a").as_deref(),
        Some(FAKE),
        "asking deletes nothing"
    );

    click(&mut h, egui::Role::Button, i18n::t(Key::Cancel));
    assert_eq!(stored(&h, "a").as_deref(), Some(FAKE), "cancel keeps it");
    assert!(h.query_by_label(i18n::t(Key::AddCamClearAsk)).is_none());

    click(
        &mut h,
        egui::Role::Button,
        i18n::t(Key::AddCamClearPassword),
    );
    // The opening button is gone while the question is open, so this is the confirm button.
    click(
        &mut h,
        egui::Role::Button,
        i18n::t(Key::AddCamClearPassword),
    );
    assert_eq!(stored(&h, "a"), None, "confirmed: the secret is gone");
    assert_eq!(
        retried(&h),
        ["lan:a"],
        "the camera tries again and asks for a password"
    );
    let said = h.state().mem.status.as_ref().map(|s| s.text.as_str());
    assert_eq!(said, Some(i18n::t(Key::AddCamPasswordCleared)));
}

#[test]
fn clear_password_question_puts_focus_on_cancel() {
    let mut h = editing(vec![cam("a", false)], "a");
    open_password_section(&mut h);
    click(
        &mut h,
        egui::Role::Button,
        i18n::t(Key::AddCamClearPassword),
    );
    h.run();
    assert!(
        h.get_by_role_and_label(egui::Role::Button, i18n::t(Key::Cancel))
            .accesskit_node()
            .is_focused()
    );
}

// --- use this password for all ---------------------------------------------------------

#[test]
fn the_checkbox_counts_the_other_cameras_that_wait_for_a_password() {
    let h = editing(
        vec![
            cam("a", true),
            cam("b", true),
            cam("c", false),
            cam("d", true),
        ],
        "a",
    );
    let mut h = h;
    open_password_section(&mut h);
    h.get_by_label(&i18n::add_cam_use_for_all(2));
}

#[test]
fn no_checkbox_when_no_other_camera_waits() {
    let mut h = editing(vec![cam("a", true), cam("c", false)], "a");
    open_password_section(&mut h);
    assert!(
        h.query_by_label_contains(&i18n::add_cam_use_for_all(0))
            .is_none()
    );
}

#[test]
fn save_with_the_checkbox_stores_the_password_for_the_waiting_cameras_too() {
    let mut h = editing(vec![cam("a", true), cam("b", true), cam("c", false)], "a");
    open_password_section(&mut h);
    h.state_mut().mem.new_secret = "fake-pass-9".into();
    h.run();
    h.get_by_label(&i18n::add_cam_use_for_all(1)).click();
    h.run();
    click(&mut h, egui::Role::Button, i18n::t(Key::Save));
    assert_eq!(stored(&h, "a").as_deref(), Some("fake-pass-9"));
    assert_eq!(stored(&h, "b").as_deref(), Some("fake-pass-9"));
    assert_eq!(
        stored(&h, "c"),
        None,
        "a camera that has its own is left alone"
    );
    let mut who = retried(&h);
    who.sort();
    assert_eq!(who, ["lan:a", "lan:b"]);
    assert!(h.state().mem.new_secret.is_empty());
}

#[test]
fn save_without_the_checkbox_touches_only_this_camera() {
    let mut h = editing(vec![cam("a", true), cam("b", true)], "a");
    open_password_section(&mut h);
    h.state_mut().mem.new_secret = "fake-pass-8".into();
    h.run();
    click(&mut h, egui::Role::Button, i18n::t(Key::Save));
    assert_eq!(stored(&h, "a").as_deref(), Some("fake-pass-8"));
    assert_eq!(stored(&h, "b"), None);
    assert_eq!(retried(&h), ["lan:a"]);
}

// --- test result -----------------------------------------------------------------------

#[test]
fn a_failed_test_says_so_in_words_and_the_finish_banner_agrees() {
    let h = open(
        vec![],
        on_finish_step("generic", TestState::Done(Err("timed out".into()))),
    );
    h.get_by_label(i18n::t(Key::AddCamTestFailedTitle));
    h.get_by_label(i18n::t(Key::AddCamTestFailedHint));
    h.get_by_label(&i18n::add_cam_test_failed("timed out"));
    assert!(
        h.query_by_label(i18n::t(Key::AddCamConnectedTitle))
            .is_none(),
        "a failed test is never called connected"
    );
}

#[test]
fn a_passed_test_says_connected_and_a_missing_test_says_ready() {
    let h = open(
        vec![],
        on_finish_step("generic", TestState::Done(Ok("H.264 1080p".into()))),
    );
    h.get_by_label(i18n::t(Key::AddCamConnectedTitle));
    assert!(
        h.query_by_label(i18n::t(Key::AddCamTestFailedTitle))
            .is_none()
    );

    let h = open(vec![], on_finish_step("generic", TestState::Idle));
    h.get_by_label(i18n::t(Key::AddCamReadyTitle));
    assert!(
        h.query_by_label(i18n::t(Key::AddCamConnectedTitle))
            .is_none()
    );
}

#[test]
fn the_result_next_to_the_test_button_has_words() {
    let h = editing(vec![cam("a", false)], "a");
    *h.state().mem.test.lock().expect("lock") = TestState::Done(Err("refused".into()));
    let mut h = h;
    h.run();
    h.get_by_label(&i18n::add_cam_test_failed("refused"));
    *h.state().mem.test.lock().expect("lock") = TestState::Done(Ok("H.265".into()));
    h.run();
    h.get_by_label(&i18n::add_cam_test_ok("H.265"));
}

// --- inline validation -----------------------------------------------------------------

#[test]
fn a_bad_address_is_named_under_the_field_while_typing() {
    let mut mem = on_connect_step(AddMethod::Manual);
    mem.form.host = "192.168.1".into();
    let h = open(vec![], mem);
    h.get_by_label_contains(i18n::t(Key::AddCamErrBadHost));
}

#[test]
fn a_bad_port_is_named_even_when_advanced_is_collapsed() {
    let mut mem = on_connect_step(AddMethod::Manual);
    mem.form.host = "192.0.2.10".into();
    mem.form.rtsp_port = "70000".into();
    let h = open(vec![], mem);
    h.get_by_label_contains(i18n::t(Key::AddCamErrBadPort));
}

#[test]
fn an_empty_address_stays_quiet_until_continue_was_refused() {
    let h = open(vec![], on_connect_step(AddMethod::Manual));
    assert!(
        h.query_by_label_contains(i18n::t(Key::AddCamErrMissingHost))
            .is_none()
    );
    let mut mem = on_connect_step(AddMethod::Manual);
    mem.asked = true;
    let h = open(vec![], mem);
    h.get_by_label_contains(i18n::t(Key::AddCamErrMissingHost));
}

#[test]
fn a_good_form_shows_no_complaint() {
    let mut mem = on_connect_step(AddMethod::Manual);
    mem.form.host = "192.0.2.10".into();
    mem.asked = true;
    let h = open(vec![], mem);
    for key in [
        Key::AddCamErrBadHost,
        Key::AddCamErrBadPort,
        Key::AddCamErrMissingHost,
    ] {
        assert!(h.query_by_label_contains(i18n::t(key)).is_none());
    }
}

// --- brand names and scan tips ---------------------------------------------------------

#[test]
fn finish_shows_the_brand_by_name_not_by_key() {
    let h = open(vec![], on_finish_step("ezviz-h8c", TestState::Idle));
    h.get_by_label(i18n::t(Key::AddCamBrandEzviz));
    assert!(h.query_by_label("ezviz-h8c").is_none());
    let h = open(vec![], on_finish_step("dahua-imou", TestState::Idle));
    h.get_by_label(i18n::t(Key::AddCamBrandImou));
}

#[test]
fn an_empty_scan_lists_what_to_check() {
    let mem = on_connect_step(AddMethod::Scan);
    *mem.scan.lock().expect("lock") = ScanState::Done(Ok(Vec::new()));
    let h = open(vec![], mem);
    h.get_by_label(i18n::t(Key::AddCamScanTipsHeading));
    for tip in super::hints::SCAN_TIPS {
        h.get_by_label_contains(i18n::t(tip));
    }
}

#[test]
fn a_failed_scan_lists_what_to_check_too() {
    let mem = on_connect_step(AddMethod::Scan);
    *mem.scan.lock().expect("lock") = ScanState::Done(Err("no adapter".into()));
    let h = open(vec![], mem);
    h.get_by_label(i18n::t(Key::AddCamScanTipsHeading));
}

#[test]
fn a_scan_that_found_cameras_shows_no_tips() {
    let mem = on_connect_step(AddMethod::Scan);
    let h = open(vec![], mem);
    assert!(
        h.query_by_label(i18n::t(Key::AddCamScanTipsHeading))
            .is_none()
    );
}
