//! AccessKit tests for the one Map screen (ADR-0070): a single "Map" entry; before any build the
//! area sketch and its area suggestions, with no build button (ADR-0078 S1); after a build
//! the areas as zones and the suggestions of close cameras. Synthetic cameras only.

use camdeck_app::i18n::{self, Key};
use camdeck_app::sitemap::{CameraAnalysis, SitemapEffect, SitemapMsg, build_site};
use camdeck_app::state::{AppState, Effect, Msg, update};
use camdeck_config::model::{CameraConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::build::Frames;
use eframe::egui::Key as EguiKey;
use eframe::egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{Env, WindowHs, apply_msgs, setup_english_dark, state_for_areas, whole_window};

#[test]
fn the_map_is_one_entry_and_opens_on_the_sketch_with_no_build_button() {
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

    // Before any build the screen is the area sketch; the map builds itself, so no build button.
    let _ = harness.get_by_role_and_label(Role::Button, i18n::t(Key::MapNewArea));
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::SmBuild))
            .is_none(),
        "the empty map has no build button"
    );
}

#[test]
fn the_map_entry_shows_with_zero_areas_and_opens_on_the_empty_sketch() {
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

const NAMES: [&str; 3] = ["Gate", "Yard", "Shed"];

fn dev(n: usize) -> DeviceId {
    DeviceId::lan(&format!("synthetic-cam-{n}"))
}

fn sitemap(state: &mut AppState, m: SitemapMsg) -> Vec<SitemapEffect> {
    update(state, Msg::Sitemap(m))
        .into_iter()
        .filter_map(|e| match e {
            Effect::Sitemap(e) => Some(e),
            _ => None,
        })
        .collect()
}

/// Three cameras (Gate, Yard, Shed) on a built map: Gate and Yard close together, Shed far off.
fn built(data_dir: &DataDir) -> AppState {
    let mut cfg = Config::default();
    for (i, name) in NAMES.iter().enumerate() {
        cfg.camera.push(CameraConfig::new(
            dev(i),
            *name,
            ProviderId::lan(),
            PresetKey::new("generic"),
            format!("192.0.2.{}", 10 + i),
        ));
    }
    let mut state = AppState::new(data_dir, &cfg, Layout::default());
    let key = |i: usize| CameraKey(dev(i).as_str().to_owned());
    sitemap(&mut state, SitemapMsg::StartBuild);
    for i in 0..NAMES.len() {
        let frames = Frames::Day;
        sitemap(
            &mut state,
            SitemapMsg::Grabbed {
                cam: key(i),
                frames,
            },
        );
    }
    let mut last = Vec::new();
    for i in 0..NAMES.len() {
        let analysis = Some(Box::new(CameraAnalysis::unmeasured(key(i))));
        last = sitemap(
            &mut state,
            SitemapMsg::Analysed {
                cam: key(i),
                analysis,
            },
        );
    }
    let Some(SitemapEffect::Solve { analyses, .. }) = last.into_iter().next() else {
        panic!("the solver was not asked");
    };
    let Some(mut site) = build_site(&analyses, None, None, 1, false) else {
        panic!("the synthetic cameras gave no site");
    };
    for (i, xy) in [[0.0, 0.0], [2.0, 0.0], [40.0, 40.0]]
        .into_iter()
        .enumerate()
    {
        for (_, pose) in site.cameras.iter_mut().filter(|(v, _)| v.camera == key(i)) {
            pose.xy.value = xy;
            pose.xy.source = camdeck_geo::Source::OwnerSet;
        }
    }
    sitemap(&mut state, SitemapMsg::Solved(Box::new(site)));
    let _ = update(&mut state, Msg::OpenMap);
    state
}

/// Runs a frame, applies what it sent, and runs one more.
fn step(harness: &mut Harness<'_, WindowHs>) {
    harness.run();
    apply_msgs(harness);
    harness.run();
}

/// Picks the zone of `name` (two cameras) the way a screen reader does: the cameras sit on top
/// of it and would take a pointer click at its centre.
fn pick_zone(harness: &mut Harness<'_, WindowHs>, name: &str) {
    harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y(name, 2))
        .click_accesskit();
    step(harness);
    let _ = harness.get_by_label(&i18n::areas_rename_a11y(name));
}

fn zone_focused(harness: &Harness<'_, WindowHs>, name: &str) -> bool {
    harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y(name, 2))
        .accesskit_node()
        .is_focused()
}

#[test]
fn a_suggestion_on_the_built_map_becomes_a_zone_whose_bar_gives_the_focus_back() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, built(&env.data_dir));
    step(&mut harness);
    assert!(harness.query_by_label(i18n::t(Key::SmBuild)).is_none());

    // Gate and Yard are close: accepting the suggestion makes the area, and it shows as a zone.
    harness
        .get_by_role_and_label(Role::Button, &i18n::areas_accept_a11y("Near Gate"))
        .click();
    step(&mut harness);
    assert_eq!(harness.state().state.areas().len(), 1);
    assert!(
        harness
            .query_by_label(&i18n::areas_accept_a11y("Near Gate"))
            .is_none(),
        "an accepted suggestion is not offered again"
    );

    // Escape closes only the rename bar, and the focus goes back to the zone.
    pick_zone(&mut harness, "Near Gate");
    harness.key_press(EguiKey::Escape);
    step(&mut harness);
    assert!(
        harness.state().state.map_open,
        "Escape closed the bar, not the map"
    );
    assert!(
        harness
            .query_by_label(&i18n::areas_rename_a11y("Near Gate"))
            .is_none()
    );
    assert!(zone_focused(&harness, "Near Gate"));

    // The Close button of the bar (the one on its row, not the map's) does the same.
    pick_zone(&mut harness, "Near Gate");
    let row = harness
        .get_by_label(&i18n::areas_rename_a11y("Near Gate"))
        .rect()
        .center()
        .y;
    let Some(close) = harness
        .query_all_by_role_and_label(Role::Button, i18n::t(Key::Close))
        .min_by(|a, b| {
            let off = |n: &egui_kittest::Node| (n.rect().center().y - row).abs();
            off(a).total_cmp(&off(b))
        })
    else {
        panic!("no Close button on the bar");
    };
    close.click();
    step(&mut harness);
    assert!(
        harness
            .query_by_label(&i18n::areas_rename_a11y("Near Gate"))
            .is_none()
    );
    assert!(zone_focused(&harness, "Near Gate"));

    // With nothing else open, Escape closes the map.
    harness.key_press(EguiKey::Escape);
    step(&mut harness);
    assert!(!harness.state().state.map_open);
}

#[test]
fn ignoring_a_suggestion_on_the_built_map_hides_it_and_makes_no_area() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, built(&env.data_dir));
    step(&mut harness);
    harness
        .get_by_role_and_label(Role::Button, &i18n::areas_ignore_a11y("Near Gate"))
        .click();
    step(&mut harness);
    assert!(
        harness
            .query_by_label(&i18n::areas_accept_a11y("Near Gate"))
            .is_none()
    );
    assert!(harness.state().state.areas().is_empty());
    assert!(harness.state().state.map_open);
}
