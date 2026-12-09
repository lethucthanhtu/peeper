//! AccessKit name, role and focus tests for the full-screen camera view in the whole window
//! (UX-63): the exit button is drawn on entry, is a named button inside the window, Tab
//! reaches it, and pressing it asks to leave full screen. The overlay's own timing and layout
//! are covered by the unit tests in `ui/fullscreen/exit_overlay.rs`.

use camdeck_app::i18n::{self, Key};
use camdeck_app::state::Msg;
use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::common::{assert_every_interactive_node_is_named, tab_to};
use super::{Env, WindowHs, one_up_state, setup_english_dark, still, update, whole_window};

/// The window with camera slot 0 in full screen, after one settled frame.
fn fullscreen_window(env: &Env) -> Harness<'_, WindowHs> {
    let (mut state, _) = one_up_state(env.data_dir.root());
    state.settings.system_title_bar = true;
    let _ = update(&mut state, Msg::ToggleFullscreen(0));
    assert_eq!(state.fullscreen, Some(0), "the camera is in full screen");
    let mut harness = whole_window(env, still(state));
    harness.run();
    harness
}

#[test]
fn the_exit_button_is_a_named_button_inside_the_window() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let harness = fullscreen_window(&env);

    let exit = harness.get_by_role_and_label(Role::Button, i18n::t(Key::FsExit));
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    assert!(
        window.contains_rect(exit.rect()),
        "the exit button {:?} must lie inside the window {window:?}",
        exit.rect()
    );
    assert!(exit.rect().width() > 0.0 && exit.rect().height() > 0.0);
}

#[test]
fn every_interactive_node_of_the_full_screen_view_is_named() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let harness = fullscreen_window(&env);
    assert_every_interactive_node_is_named(&harness, "full screen");
}

#[test]
fn tab_reaches_the_exit_button_and_enter_asks_to_leave_full_screen() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = fullscreen_window(&env);

    let stops = tab_to(&mut harness, Role::Button, i18n::t(Key::FsExit), 20);
    assert!(
        stops.is_ok(),
        "Tab must reach the exit button, visited {stops:?}"
    );
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::ToggleFullscreen(0))),
        "Enter on the exit button must ask to leave full screen"
    );
}

#[test]
fn clicking_the_exit_button_asks_to_leave_full_screen() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = fullscreen_window(&env);

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::FsExit))
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .msgs
            .iter()
            .any(|m| matches!(m, Msg::ToggleFullscreen(0))),
        "a click on the exit button must ask to leave full screen"
    );
}
