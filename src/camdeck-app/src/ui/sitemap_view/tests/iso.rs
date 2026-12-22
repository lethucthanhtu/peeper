//! A map with walls and heights: no inside-or-outside question (ADR-0078 S1), the owner's answer
//! and the repaint budget. Synthetic fixture only: one house with a camera inside, one camera on
//! the outside of its east wall and one free-standing wall.

use std::time::Duration;

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::Map;

use camdeck_geo::{Estimate, Source};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{
    HeightRange, Mount, MountEstimate, PoseBasis, Provenance, Side, Spatial, Structure,
    StructureKind,
};

use super::{Rig, camera_name, empty_site, key, rig, sent, state_with_map};
use crate::sitemap::{SitemapMsg, update};
use crate::state::AppState;
use crate::ui::sitemap_view::ViewState;

/// The house footprint, counter-clockwise, so its inside is on the left of each edge.
const HOUSE: [[f32; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]];
/// Gate sits inside the house, Yard on the outside of its east wall.
const GATE_AT: [f32; 2] = [3.0, 3.0];
pub(in crate::ui::sitemap_view) const YARD_AT: [f32; 2] = [10.2, 6.0];

fn est(value: f32) -> Estimate<f32> {
    Estimate {
        value,
        cov: 0.04,
        source: Source::Default,
    }
}

pub(in crate::ui::sitemap_view) fn structure(
    id: u32,
    kind: StructureKind,
    points: &[[f32; 2]],
    height: HeightRange,
) -> Structure {
    Structure {
        id,
        kind,
        points: points.to_vec(),
        height,
        source: Provenance::Detected,
        confidence: 0.9,
        uncertainty_m: 0.3,
        replaces: None,
        seen_by: vec![key(0)],
        extra: Map::new(),
    }
}

pub(in crate::ui::sitemap_view) fn mount(
    at: [f32; 2],
    height: f32,
    mount: Mount,
    confidence: f32,
) -> MountEstimate {
    MountEstimate {
        height_m: est(height),
        tilt_deg: est(30.0),
        mount,
        confidence,
        basis: PoseBasis {
            xy: at,
            yaw_deg: 90.0,
        },
        extra: Map::new(),
    }
}

/// The fixture map: Gate sure it is indoors, Yard unsure it is on the outside of the east wall.
pub(in crate::ui::sitemap_view) fn spatial_map() -> AppState {
    let mut state = state_with_map(2);
    let Some(site) = state.sitemap.site.as_mut() else {
        panic!("a built map");
    };
    for (view, pose) in &mut site.cameras {
        // The fixture pose must match the mount basis below: a moved camera's estimate is stale.
        pose.yaw_deg.value = 90.0;
        pose.xy.value = if view.camera == key(0) {
            GATE_AT
        } else {
            YARD_AT
        };
    }
    let house = HeightRange {
        min_m: Some(2.5),
        max_m: Some(4.0),
    };
    let wall = HeightRange {
        min_m: Some(1.5),
        max_m: Some(2.0),
    };
    let mut spatial = Spatial {
        structures: vec![
            structure(1, StructureKind::Building, &HOUSE, house),
            structure(2, StructureKind::Wall, &[[14.0, 0.0], [14.0, 6.0]], wall),
        ],
        ..Spatial::default()
    };
    spatial
        .mounts
        .insert(key(0), mount(GATE_AT, 2.4, Mount::Indoor, 0.9));
    let on_wall = Mount::OnWall {
        structure: 1,
        side: Side::Right,
    };
    spatial
        .mounts
        .insert(key(1), mount(YARD_AT, 3.0, on_wall, 0.3));
    site.spatial = Some(spatial);
    state
}

/// Yard, the camera the fixture is unsure of.
pub(in crate::ui::sitemap_view) fn yard() -> CameraKey {
    key(1)
}

pub(super) fn label_of(rig: &Rig, part: &str) -> String {
    let node = rig.harness.get_by_label_contains(part);
    let node = node.accesskit_node();
    // AccessKit keeps the text of a `Role::Label` node in its value.
    let text = if node.role() == Role::Label {
        node.value()
    } else {
        node.label()
    };
    text.unwrap_or_default().to_owned()
}

#[test]
fn the_map_asks_nothing() {
    // Yard is unsure (a weak estimate by the east wall) and Gate has no mount found.
    let mut state = spatial_map();
    if let Some(spatial) = state.sitemap.site.as_mut().and_then(|s| s.spatial.as_mut()) {
        spatial.mounts.remove(&key(0));
    }
    let rig = rig(state, empty_site());
    for name in ["Yard", "Gate"] {
        assert!(
            rig.harness
                .query_by_label(&format!("Is {name} inside or outside?"))
                .is_none(),
            "{name} is not asked"
        );
    }
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Skip")
            .is_none()
    );
    assert!(sent(&rig).is_empty());
}

#[test]
fn owner_fact_overrides_auto_fact() {
    let mut state = spatial_map();
    update(
        &mut state,
        SitemapMsg::SetMountFact {
            camera: key(1),
            mount: Mount::Indoor,
        },
    );
    let Some(site) = state.sitemap.site.as_ref() else {
        panic!("a built map");
    };
    assert_eq!(
        site.placement(&key(1)),
        camdeck_sitemap::model::Placement::Inside
    );
    let rig = rig(state, empty_site());
    assert!(
        rig.harness
            .query_by_label_contains("inside or outside?")
            .is_none()
    );
}

#[test]
fn a_given_answer_can_be_changed() {
    let mut state = spatial_map();
    update(
        &mut state,
        SitemapMsg::SetMountFact {
            camera: yard(),
            mount: Mount::Outdoor,
        },
    );
    let name = camera_name(&state, 1);
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    rig.harness.run();
    let row = label_of(&rig, "Inside or outside: Outside");
    assert_eq!(row, "Inside or outside: Outside · Good · By you");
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
    let changed = sent(&rig)
        .into_iter()
        .any(|m| m.contains("SetMountFact") && m.contains("Indoor"));
    assert!(changed, "{:?}", sent(&rig));
}

#[test]
fn a_repeated_or_stray_answer_does_not_save() {
    let mut state = spatial_map();
    let answer = |state: &mut AppState, camera| {
        update(
            state,
            SitemapMsg::SetMountFact {
                camera,
                mount: Mount::Outdoor,
            },
        )
    };
    assert!(!answer(&mut state, key(1)).is_empty());
    assert!(answer(&mut state, key(1)).is_empty());
    assert!(answer(&mut state, key(9)).is_empty());
}

#[test]
fn a_map_without_walls_still_draws_its_cameras() {
    let state = state_with_map(2);
    assert!(
        state
            .sitemap
            .site
            .as_ref()
            .is_some_and(|s| s.spatial.is_none())
    );
    let gate = camera_name(&state, 0);
    let rig = rig(state, empty_site());
    rig.harness.get_by_role_and_label(Role::Button, &gate);
}

/// How long the frame that draws the map asks to wait before the next one.
fn repaint_delay(state: &AppState) -> Duration {
    super::repaint_delay_from(state, &empty_site(), ViewState::default())
}

#[test]
fn the_map_is_idle_when_nothing_changes() {
    assert_eq!(repaint_delay(&spatial_map()), Duration::MAX);
    assert_eq!(repaint_delay(&state_with_map(2)), Duration::MAX);
}
