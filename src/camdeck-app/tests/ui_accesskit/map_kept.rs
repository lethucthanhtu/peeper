//! Map screen behaviour that outlived the area sketch (ADR-0078 S1): the Settings "Open map"
//! button, accepting a suggestion before any build, the assertive name errors of the new-area bar
//! and the zone bar, and the zero-camera screen in light mode. Synthetic cameras only.

use camdeck_app::i18n::{self, Key};
use camdeck_app::state::{AppState, Msg, update};
use camdeck_app::ui::theme::{self, ThemeMode};
use camdeck_config::model::{AccentPref, Config, Layout};
use eframe::egui::Key as EguiKey;
use eframe::egui::accesskit::{Live, Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::super::{
    Env, WindowHs, areas_dialog, setup_english_dark, state_for_areas, still, whole_window,
};
use super::{built, pick_zone, preview, step};

/// Types `name` into the focused text field and presses Enter.
fn submit_name(harness: &mut Harness<'_, WindowHs>, field: &str, name: &str) {
    let input = harness.get_by_role_and_label(Role::TextInput, field);
    input.focus();
    input.set_text_value_accesskit(name);
    harness.run();
    harness.key_press(EguiKey::Enter);
    harness.run();
}

/// The live region that carries the duplicate-name error.
fn assert_assertive_duplicate(harness: &Harness<'_, WindowHs>, bar: &str) {
    let err = harness.get_by_label(i18n::t(Key::AreasNameDuplicate));
    assert_eq!(
        err.accesskit_node().live(),
        Live::Assertive,
        "the {bar} name error must be an assertive live region"
    );
}

#[test]
fn settings_areas_open_map_opens_the_map() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = areas_dialog(&env, state_for_areas(&env.data_dir));
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::AreasOpenMap))
        .click();
    harness.run();
    assert!(
        harness.state().state.map_open,
        "Open map in Settings > Areas must open the map"
    );
}

#[test]
fn the_map_offers_no_area_suggestions_before_any_build() {
    // Mockup `noTools`: with no map there is nowhere to place an area; Settings > Areas still
    // offers the suggestions.
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = state_for_areas(&env.data_dir);
    state.map_open = true;
    let mut harness = whole_window(&env, still(state));
    step(&mut harness);
    assert!(harness.state().state.sitemap.site.is_none(), "no build yet");
    assert!(
        harness
            .query_by_label(&i18n::areas_accept_a11y("Garden"))
            .is_none(),
        "the empty map shows no suggestion strip"
    );
}

#[test]
fn a_duplicate_name_in_the_new_area_bar_is_announced_assertively() {
    let _restore = setup_english_dark();
    let env = Env::new();
    // New area is a tool of a drawn map (mockup `noTools` before one).
    let mut state = built(&env.data_dir);
    let _ = update(
        &mut state,
        Msg::CreateArea {
            name: "Garden".into(),
        },
    );
    let mut harness = whole_window(&env, still(state));
    step(&mut harness);

    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::MapNewArea))
        .click();
    step(&mut harness);
    submit_name(&mut harness, i18n::t(Key::AreasNewLabel), "Garden");
    assert_assertive_duplicate(&harness, "new-area bar");
    assert_eq!(harness.state().state.areas().len(), 1, "no second Garden");
}

#[test]
fn a_duplicate_name_in_the_zone_bar_is_announced_assertively() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut state = built(&env.data_dir);
    let _ = update(
        &mut state,
        Msg::CreateArea {
            name: "Garden".into(),
        },
    );
    let mut harness = whole_window(&env, state);
    step(&mut harness);
    harness
        .get_by_role_and_label(Role::Button, &i18n::areas_accept_a11y("Near Gate"))
        .click();
    step(&mut harness);

    pick_zone(&mut harness, "Near Gate");
    submit_name(
        &mut harness,
        &i18n::areas_rename_a11y("Near Gate"),
        "Garden",
    );
    assert_assertive_duplicate(&harness, "zone bar");
    assert!(
        harness
            .state()
            .state
            .areas()
            .iter()
            .any(|a| a.name == "Near Gate"),
        "the duplicate name is not applied"
    );
}

#[test]
fn the_map_with_zero_cameras_renders_in_light_mode() {
    let _restore = setup_english_dark();
    theme::set_mode(ThemeMode::Light);
    theme::set_accent(AccentPref::Rose);
    let env = Env::new();
    let state = preview(AppState::new(
        &env.data_dir,
        &Config::default(),
        Layout::default(),
    ));
    assert!(state.cameras.is_empty() && state.areas().is_empty());
    let mut harness = whole_window(&env, state);
    harness.run();

    // The sidebar Map button is there even with zero cameras and zero areas.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::MapTitle))
        .click();
    step(&mut harness);
    assert!(harness.state().state.map_open);

    // The canvas says what is missing instead of offering a build it cannot run.
    let _ = harness.get_by_label(i18n::t(Key::SmNoCameras));
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::SmBuild))
            .is_none()
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::MapNewArea))
            .is_none(),
        "the empty map has no tools"
    );
}
