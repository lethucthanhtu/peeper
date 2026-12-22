//! Where the 2D map opens from, in a build without preview features and in one with them
//! (ADR-0078): the Map row in the sidebar and "Open map" in Settings > Areas, never the header's
//! More menu. Synthetic cameras only.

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
fn the_header_more_menu_has_no_map_entry() {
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
            "the narrow window has no map entry: {map:?}"
        );
    }
}

#[test]
fn the_sidebar_map_row_opens_the_map_in_every_build() {
    let _restore = setup_english_dark();
    for preview in [false, true] {
        let env = Env::new();
        let mut harness = whole_window(&env, with_preview(&env.data_dir, preview));
        harness.run();
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::MapTitle))
            .click();
        harness.run();
        super::super::apply_msgs(&mut harness);
        assert!(harness.state().state.map_open, "preview={preview}");
    }
}

#[test]
fn settings_areas_offers_open_map_in_every_build() {
    let _restore = setup_english_dark();
    for preview in [false, true] {
        let env = Env::new();
        let mut harness = areas_dialog(&env, with_preview(&env.data_dir, preview));
        harness.run();
        let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::AreasOpenMap));
    }
}
