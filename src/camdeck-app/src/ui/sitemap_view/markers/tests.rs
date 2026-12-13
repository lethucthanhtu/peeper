//! The canvas as a whole: zoom and pan from the keyboard and the buttons, the scale bar and its
//! confidence, and the fitted view holding every camera's cone. Synthetic fixture only.

use std::collections::HashMap;

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_geo::{Estimate, Source};

use super::canvas::{self, Cone};
use crate::i18n;
use crate::sitemap::reach_m;
use crate::state::AppState;
use crate::story::site::Site;
use crate::ui::sitemap_view::tests::iso::spatial_map;
use crate::ui::sitemap_view::{ViewState, show};
use crate::ui::theme;

fn rig(state: AppState) -> Harness<'static> {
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
            show(ui, &state, &mut mem, &site);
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
fn the_fitted_bounds_hold_every_cone() {
    let state = spatial_map();
    let Some(site) = state.sitemap.site.as_ref() else {
        panic!("a built map");
    };
    let cone = |_: &camdeck_sitemap::ViewKey, p: &camdeck_sitemap::pose::CameraPose| {
        Some(Cone {
            yaw_deg: p.yaw_deg.value,
            known: true,
        })
    };
    let (min, max) = canvas::bounds(site, cone);
    let mut seen = 0;
    for (view, pose) in &site.cameras {
        let Some(c) = cone(view, pose) else { continue };
        for [x, y] in canvas::arc(pose, c, reach_m(pose), canvas::CONE_STEPS) {
            seen += 1;
            assert!(
                x >= min[0] - 1e-3 && x <= max[0] + 1e-3,
                "{x} outside {min:?}..{max:?}"
            );
            assert!(
                y >= min[1] - 1e-3 && y <= max[1] + 1e-3,
                "{y} outside {min:?}..{max:?}"
            );
        }
    }
    assert!(seen > 0, "the fixture has cones");
}
