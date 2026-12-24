//! The canvas as a whole: zoom and pan from the keyboard and the buttons, the scale bar and its
//! confidence, and the fitted view holding every camera. Synthetic fixture only.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_core::caps::PtzCaps;
use camdeck_geo::{Estimate, Source};

use super::canvas;
use crate::i18n;
use crate::state::AppState;
use crate::story::site::Site;
use crate::ui::sitemap_view::tests::iso::{YARD_AT, spatial_map};
use crate::ui::sitemap_view::tests::{blind_spot, dev};
use crate::ui::sitemap_view::{ViewState, show};
use crate::ui::theme;

mod ptz;

fn rig(state: AppState) -> Harness<'static> {
    rig_shared(Rc::new(RefCell::new(state)))
}

/// A rig whose state the test can still change between frames.
fn rig_shared(state: Rc<RefCell<AppState>>) -> Harness<'static> {
    let mut mem = ViewState::default();
    let site = Site {
        stories: Vec::new(),
        cameras: Vec::new(),
        links: Vec::new(),
        zones: HashMap::new(),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 640.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            show(ui, &state.borrow(), &mut mem, &site);
        });
    harness.run();
    harness
}

/// The map with its scale known to `cov` (the variance of metres per metre).
fn with_scale(cov: f32) -> AppState {
    let mut state = spatial_map();
    if let Some(site) = state.sitemap.site.as_mut() {
        site.scale = Estimate {
            value: 1.0,
            cov,
            source: Source::Default,
        };
    }
    state
}

/// The centre of the camera button whose name starts with `name`.
fn camera_at(h: &Harness<'_>, name: &str) -> egui::Pos2 {
    let node = h
        .query_all_by_label_contains(name)
        .find(|n| n.accesskit_node().role() == Role::Button)
        .unwrap_or_else(|| panic!("a camera button for {name}"));
    node.rect().center()
}

/// The on-screen distance between the two cameras of the fixture.
fn spread(h: &Harness<'_>) -> f32 {
    (camera_at(h, "Gate") - camera_at(h, "Yard")).length()
}

fn press(h: &mut Harness<'_>, key: Key) {
    h.key_press(key);
    h.run();
}

#[test]
fn plus_minus_and_fit_keys_change_the_frame() {
    let mut h = rig(spatial_map());
    let fitted = spread(&h);
    h.get_by_label_contains("Map view.").focus();
    h.run();
    press(&mut h, Key::Plus);
    let zoomed_in = spread(&h);
    assert!(zoomed_in > fitted * 1.2, "{zoomed_in} vs {fitted}");
    press(&mut h, Key::Minus);
    press(&mut h, Key::Minus);
    let zoomed_out = spread(&h);
    assert!(zoomed_out < fitted * 0.85, "{zoomed_out} vs {fitted}");
    press(&mut h, Key::Num0);
    assert!((spread(&h) - fitted).abs() < 0.5);
}

#[test]
fn arrow_keys_pan_the_map() {
    let mut h = rig(spatial_map());
    let before = camera_at(&h, "Gate");
    h.get_by_label_contains("Map view.").focus();
    h.run();
    press(&mut h, Key::ArrowRight);
    let after = camera_at(&h, "Gate");
    assert!(after.x < before.x - 10.0, "{after:?} vs {before:?}");
    assert!((spread(&h) - (camera_at(&h, "Yard") - after).length()).abs() < 0.5);
}

#[test]
fn the_buttons_zoom_and_fit() {
    let mut h = rig(spatial_map());
    let fitted = spread(&h);
    h.get_by_role_and_label(Role::Button, "Zoom in").click();
    h.run();
    assert!(spread(&h) > fitted * 1.2);
    h.get_by_role_and_label(Role::Button, "Fit").click();
    h.run();
    assert!((spread(&h) - fitted).abs() < 0.5);
}

#[test]
fn a_known_scale_shows_its_bar_and_error() {
    // A standard deviation of 5 % is Good: the bar says +/-10 %.
    let h = rig(with_scale(0.0025));
    let bar = h.get_by_label_contains("Scale bar: ");
    // AccessKit keeps the text of a label in its value.
    let name = bar.accesskit_node().value().unwrap_or_default();
    assert!(name.contains("±10%"), "{name}");
    assert!(h.query_by_label_contains("Scale unknown").is_none());
}

#[test]
fn the_scale_bar_is_hidden_at_low_confidence() {
    let h = rig(with_scale(1.0));
    assert!(h.query_by_label_contains("Scale bar").is_none());
    assert!(h.query_by_label_contains("Scale unknown").is_some());
}

#[test]
fn the_fitted_bounds_hold_every_camera_and_ignore_the_cones() {
    let mut site = spatial_map().sitemap.site.expect("a built map");
    let (min, max) = canvas::bounds(&site);
    assert!(!site.cameras.is_empty());
    for pose in site.cameras.values_mut() {
        let [x, y] = pose.xy.value;
        assert!(x >= min[0] && x <= max[0], "{x} outside {min:?}..{max:?}");
        assert!(y >= min[1] && y <= max[1], "{y} outside {min:?}..{max:?}");
        pose.yaw_deg.value += 120.0;
    }
    assert_eq!(canvas::bounds(&site), (min, max), "a turned cone");
}

/// The on-screen box of the map surface.
fn surface(h: &Harness<'_>) -> egui::Rect {
    h.get_by_label_contains("Map view.").rect()
}

#[test]
fn focusing_a_camera_off_screen_brings_it_into_view() {
    let mut h = rig(spatial_map());
    h.get_by_label_contains("Map view.").focus();
    h.run();
    for _ in 0..8 {
        press(&mut h, Key::Plus);
    }
    for _ in 0..12 {
        press(&mut h, Key::ArrowRight);
    }
    let canvas = surface(&h);
    assert!(
        !canvas.contains(camera_at(&h, "Gate")),
        "Gate still on screen"
    );
    h.query_all_by_label_contains("Gate")
        .find(|n| n.accesskit_node().role() == Role::Button)
        .unwrap_or_else(|| panic!("a camera button for Gate"))
        .focus();
    h.run();
    h.run();
    let gate = camera_at(&h, "Gate");
    assert!(canvas.contains(gate), "{gate:?} outside {canvas:?}");
}

#[test]
fn moving_a_camera_keeps_the_view_and_a_new_site_fits_again() {
    let state = Rc::new(RefCell::new(spatial_map()));
    let mut h = rig_shared(Rc::clone(&state));
    h.get_by_label_contains("Map view.").focus();
    h.run();
    press(&mut h, Key::Plus);
    press(&mut h, Key::Plus);
    let gate = camera_at(&h, "Gate");
    let far = [60.0, 60.0];
    if let Some(site) = state.borrow_mut().sitemap.site.as_mut() {
        for pose in site.cameras.values_mut().filter(|p| p.xy.value == YARD_AT) {
            pose.xy.value = far;
        }
    }
    h.run();
    let moved = camera_at(&h, "Gate");
    assert!((moved - gate).length() < 0.5, "{moved:?} vs {gate:?}");
    // A rebuilt map is a new site: the view fits it again.
    if let Some(site) = state.borrow_mut().sitemap.site.as_mut() {
        site.built_at += 1;
    }
    h.run();
    let fresh = rig(state.borrow().clone());
    assert!((spread(&h) - spread(&fresh)).abs() < 0.5);
}

#[test]
fn a_camera_mark_is_named_with_its_camera_and_how_sure_its_place_is() {
    let h = rig(spatial_map());
    let gate = h
        .query_all_by_label_contains("Gate")
        .find(|n| n.accesskit_node().role() == Role::Button)
        .expect("a camera button for Gate");
    let name = gate.accesskit_node().label().unwrap_or_default();
    assert!(name.ends_with(". Position: Fair"), "{name}");
}

#[test]
fn a_camera_that_can_turn_is_said_to_be_ptz() {
    let mut state = spatial_map();
    let caps = PtzCaps {
        continuous: true,
        ..Default::default()
    };
    state.sitemap.ptz_caps.insert(dev(0), caps);
    let h = rig(state);
    let said = |camera: &str| {
        let mark = h
            .query_all_by_label_contains(camera)
            .find(|n| n.accesskit_node().role() == Role::Button)
            .expect("a camera button");
        mark.accesskit_node().label().unwrap_or_default()
    };
    let gate = said("Gate");
    assert!(gate.ends_with(", PTZ. Position: Fair"), "{gate}");
    let yard = said("Yard");
    assert!(!yard.contains("PTZ"), "{yard}");
}

#[test]
fn the_zoom_stack_sits_inside_the_frame_at_its_top_right() {
    let h = rig(spatial_map());
    let map = h.get_by_label_contains("Map view.").rect();
    for name in ["Zoom in", "Zoom out", "Fit"] {
        let button = h.get_by_role_and_label(Role::Button, name).rect();
        assert!(map.contains_rect(button), "{name}: {button:?} in {map:?}");
        assert!(button.min.x > map.center().x, "{name} is right of centre");
        assert!(button.max.y < map.center().y, "{name} is above centre");
    }
}

/// The map with one blind spot, named by the owner or only found by the build.
fn with_spot(name: Option<&str>) -> AppState {
    let mut state = spatial_map();
    let site = state.sitemap.site.as_mut().expect("a built map");
    let mut entry = blind_spot(name);
    // Between the two cameras: a camera on a spot takes the pointer.
    entry.spot.cells = vec![(26, 8), (26, 9)];
    site.blind_spots = vec![entry];
    state
}

#[test]
fn the_legend_lists_a_drawn_blind_spot_only_when_the_owner_named_one() {
    let listed = |name| {
        let h = rig(with_spot(name));
        let legend = h.get_by_label_contains("Legend: ").accesskit_node();
        let words = legend.value().unwrap_or_default();
        words.contains("Drawn blind spot")
    };
    assert!(!listed(None), "the build found it, nobody drew it");
    assert!(!listed(Some("  ")), "a blank name is no name");
    assert!(listed(Some("Back lot")));
}

/// The widths of the outlines in `colour` round the only blind spot.
fn spot_outlines(h: &Harness<'_>, colour: egui::Color32) -> Vec<f32> {
    let spot = h.get_by_role_and_label(Role::Button, SPOT).rect();
    let shapes = h.output().shapes.iter();
    let edges = shapes.filter_map(|c| match &c.shape {
        egui::Shape::Rect(r) if r.rect == spot && r.stroke.color == colour => Some(r.stroke.width),
        _ => None,
    });
    edges.collect()
}

/// The screen-reader name of a spot the owner did not name.
const SPOT: &str = "Blind spot 1. Not covered by any camera, about 0.1 m²";

#[test]
fn a_spot_without_a_pill_can_be_picked_with_the_mouse() {
    let mut h = rig(with_spot(None));
    let amber = theme::palette().warning;
    assert!(spot_outlines(&h, amber).is_empty(), "quiet at rest");
    h.get_by_role_and_label(Role::Button, SPOT).hover();
    h.run();
    assert_eq!(spot_outlines(&h, amber), [1.0], "hover shows it can be hit");
    h.get_by_role_and_label(Role::Button, SPOT).click();
    h.run();
    assert_eq!(spot_outlines(&h, amber), [2.0], "picked");
    h.get_by_label("Name for blind spot 1");
}

#[test]
fn a_spot_without_a_pill_can_be_picked_with_tab_and_enter() {
    let mut h = rig(with_spot(None));
    let focused = |h: &Harness<'_>| {
        let spot = h.get_by_role_and_label(Role::Button, SPOT);
        spot.accesskit_node().is_focused()
    };
    for _ in 0..60 {
        if focused(&h) {
            break;
        }
        press(&mut h, Key::Tab);
    }
    assert!(focused(&h), "Tab reaches the spot");
    let ring = spot_outlines(&h, theme::palette().accent);
    assert_eq!(ring, [2.0], "the focus ring shows");
    press(&mut h, Key::Enter);
    assert_eq!(spot_outlines(&h, theme::palette().warning), [2.0], "picked");
}
