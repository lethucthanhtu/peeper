//! AccessKit tests for cameras outside an area or on its wall on the 2D sketch map (ADR-0075):
//! a drag or an arrow key takes a camera out of its area without unassigning it, the marker's
//! name says where it is, and only an outdoor camera gets the dashed leader to its wall.
//! Synthetic cameras only.

use camdeck_app::i18n;
use camdeck_app::state::AppState;
use camdeck_config::areas::{Area, MapPoint, MapRect};
use camdeck_core::ids::DeviceId;
use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key as EguiKey, Pos2, Shape};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{Env, WindowHs, apply_msgs, setup_english_dark, state_for_areas, still, whole_window};

const GARDEN: MapRect = MapRect {
    x: 200.0,
    y: 120.0,
    w: 220.0,
    h: 180.0,
};

/// The Garden area (both garden cameras) open on the sketch map.
fn garden_state(env: &Env) -> AppState {
    let mut state = state_for_areas(&env.data_dir);
    state.settings.areas = vec![Area {
        id: "area:garden".into(),
        name: "Garden".into(),
        cameras: vec![DeviceId::lan("garden-1"), DeviceId::lan("garden-2")],
        map_rect: Some(GARDEN),
    }];
    state.map_open = true;
    still(state)
}

/// The screen reader name of the marker whose name starts with `camera`.
fn marker_label(harness: &Harness<'_, WindowHs>, camera: &str) -> String {
    let prefix = format!("{camera}, ");
    harness
        .query_all_by_role(Role::Button)
        .find_map(|n| {
            let label = n.accesskit_node().label()?.to_owned();
            label.starts_with(&prefix).then_some(label)
        })
        .unwrap_or_else(|| panic!("{camera} marker visible"))
}

fn marker_center(harness: &Harness<'_, WindowHs>, camera: &str) -> Pos2 {
    let label = marker_label(harness, camera);
    harness
        .get_by_role_and_label(Role::Button, &label)
        .rect()
        .center()
}

fn garden_header(harness: &Harness<'_, WindowHs>) -> egui::Rect {
    harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Garden", 2))
        .rect()
}

fn drag_marker(harness: &mut Harness<'_, WindowHs>, camera: &str, to: Pos2) {
    let from = marker_center(harness, camera);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    apply_msgs(harness);
    harness.run();
}

fn garden_1(harness: &Harness<'_, WindowHs>) -> (Option<String>, MapPoint) {
    let id = DeviceId::lan("garden-1");
    let state = &harness.state().state;
    (
        state.area_of(&id).map(|a| a.id.clone()),
        state.settings.map_cameras[id.as_str()],
    )
}

/// Whether the last frame painted a dash that starts at `at`: the leader starts at the marker
/// centre.
fn leader_starts_at(harness: &Harness<'_, WindowHs>, at: Pos2) -> bool {
    harness.output().shapes.iter().any(
        |c| matches!(&c.shape, Shape::LineSegment { points, .. } if points[0].distance(at) < 0.5),
    )
}

#[test]
fn map2d_dragging_a_camera_out_of_its_area_keeps_it_there_outdoors() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, garden_state(&env));
    harness.run();

    let header = garden_header(&harness);
    drag_marker(
        &mut harness,
        "Garden 1",
        egui::pos2(header.left() - 80.0, header.bottom() + 60.0),
    );
    let (area, pos) = garden_1(&harness);
    assert_eq!(area.as_deref(), Some("area:garden"), "still in Garden");
    assert!(pos.x < GARDEN.x, "dropped outside Garden's wall: {pos:?}");
    assert!(
        marker_label(&harness, "Garden 1").ends_with(", outside Garden"),
        "the name says outside: {}",
        marker_label(&harness, "Garden 1")
    );

    // A drop a few points off the wall snaps onto it.
    let header = garden_header(&harness);
    drag_marker(
        &mut harness,
        "Garden 1",
        egui::pos2(header.left() - 4.0, header.bottom() + 60.0),
    );
    let (area, pos) = garden_1(&harness);
    assert_eq!(area.as_deref(), Some("area:garden"));
    assert!(
        (pos.x - GARDEN.x).abs() < f32::EPSILON,
        "snapped onto the wall: {pos:?}"
    );
    assert!(
        marker_label(&harness, "Garden 1").ends_with(", on the wall of Garden"),
        "the name says on the wall: {}",
        marker_label(&harness, "Garden 1")
    );
}

#[test]
fn map2d_arrow_keys_cross_the_wall_and_keep_the_camera_in_its_area() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let mut harness = whole_window(&env, garden_state(&env));
    harness.run();

    let label = marker_label(&harness, "Garden 1");
    harness.get_by_role_and_label(Role::Button, &label).focus();
    harness.run();
    // Past Garden's left wall into empty canvas space.
    for _ in 0..10 {
        harness.key_press(EguiKey::ArrowLeft);
        harness.run();
        apply_msgs(&mut harness);
        harness.run();
    }

    let (area, pos) = garden_1(&harness);
    assert_eq!(
        area.as_deref(),
        Some("area:garden"),
        "arrow keys past the wall must never silently unassign the camera"
    );
    assert!(pos.x < GARDEN.x, "crossed the wall: {pos:?}");
    assert!(pos.x >= 16.0, "stopped by the canvas edge: {pos:?}");
    assert!(marker_label(&harness, "Garden 1").ends_with(", outside Garden"));
}

#[test]
fn map2d_only_an_outdoor_camera_gets_a_leader_to_its_wall() {
    let _restore = setup_english_dark();
    // Garden 2 inside the area, then 6 units inside its left wall (counts as on the wall).
    for (garden_2, spot) in [
        ((300.0, 220.0), None),
        ((206.0, 220.0), Some("on the wall")),
    ] {
        let env = Env::new();
        let mut state = garden_state(&env);
        let cams = &mut state.settings.map_cameras;
        cams.insert(
            DeviceId::lan("garden-1").as_str().into(),
            MapPoint { x: 100.0, y: 200.0 },
        );
        cams.insert(
            DeviceId::lan("garden-2").as_str().into(),
            MapPoint {
                x: garden_2.0,
                y: garden_2.1,
            },
        );
        let mut harness = whole_window(&env, state);
        harness.run();

        assert!(marker_label(&harness, "Garden 1").ends_with(", outside Garden"));
        let other = marker_label(&harness, "Garden 2");
        match spot {
            Some(words) => assert!(other.contains(words), "{other}"),
            None => assert!(
                !other.contains("outside") && !other.contains("wall"),
                "an inside camera keeps the old name: {other}"
            ),
        }
        assert!(
            leader_starts_at(&harness, marker_center(&harness, "Garden 1")),
            "the outdoor camera has a leader"
        );
        assert!(
            !leader_starts_at(&harness, marker_center(&harness, "Garden 2")),
            "a camera inside or on the wall has none: {other}"
        );
    }
}
