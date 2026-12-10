//! AccessKit tests for the one Map screen (ADR-0070): a single "Map" entry, and before any build
//! the area sketch with the "Build map from cameras" button and its area suggestions.

use camdeck_app::i18n::{self, Key};
use eframe::egui::Key as EguiKey;
use eframe::egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT, Queryable};

use super::{Env, apply_msgs, setup_english_dark, state_for_areas, whole_window};

#[test]
fn the_map_is_one_entry_and_opens_on_the_sketch_with_the_build_button() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, state_for_areas(&env.data_dir));
    harness.run();

    // One "Map" entry (get_by fails on two), and no older map entry next to it.
    for old in ["Site map", "Area map"] {
        assert!(
            harness.query_by_label(old).is_none(),
            "no second map entry: {old}"
        );
    }
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::MapTitle))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(harness.state().state.map_open);

    // Before any build the screen is the area sketch with the build button on top.
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::MapNewArea));
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::SmBuild));
}

#[test]
fn map2d_sidebar_button_visible_with_zero_areas_and_opens_empty_state() {
    let _restore = setup_english_dark();
    let env = Env::new();

    // 1. With cameras and zero areas: sidebar Map button is visible, opens empty state with
    //    explanation, Create area CTA, and ADR-0060 suggestions (never applied silently).
    let state = state_for_areas(&env.data_dir);
    assert!(state.areas().is_empty());
    let mut harness = whole_window(&env, state);
    harness.run();

    let map_btn = harness.get_by_role_and_label(Role::Button, i18n::t(Key::MapTitle));
    assert_eq!(map_btn.accesskit_node().toggled(), Some(Toggled::False));
    map_btn.click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(harness.state().state.map_open);
    assert!(
        harness.state().state.areas().is_empty(),
        "opening the map must never apply area suggestions silently"
    );

    // Empty state explains areas and shows both Create area and ADR-0060 suggestion buttons.
    let _ = harness.get_by_role_and_label(Role::Heading, i18n::t(Key::MapEmptyAreasTitle));
    let _ = harness.get_by_role_and_label(Role::Button, "Accept suggestion: Garden");
    let _ = harness.get_by_role_and_label(Role::Button, "Ignore suggestion: Garden");

    // Closing the map while zero areas exist still returns focus to the visible sidebar Map button.
    harness.key_press(EguiKey::Escape);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert!(!harness.state().state.map_open);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, i18n::t(Key::MapTitle))
            .is_focused(),
        "Escape from zero-area map must return focus to sidebar Map button"
    );

    // Reopen and click Create area from the empty state card: opens & focuses the inline input,
    // creating an area immediately leaves the empty state and renders the 2D canvas.
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::MapTitle))
        .click();
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, i18n::t(Key::MapEmptyCreateArea))
        .click();
    harness.run();
    let input = harness.get_by_role_and_label(Role::TextInput, i18n::t(Key::AreasNewLabel));
    assert!(
        input.is_focused(),
        "Create area button must focus the new-area input"
    );
    input.type_text("Backyard");
    harness.run();
    harness.key_press(EguiKey::Enter);
    harness.run();
    apply_msgs(&mut harness);
    harness.run();
    assert_eq!(harness.state().state.areas().len(), 1);
    assert_eq!(harness.state().state.areas()[0].name, "Backyard");
    assert!(
        harness
            .query_by_role_and_label(Role::Heading, i18n::t(Key::MapEmptyAreasTitle))
            .is_none(),
        "creating the first area must leave the empty state"
    );
    let _ = harness.get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Backyard", 0));
}
