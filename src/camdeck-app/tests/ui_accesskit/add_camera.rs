//! AccessKit name, role and focus tests for the Add camera wizard (UX-63): each step names all
//! its interactive nodes, the method cards are radio buttons, the footer actions are buttons,
//! entering a step puts the focus in it, and Tab reaches the primary action. The wizard is
//! drawn through `add_camera::show`, the same body and footer the dialog window holds.

use camdeck_app::i18n::{self, Key};
use camdeck_app::state::{AppState, Msg};
use camdeck_app::ui::add_camera::{self, AddCameraState, AddMethod, AddStep};
use camdeck_config::model::{Config, Layout};
use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::common::{assert_every_interactive_node_is_named, count_role, focused, tab_to};
use super::{Env, install_app_look, setup_english_dark};

struct Hs {
    state: AppState,
    mem: AddCameraState,
    msgs: Vec<Msg>,
}

/// The wizard at `step`, drawn as the dialog draws it, after one settled frame.
fn open_wizard(env: &Env, step: AddStep, method: AddMethod) -> Harness<'_, Hs> {
    let mut mem = AddCameraState::default();
    mem.step = step;
    mem.method = method;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(640.0, 900.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            move |ui, hs: &mut Hs| {
                let dialogs = env.dialogs();
                let emitted = add_camera::show(ui, &hs.state, &dialogs, &mut hs.mem);
                hs.msgs.extend(emitted);
            },
            Hs {
                state: AppState::new(&env.data_dir, &Config::default(), Layout::default()),
                mem,
                msgs: Vec::new(),
            },
        );
    harness.run();
    harness
}

/// Fills the form with synthetic values that pass validation.
fn fill_valid_form(harness: &mut Harness<'_, Hs>) {
    let form = &mut harness.state_mut().mem.form;
    form.name = "Test camera".into();
    form.host = "192.0.2.10".into();
    form.preset = "generic".into();
    harness.run();
}

fn press(harness: &mut Harness<'_, Hs>, role: Role, name: &str) {
    harness.get_by_role_and_label(role, name).click();
    harness.run();
}

#[test]
fn every_step_of_the_wizard_names_all_its_interactive_nodes() {
    let _restore = setup_english_dark();
    let env = Env::new();
    for (screen, step, method) in [
        ("choose", AddStep::Choose, AddMethod::Scan),
        ("connect, scan", AddStep::Connect, AddMethod::Scan),
        ("connect, manual", AddStep::Connect, AddMethod::Manual),
    ] {
        let harness = open_wizard(&env, step, method);
        assert_every_interactive_node_is_named(&harness, screen);
    }
    let mut finish = open_wizard(&env, AddStep::Finish, AddMethod::Manual);
    fill_valid_form(&mut finish);
    assert_every_interactive_node_is_named(&finish, "finish");
}

#[test]
fn the_method_cards_are_radio_buttons_and_the_footer_actions_are_buttons() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let harness = open_wizard(&env, AddStep::Choose, AddMethod::Scan);

    for key in [
        Key::AddCamMethodScan,
        Key::AddCamMethodManual,
        Key::AddCamMethodBridge,
        Key::AddCamMethodImport,
    ] {
        assert!(
            harness
                .query_by_role_and_label(Role::RadioButton, i18n::t(key))
                .is_some(),
            "method card {key:?} must be a named radio button"
        );
    }
    for name in [i18n::t(Key::Cancel), i18n::t(Key::AddCamContinue)] {
        assert!(
            harness
                .query_by_role_and_label(Role::Button, name)
                .is_some(),
            "footer action {name:?} must be a named button"
        );
    }
}

#[test]
fn tab_reaches_continue_on_the_choose_step_and_enter_presses_it() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = open_wizard(&env, AddStep::Choose, AddMethod::Manual);

    let stops = tab_to(&mut harness, Role::Button, i18n::t(Key::AddCamContinue), 12);
    assert!(
        stops.is_ok(),
        "Tab must reach Continue on the Choose step, visited {stops:?}"
    );
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(harness.state().mem.step, AddStep::Connect);
}

#[test]
fn entering_the_connect_step_focuses_a_named_field_and_tab_reaches_continue() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = open_wizard(&env, AddStep::Choose, AddMethod::Scan);

    press(
        &mut harness,
        Role::RadioButton,
        i18n::t(Key::AddCamMethodManual),
    );
    press(&mut harness, Role::Button, i18n::t(Key::AddCamContinue));
    assert_eq!(harness.state().mem.step, AddStep::Connect);

    let fields = count_role(&harness, Role::TextInput);
    assert!(
        fields >= 2,
        "the manual form shows its name and address fields, found {fields}"
    );
    match focused(&harness) {
        Some((Role::TextInput, name)) => assert!(
            !name.trim().is_empty(),
            "the field that takes the focus must have a name"
        ),
        other => panic!("entering Connect must focus a text field, focus is {other:?}"),
    }
    for key in [Key::AddCamBack, Key::AddCamContinue] {
        assert!(
            harness
                .query_by_role_and_label(Role::Button, i18n::t(key))
                .is_some(),
            "{key:?} must be a named button on the Connect step"
        );
    }
    let stops = tab_to(&mut harness, Role::Button, i18n::t(Key::AddCamContinue), 40);
    assert!(
        stops.is_ok(),
        "Tab must reach Continue from the form fields, visited {stops:?}"
    );
}

#[test]
fn a_refused_continue_keeps_every_field_named() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = open_wizard(&env, AddStep::Connect, AddMethod::Manual);

    press(&mut harness, Role::Button, i18n::t(Key::AddCamContinue));
    assert_eq!(
        harness.state().mem.step,
        AddStep::Connect,
        "an empty form must not move on"
    );
    assert_every_interactive_node_is_named(&harness, "connect after a refusal");
}

#[test]
fn tab_reaches_add_camera_on_the_finish_step_and_enter_adds_it() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = open_wizard(&env, AddStep::Finish, AddMethod::Manual);
    fill_valid_form(&mut harness);

    for key in [Key::AddCamBack, Key::AddCamFinishAdd] {
        assert!(
            harness
                .query_by_role_and_label(Role::Button, i18n::t(key))
                .is_some(),
            "{key:?} must be a named button on the Finish step"
        );
    }
    let stops = tab_to(
        &mut harness,
        Role::Button,
        i18n::t(Key::AddCamFinishAdd),
        40,
    );
    assert!(
        stops.is_ok(),
        "Tab must reach Add camera on the Finish step, visited {stops:?}"
    );
    harness.key_press(egui::Key::Enter);
    harness.run();
    let msgs = &harness.state().msgs;
    assert!(
        msgs.iter().any(|m| matches!(m, Msg::AddCamera(..))),
        "Enter on Add camera must hand back the new camera"
    );
    assert!(msgs.iter().any(|m| matches!(m, Msg::CloseDialog)));
}
