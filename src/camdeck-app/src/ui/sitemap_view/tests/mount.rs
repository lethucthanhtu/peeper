//! The 3D view asks about a camera only when the app cannot tell inside from outside on its
//! own: a sure estimate shows as "estimated", the owner's word beats it, and the sketch can settle
//! a camera its position cannot.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use camdeck_config::areas::{Area, MapPoint, MapRect};
use camdeck_sitemap::model::Mount;

use super::iso::{in_3d, label_of, mount, spatial_map, yard};
use super::{dev, key, sent};
use crate::sitemap::{SitemapMsg, update as sitemap_update};
use crate::state::{AppState, Msg, update};

/// The fixture with Yard's stored estimate set to a sure `mount`.
fn yard_sure_of(mount_found: Mount) -> AppState {
    let mut state = spatial_map();
    if let Some(spatial) = state.sitemap.site.as_mut().and_then(|s| s.spatial.as_mut()) {
        spatial
            .mounts
            .insert(yard(), mount([10.2, 6.0], 3.0, mount_found, 0.9));
    }
    state
}

#[test]
fn a_clear_outdoor_camera_is_not_asked_and_says_it_is_estimated() {
    let mut rig = in_3d(yard_sure_of(Mount::Outdoor));
    assert!(
        rig.harness
            .query_by_label_contains("inside or outside?")
            .is_none(),
        "a sure camera gets no question"
    );
    let label = label_of(&rig, "Yard, 3 m above ground");
    assert!(label.ends_with("outside (estimated by the app)"), "{label}");

    rig.harness
        .get_by_label_contains("Yard, 3 m above ground")
        .click();
    rig.harness.run();
    rig.harness.get_by_role_and_label(
        Role::Group,
        "Yard: the app estimates outside. Correct it if it is wrong.",
    );
    // The estimate can be corrected in one click.
    rig.harness
        .get_by_role_and_label(Role::Button, "Inside")
        .click();
    rig.harness.run();
    let msgs = sent(&rig);
    assert!(
        msgs.iter()
            .any(|m| m.contains("SetMountFact") && m.contains("Indoor")),
        "{msgs:?}"
    );
}

#[test]
fn an_ambiguous_camera_is_still_asked() {
    // Yard stands by the east wall with an uncertain pose and a weak estimate.
    let rig = in_3d(spatial_map());
    rig.harness
        .get_by_role_and_label(Role::Group, "Is Yard inside or outside?");
}

#[test]
fn the_owner_s_word_beats_a_sure_estimate() {
    let mut state = yard_sure_of(Mount::Outdoor);
    sitemap_update(
        &mut state,
        SitemapMsg::SetMountFact {
            camera: key(1),
            mount: Mount::Indoor,
        },
    );
    let mut rig = in_3d(state);
    let label = label_of(&rig, "Yard, 3 m above ground");
    assert!(label.ends_with("inside (set by you)"), "{label}");
    rig.harness
        .get_by_label_contains("Yard, 3 m above ground")
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Group, "Yard: you said inside.");
    assert!(
        rig.harness
            .query_by_label_contains("the app estimates")
            .is_none(),
        "no estimate card beside the owner's answer"
    );
}

#[test]
fn the_sketch_settles_a_camera_its_position_cannot() {
    let mut state = spatial_map();
    if let Some(spatial) = state.sitemap.site.as_mut().and_then(|s| s.spatial.as_mut()) {
        spatial.mounts.remove(&yard());
    }
    // The owner drew Yard well outside the frame of its area.
    state.settings.areas.push(Area {
        id: "area:house".into(),
        name: "House".into(),
        cameras: vec![dev(1)],
        map_rect: Some(MapRect {
            x: 300.0,
            y: 200.0,
            w: 300.0,
            h: 200.0,
        }),
    });
    update(
        &mut state,
        Msg::MoveCameraOnMap {
            camera: dev(1),
            pos: MapPoint { x: 240.0, y: 300.0 },
            area_id: Some("area:house".into()),
        },
    );
    let rig = in_3d(state);
    assert!(
        rig.harness
            .query_by_label_contains("inside or outside?")
            .is_none(),
        "the sketch is a sure signal"
    );
    let label = label_of(&rig, "Yard, ");
    assert!(label.ends_with("outside (estimated by the app)"), "{label}");
}
