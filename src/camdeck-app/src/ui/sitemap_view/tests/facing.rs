//! The facing mark on each placed camera, as a screen reader hears it: the compass point and
//! degrees, "guessed" for a guess, "direction unknown" after a move, and a live turn from a pan
//! the camera reported. Synthetic cameras only.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_geo::{Method, Source};
use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::{View, ViewKey};

use super::{dev, effects, empty_site, key, link, rig, solved, state_with};
use crate::sitemap::SitemapMsg;
use crate::state::AppState;

/// A built map of two cameras where "Gate" looks `deg` by `source` and "Yard" by a guess.
fn built(deg: f32, source: Source) -> AppState {
    let mut state = state_with(2);
    let mut site = solved(&mut state, 2);
    link(&mut site);
    for (view, pose) in &mut site.cameras {
        if view.camera == key(0) {
            pose.yaw_deg.value = deg;
            pose.yaw_deg.source = source;
        } else {
            pose.yaw_deg.source = Source::Auto(Method::Transit);
        }
    }
    effects(&mut state, SitemapMsg::Solved(Box::new(site)));
    state
}

fn home(n: usize) -> ViewKey {
    ViewKey {
        camera: key(n),
        view: View::Home,
    }
}

#[test]
fn a_placed_camera_is_named_with_the_way_it_looks() {
    let rig = rig(built(40.0, Source::OwnerSet), empty_site());
    let mark = rig
        .harness
        .get_by_label_contains("Camera Gate, facing north-east, 40 degrees.");
    assert_eq!(mark.accesskit_node().role(), Role::Button);
}

#[test]
fn a_guessed_heading_is_named_a_guess() {
    let rig = rig(built(40.0, Source::OwnerSet), empty_site());
    let yard = rig.harness.get_by_label_contains("Camera Yard, facing ");
    let label = yard.accesskit_node().label().unwrap_or_default();
    assert!(label.contains(", guessed. "), "{label}");
}

#[test]
fn a_camera_moved_with_no_report_has_an_unknown_direction() {
    let mut state = built(40.0, Source::OwnerSet);
    state.sitemap.poses.insert(
        home(0),
        PoseState::Settling {
            since: std::time::Instant::now(),
            expect: None,
        },
    );
    let rig = rig(state, empty_site());
    let mark = rig
        .harness
        .get_by_label_contains("Gate moved, direction unknown.");
    assert_eq!(mark.accesskit_node().role(), Role::Button);
}

#[test]
fn a_pan_the_camera_reported_turns_the_mark_live() {
    let mut state = built(40.0, Source::OwnerSet);
    effects(&mut state, SitemapMsg::Panned(dev(0), 0.0));
    effects(&mut state, SitemapMsg::Panned(dev(0), 0.25)); // 45 degrees clockwise
    let rig = rig(state, empty_site());
    let mark = rig
        .harness
        .get_by_label_contains("Camera Gate, facing east, 85 degrees.");
    assert_eq!(mark.accesskit_node().role(), Role::Button);
}
