//! The 3D view of the map: the toggle, the structures and cameras a screen reader hears, the one
//! inside-or-outside question and the repaint budget. Synthetic fixture only: one house with a
//! camera inside, one camera on the outside of its east wall and one free-standing wall.

use std::time::Duration;

use eframe::egui;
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
use crate::i18n;
use crate::sitemap::{SitemapMsg, update};
use crate::state::AppState;
use crate::ui::sitemap_view::{ViewState, show};
use crate::ui::theme;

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

/// The rig with the 3D view picked.
pub(super) fn in_3d(state: AppState) -> Rig {
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_role_and_label(Role::RadioButton, "3D")
        .click();
    rig.harness.run();
    rig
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
fn the_toggle_and_the_scene_have_names() {
    let rig = in_3d(spatial_map());
    rig.harness.get_by_role_and_label(Role::RadioButton, "Flat");
    let legend = i18n::map::iso::t(i18n::map::iso::Word::Legend);
    rig.harness.get_by_role_and_label(
        Role::Group,
        &format!("3D map. Buildings: 1. Walls: 1. Cameras: Gate, Yard. {legend}"),
    );
    let house = label_of(&rig, "Building 1");
    assert_eq!(
        house,
        "Building 1, 2.5 to 4 m high, found by the cameras, good"
    );
    let gate = rig
        .harness
        .get_by_label_contains("Gate, 2.4 m above ground");
    assert_eq!(gate.accesskit_node().role(), Role::Button);
    let gate = label_of(&rig, "Gate, 2.4 m above ground");
    assert_eq!(
        gate,
        "Gate, 2.4 m above ground, tilted 30° down, inside (estimated by the app)"
    );
    let yard = label_of(&rig, "Yard, 3 m above ground");
    assert!(yard.contains("outside"), "{yard}");
    // Yard is the one the question asks about, so its label does not call the place estimated.
    assert!(!yard.contains("estimated by the app"), "{yard}");
}

#[test]
fn auto_detected_wall_has_source_label() {
    let rig = in_3d(spatial_map());
    let wall = label_of(&rig, "Wall 1");
    assert!(wall.contains("found by the cameras"), "{wall}");
    assert!(wall.contains("1.5 to 2 m high"), "{wall}");
}

#[test]
fn unknown_height_is_said() {
    let mut state = spatial_map();
    if let Some(spatial) = state.sitemap.site.as_mut().and_then(|s| s.spatial.as_mut()) {
        spatial.structures[1].height = HeightRange::default();
    }
    let rig = in_3d(state);
    let wall = label_of(&rig, "Wall 1");
    assert!(wall.contains("height unknown"), "{wall}");
}

#[test]
fn isometric_toggle_keeps_camera_selection() {
    let state = spatial_map();
    let yard = camera_name(&state, 1);
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_role_and_label(Role::Button, &yard)
        .click();
    rig.harness.run();
    rig.harness.get_by_label("Edit Yard");
    rig.harness
        .get_by_role_and_label(Role::RadioButton, "3D")
        .click();
    rig.harness.run();
    rig.harness.get_by_label("Edit Yard");
    rig.harness
        .get_by_label_contains("Gate, 2.4 m above ground")
        .click();
    rig.harness.run();
    rig.harness.get_by_label("Edit Gate");
    rig.harness
        .get_by_role_and_label(Role::RadioButton, "Flat")
        .click();
    rig.harness.run();
    rig.harness.get_by_label("Edit Gate");
    rig.harness
        .get_by_role_and_label(Role::Button, &camera_name(&spatial_map(), 0));
}

#[test]
fn low_confidence_asks_one_question() {
    let rig = in_3d(spatial_map());
    rig.harness
        .get_by_role_and_label(Role::Group, "Is Yard inside or outside?");
    assert!(
        rig.harness
            .query_by_label("Is Gate inside or outside?")
            .is_none(),
        "a sure camera is not asked"
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Outside")
        .click();
    let mut rig = rig;
    rig.harness.run();
    let msgs = sent(&rig);
    assert!(
        msgs.iter()
            .any(|m| m.contains("SetMountFact") && m.contains("Outdoor")),
        "{msgs:?}"
    );
}

#[test]
fn a_camera_its_position_places_is_not_asked() {
    let mut state = spatial_map();
    if let Some(spatial) = state.sitemap.site.as_mut().and_then(|s| s.spatial.as_mut()) {
        // Gate has no mount found, but it stands well inside the house.
        spatial.mounts.remove(&key(0));
    }
    let rig = in_3d(state);
    assert!(
        rig.harness
            .query_by_label("Is Gate inside or outside?")
            .is_none()
    );
}

#[test]
fn question_can_be_skipped() {
    let mut rig = in_3d(spatial_map());
    rig.harness
        .get_by_role_and_label(Role::Button, "Skip")
        .click();
    rig.harness.run();
    assert!(
        rig.harness
            .query_by_label("Is Yard inside or outside?")
            .is_none()
    );
    assert!(sent(&rig).iter().all(|m| !m.contains("SetMountFact")));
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
    let rig = in_3d(state);
    assert!(
        rig.harness
            .query_by_label_contains("inside or outside?")
            .is_none()
    );
    let yard = label_of(&rig, "Yard, 3 m above ground");
    assert!(yard.ends_with("inside (set by you)"), "{yard}");
}

#[test]
fn a_given_answer_can_be_cleared() {
    let mut state = spatial_map();
    update(
        &mut state,
        SitemapMsg::SetMountFact {
            camera: yard(),
            mount: Mount::Outdoor,
        },
    );
    let mut rig = in_3d(state);
    rig.harness
        .get_by_label_contains("Yard, 3 m above ground")
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Group, "Yard: you said outside.");
    rig.harness
        .get_by_role_and_label(Role::Button, "Clear answer")
        .click();
    rig.harness.run();
    let cleared = sent(&rig)
        .into_iter()
        .any(|m| m.contains("SetMountFact") && m.contains("Unknown"));
    assert!(cleared, "{:?}", sent(&rig));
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
fn legacy_map_stays_2d() {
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
    let rig = in_3d(state_with_map(2));
    rig.harness.get_by_label_contains("no walls or heights yet");
    assert!(rig.harness.query_by_label_contains("3D map.").is_none());
}

/// How long the frame that draws the 3D view asks to wait before the next one.
fn repaint_delay(state: &AppState) -> Duration {
    let mut mem = ViewState::default();
    mem.iso.on = true;
    super::repaint_delay_from(state, &empty_site(), mem)
}

#[test]
fn the_3d_view_is_idle_when_nothing_changes() {
    assert_eq!(repaint_delay(&spatial_map()), Duration::MAX);
    assert_eq!(repaint_delay(&state_with_map(2)), Duration::MAX);
}

#[test]
fn nothing_overlaps_at_the_smallest_window() {
    let state = spatial_map();
    let mut mem = ViewState::default();
    mem.iso.on = true;
    let site = empty_site();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(640.0, 400.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| {
            show(ui, &state, &mut mem, &site);
        });
    harness.run();
    let toggle = harness
        .get_by_role_and_label(Role::RadioButton, "3D")
        .rect();
    let question = harness
        .get_by_role_and_label(Role::Label, "Is Yard inside or outside?")
        .rect();
    let skip = harness.get_by_role_and_label(Role::Button, "Skip").rect();
    assert!(toggle.bottom() <= question.top(), "{toggle:?} {question:?}");
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 400.0));
    for part in [
        "Building 1",
        "Wall 1",
        "Gate, 2.4 m above ground",
        "Yard, 3 m above ground",
    ] {
        let rect = harness.get_by_label_contains(part).rect();
        assert!(skip.bottom() <= rect.top(), "{part}: {skip:?} {rect:?}");
        assert!(window.contains_rect(rect), "{part}: {rect:?}");
    }
}
