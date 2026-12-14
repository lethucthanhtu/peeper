//! Inside or outside in the 3D view: the map never asks (ADR-0078 S1), a sure estimate shows as
//! "estimated", the owner's word beats it, the sketch can settle a camera its position cannot,
//! and the flat map says the same (M2D-07).

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_config::areas::{Area, MapPoint, MapRect};
use camdeck_sitemap::model::Mount;

use super::iso::{in_3d, label_of, mount, spatial_map, yard};
use super::{camera_name, dev, empty_site, key, rig, sent};
use crate::sitemap::{SitemapMsg, update as sitemap_update};
use crate::state::AppState;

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
    let row = label_of(&rig, "Inside or outside: Outside");
    assert!(row.ends_with("· Auto"), "{row}");
    rig.harness
        .get_by_role_and_label(Role::Button, "Confirm Yard is outside");
    // The estimate can be corrected in one click.
    rig.harness
        .get_by_role_and_label(Role::Button, "Change Yard to inside")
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
fn an_ambiguous_camera_is_not_asked() {
    // Yard stands by the east wall with an uncertain pose and a weak estimate.
    let rig = in_3d(spatial_map());
    assert!(
        rig.harness
            .query_by_label("Is Yard inside or outside?")
            .is_none()
    );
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
    let row = label_of(&rig, "Inside or outside: Inside");
    assert_eq!(row, "Inside or outside: Inside · Good · By you");
    assert!(
        rig.harness
            .query_by_label("Confirm Yard is inside")
            .is_none(),
        "nothing to confirm beside the owner's answer"
    );
}

/// The fixture with Yard's estimate gone and an old sketch that drew it outside its area.
fn sketched_yard() -> AppState {
    let mut state = spatial_map();
    if let Some(spatial) = state.sitemap.site.as_mut().and_then(|s| s.spatial.as_mut()) {
        spatial.mounts.remove(&yard());
    }
    // An old file from the retired sketch saved Yard well outside the frame of its area.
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
    state
        .settings
        .map_cameras
        .insert(dev(1).as_str().to_owned(), MapPoint { x: 240.0, y: 300.0 });
    state
}

#[test]
fn the_sketch_settles_a_camera_its_position_cannot() {
    let rig = in_3d(sketched_yard());
    assert!(
        rig.harness
            .query_by_label_contains("inside or outside?")
            .is_none(),
        "the sketch is a sure signal"
    );
    let label = label_of(&rig, "Yard, ");
    assert!(label.ends_with("outside (estimated by the app)"), "{label}");
}

#[test]
fn the_flat_map_and_the_3d_view_agree_on_a_sketched_camera() {
    let state = sketched_yard();
    let name = camera_name(&state, 1);
    let mut flat = rig(state, empty_site());
    let tip = flat
        .harness
        .get_by_role_and_label(Role::Button, &name)
        .accesskit_node()
        .description()
        .unwrap_or_default();
    assert!(tip.contains("Inside or outside: Outside · "), "{tip}");
    flat.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    flat.harness.run();
    flat.harness
        .get_by_label_contains("Inside or outside: Outside · ");
}

#[test]
fn the_flat_map_shows_inside_outside_and_unsure() {
    let state = spatial_map();
    let gate = camera_name(&state, 0);
    let yard_name = camera_name(&state, 1);
    let mut rig = rig(state, empty_site());
    let tip = |rig: &super::Rig, name: &str| {
        rig.harness
            .get_by_role_and_label(Role::Button, name)
            .accesskit_node()
            .description()
            .unwrap_or_default()
    };
    // Gate: indoors by a sure estimate, still only Fair: S1 has no calibration evidence, so the
    // app's own guess is never Good. Yard: by the wall, not known.
    let sure = tip(&rig, &gate);
    assert!(
        sure.contains("Inside or outside: Inside · Fair · Auto"),
        "{sure}"
    );
    let unsure = tip(&rig, &yard_name);
    assert!(
        unsure.contains("Inside or outside: Unsure. The app cannot tell yet."),
        "{unsure}"
    );
    rig.harness
        .get_by_role_and_label(Role::Button, &yard_name)
        .click();
    rig.harness.run();
    rig.harness.get_by_label("Inside or outside: Unsure");
    rig.harness
        .get_by_role_and_label(Role::Button, "Confirm Yard is outside")
        .click();
    rig.harness.run();
    let msgs = sent(&rig);
    assert!(
        msgs.iter()
            .any(|m| m.contains("SetMountFact") && m.contains("Outdoor")),
        "{msgs:?}"
    );
}
