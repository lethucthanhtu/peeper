//! Inside or outside on the map: the map never asks (ADR-0078 S1), a sure estimate shows as the
//! app's own, the owner's word beats it, and the sketch can settle a camera its position cannot
//! (M2D-07).

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_config::areas::{Area, MapPoint, MapRect};
use camdeck_sitemap::model::Mount;

use super::iso::{label_of, mount, spatial_map, yard};
use super::{camera_name, dev, empty_site, key, rig, sent};
use crate::sitemap::{SitemapMsg, update as sitemap_update};
use crate::state::AppState;

/// The description (tooltip) of the camera named `name` on the map.
fn tip(rig: &super::Rig, name: &str) -> String {
    rig.harness
        .get_by_role_and_label(Role::Button, name)
        .accesskit_node()
        .description()
        .unwrap_or_default()
}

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
    let state = yard_sure_of(Mount::Outdoor);
    let name = camera_name(&state, 1);
    let mut rig = rig(state, empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("inside or outside?")
            .is_none(),
        "a sure camera gets no question"
    );
    let label = tip(&rig, &name);
    assert!(
        label.contains("Inside or outside: Outside · Fair · Auto"),
        "{label}"
    );

    rig.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    rig.harness.run();
    let row = label_of(&rig, "Inside or outside: Outside");
    assert!(row.ends_with("· Auto"), "{row}");
    rig.harness
        .get_by_role_and_label(Role::Button, "Confirm Yard is outside");
    // The estimate can be corrected: Change opens the question with the other side picked.
    rig.harness
        .get_by_role_and_label(Role::Button, "Change Yard to inside")
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Change Yard to inside")
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Confirm")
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
    let rig = rig(spatial_map(), empty_site());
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
    let name = camera_name(&state, 1);
    let mut rig = rig(state, empty_site());
    let label = tip(&rig, &name);
    assert!(
        label.contains("Inside or outside: Inside · Good · By you"),
        "{label}"
    );
    rig.harness
        .get_by_role_and_label(Role::Button, &name)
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
    let state = sketched_yard();
    let name = camera_name(&state, 1);
    let mut rig = rig(state, empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("inside or outside?")
            .is_none(),
        "the sketch is a sure signal"
    );
    let label = tip(&rig, &name);
    assert!(label.contains("Inside or outside: Outside · "), "{label}");
    rig.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_label_contains("Inside or outside: Outside · ");
}

#[test]
fn the_flat_map_shows_inside_outside_and_unsure() {
    let state = spatial_map();
    let gate = camera_name(&state, 0);
    let yard_name = camera_name(&state, 1);
    let mut rig = rig(state, empty_site());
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
        .scroll_to_me();
    rig.harness.run();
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
