//! The tray (ADR-0078 S1, M2D-06): a camera nothing ties to the others is listed beside the map
//! with its reason, is not drawn on it, does not stretch it, and opens by keyboard.

use std::cell::RefCell;
use std::rc::Rc;

use camdeck_geo::Source;
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::super::{ViewState, canvas, mark, show};
use super::iso::{in_3d, spatial_map, yard};
use super::{camera_name, empty_site, rig, state_with_map, state_with_unlinked_map, story};
use crate::i18n;
use crate::ui::theme;

const YARD: &str = "Yard: Nothing links it to the other cameras yet";

#[test]
fn an_unlinked_camera_is_in_the_tray_with_its_reason() {
    let rig = rig(state_with_unlinked_map(2), empty_site());
    rig.harness.get_by_label("Not on the map yet");
    let entry = rig.harness.get_by_role_and_label(Role::Button, YARD);
    assert_eq!(
        entry.accesskit_node().description(),
        Some("Open it to set a known distance to another camera.".to_owned())
    );
}

#[test]
fn a_camera_in_the_tray_is_not_drawn_on_the_map() {
    let state = state_with_unlinked_map(2);
    let gate = camera_name(&state, 0);
    let yard = mark::label("Yard", true, None);
    let rig = rig(state, empty_site());
    rig.harness.get_by_role_and_label(Role::Button, &gate);
    assert!(rig.harness.query_by_label_contains(&yard).is_none());
    rig.harness.get_by_label_contains("Map. Cameras: Gate.");
}

#[test]
fn a_map_with_every_camera_linked_has_no_tray() {
    for state in [state_with_map(2), state_with_unlinked_map(1)] {
        let rig = rig(state, empty_site());
        assert!(rig.harness.query_by_label("Not on the map yet").is_none());
    }
}

#[test]
fn the_tray_opens_a_camera_by_keyboard() {
    let mut rig = rig(state_with_unlinked_map(2), empty_site());
    rig.harness.get_by_label("Edit Gate");
    rig.harness
        .get_by_role_and_label(Role::Button, YARD)
        .focus();
    rig.harness.run();
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    rig.harness.get_by_label("Edit Yard");
}

#[test]
fn a_camera_in_the_tray_does_not_stretch_the_map() {
    let state = state_with_unlinked_map(2);
    let Some(mut site) = state.sitemap.site.clone() else {
        panic!("a built map");
    };
    let before = canvas::bounds(&site, |_, _| None);
    for (view, pose) in &mut site.cameras {
        if view.camera != site.origin.camera {
            pose.xy.value = [500.0, 500.0];
        }
    }
    assert_eq!(canvas::bounds(&site, |_, _| None), before);
}

#[test]
fn the_tray_fits_a_narrow_window() {
    const WIDTH: f32 = 360.0;
    let state = state_with_unlinked_map(2);
    let mut mem = ViewState::default();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&sent);
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(WIDTH, 900.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            out.borrow_mut()
                .extend(show(ui, &state, &mut mem, &empty_site()));
        });
    harness.run();
    let entry = harness.get_by_role_and_label(Role::Button, YARD);
    let rect = entry.rect();
    assert!(rect.right() <= WIDTH, "{rect:?}");
}

#[test]
fn a_camera_in_the_tray_is_not_drawn_in_3d_either() {
    let mut state = spatial_map();
    let Some(site) = state.sitemap.site.as_mut() else {
        panic!("a built map");
    };
    for (view, pose) in &mut site.cameras {
        if view.camera == yard() {
            pose.xy.source = Source::Default;
        }
    }
    let rig = in_3d(state);
    rig.harness.get_by_label("Not on the map yet");
    let gate = rig
        .harness
        .get_by_label_contains("Gate, 2.4 m above ground");
    assert_eq!(gate.accesskit_node().role(), Role::Button);
    assert!(
        rig.harness
            .query_by_label_contains("Yard, 3 m above ground")
            .is_none(),
        "a tray camera has no 3D marker"
    );
    rig.harness
        .get_by_label_contains("3D map. Buildings: 1. Walls: 1. Cameras: Gate. ");
}

#[test]
fn a_story_never_draws_at_a_camera_in_the_tray() {
    let unlinked = state_with_unlinked_map(2);
    let site = unlinked.sitemap.site.as_ref().expect("a map");
    let mut from_tray = story();
    from_tray.from = from_tray.toward.take().expect("toward");
    assert_eq!(canvas::story_ends(site, &from_tray), None);
    // Left through Gate (on the map) toward Yard (in the tray): the ring, but no line.
    let (_, toward) = canvas::story_ends(site, &story()).expect("Gate is on the map");
    assert_eq!(toward, None);
    let linked = state_with_map(2);
    let site = linked.sitemap.site.as_ref().expect("a map");
    let (_, toward) = canvas::story_ends(site, &story()).expect("Gate is on the map");
    assert!(toward.is_some());
}
