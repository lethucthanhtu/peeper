//! A release build (no `preview` feature) hides the 2D map: no Map row in the sidebar, no "Open
//! map" in Settings > Areas, and no message can open the map. Synthetic cameras only.

use camdeck_app::i18n::{self, Key};
use camdeck_app::state::{AppState, Msg, update};
use camdeck_config::paths::DataDir;
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::super::{Env, areas_dialog, setup_english_dark, state_for_areas, whole_window};

fn release_state(data_dir: &DataDir) -> AppState {
    let mut state = state_for_areas(data_dir);
    state.preview = false;
    state
}

#[test]
fn a_release_build_shows_no_map_row_in_the_sidebar() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, release_state(&env.data_dir));
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::MapTitle))
            .is_none(),
        "the sidebar must not offer the Map row without preview features"
    );
}

#[test]
fn a_release_build_shows_no_open_map_in_settings_areas() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = areas_dialog(&env, release_state(&env.data_dir));
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::AreasOpenMap))
            .is_none(),
        "Settings > Areas must not offer Open map without preview features"
    );
    let _ = harness.get_by_label(i18n::t(Key::AreasIntro));
}

#[test]
fn a_release_build_never_opens_the_map() {
    let env = Env::new();
    let mut state = release_state(&env.data_dir);
    assert!(!state.map_open, "a fresh state starts with the map closed");
    for msg in [Msg::OpenMap, Msg::ToggleMap] {
        assert!(update(&mut state, msg).is_empty());
        assert!(!state.map_open);
    }
}
