//! Both sides of the developer-preview gate (ADR-0078) in the real window: a release build has no
//! map entry in the header's More menu, and a preview build shows the Map row and "Open map".
//! Synthetic cameras only.

use camdeck_app::i18n::{self, Key};
use camdeck_app::state::AppState;
use camdeck_config::paths::DataDir;
use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::super::{
    Env, areas_dialog, setup_english_dark, state_for_areas, whole_window, whole_window_sized,
};

fn with_preview(data_dir: &DataDir, on: bool) -> AppState {
    let mut state = state_for_areas(data_dir);
    state.preview = on;
    state
}

#[test]
fn a_release_build_has_no_map_entry_in_the_header_more_menu() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let size = egui::vec2(380.0, 600.0);
    let mut harness = whole_window_sized(&env, with_preview(&env.data_dir, false), size);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::ShellHeaderMore))
        .click();
    harness.run();
    // The menu is open: its first item is there.
    let _ = harness.get_by_label(i18n::t(Key::SettingsEco));
    for map in [Key::MapTitle, Key::AreasOpenMap] {
        assert!(
            harness.query_by_label(i18n::t(map)).is_none(),
            "no map entry anywhere in a release window: {map:?}"
        );
    }
}

#[test]
fn a_preview_build_shows_the_map_row_in_the_sidebar() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, with_preview(&env.data_dir, true));
    harness.run();
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::MapTitle));
}

#[test]
fn a_preview_build_shows_open_map_in_settings_areas() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = areas_dialog(&env, with_preview(&env.data_dir, true));
    harness.run();
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::AreasOpenMap));
}
