//! ADR-0078 §1a: nothing prunes `map_cameras` any more, so a saved marker can outlive a move of
//! its camera to another area. The layout reads such a stale marker as absent: the camera falls
//! back to its default place in its new area when it lies inside another area. Markers inside
//! their area, on its wall, or out in open space (an outdoor camera) stay.

use std::collections::BTreeMap;

use camdeck_config::areas::{
    AreaLayoutInput, MapPoint, MapRect, ResolvedMapLayout, compute_map_layout,
};
use camdeck_config::map_placement::{WallPlacement, classify};
use camdeck_core::ids::DeviceId;

const GARDEN: MapRect = MapRect {
    x: 40.0,
    y: 60.0,
    w: 320.0,
    h: 180.0,
};
const FRONT: MapRect = MapRect {
    x: 600.0,
    y: 60.0,
    w: 320.0,
    h: 180.0,
};

/// Lays out Garden (empty) and Front (holding `cam`) with the given saved markers.
fn layout(cam: &DeviceId, saved: &BTreeMap<String, MapPoint>) -> ResolvedMapLayout {
    let front_cams = [cam.clone()];
    let areas = [
        AreaLayoutInput {
            id: "area:garden",
            cameras: &[],
            saved_rect: Some(GARDEN),
        },
        AreaLayoutInput {
            id: "area:front",
            cameras: &front_cams,
            saved_rect: Some(FRONT),
        },
    ];
    compute_map_layout(&areas, &[], saved)
}

fn marker(cam: &DeviceId, p: MapPoint) -> BTreeMap<String, MapPoint> {
    BTreeMap::from([(cam.as_str().to_owned(), p)])
}

#[allow(clippy::expect_used)] // a test helper: a missing camera should panic
fn pos_of(layout: &ResolvedMapLayout, cam: &DeviceId) -> (MapPoint, bool) {
    let c = layout
        .cameras
        .iter()
        .find(|c| &c.id == cam)
        .expect("camera placed");
    (c.pos, c.is_custom)
}

#[test]
fn a_marker_left_in_the_old_area_falls_back_to_the_default_place_in_the_new_one() {
    let cam = DeviceId::lan("1");
    // Saved while the camera was in Garden; the camera now belongs to Front.
    let stale = marker(&cam, MapPoint { x: 150.0, y: 150.0 });
    let fallback = pos_of(&layout(&cam, &BTreeMap::new()), &cam);
    assert_eq!(pos_of(&layout(&cam, &stale), &cam), fallback);
    assert!(!fallback.1, "the fallback is the automatic place");
}

#[test]
fn a_marker_in_open_space_outside_its_area_is_kept() {
    // An outdoor spot, not inside any other area: the owner's sign that the camera is outside.
    let cam = DeviceId::lan("1");
    let p = MapPoint { x: 480.0, y: 500.0 };
    assert_eq!(pos_of(&layout(&cam, &marker(&cam, p)), &cam), (p, true));
}

#[test]
fn a_marker_left_by_a_deleted_area_is_kept_and_reads_as_outside() {
    // Garden is gone, so the old marker now lies in open space beside Front.
    let cam = DeviceId::lan("1");
    let p = MapPoint { x: 150.0, y: 150.0 };
    let front_cams = [cam.clone()];
    let areas = [AreaLayoutInput {
        id: "area:front",
        cameras: &front_cams,
        saved_rect: Some(FRONT),
    }];
    let layout = compute_map_layout(&areas, &[], &marker(&cam, p));
    assert_eq!(pos_of(&layout, &cam), (p, true));
    assert_eq!(classify(FRONT, p), WallPlacement::Outside);
}

#[test]
fn a_marker_inside_or_on_the_wall_of_its_own_area_is_kept() {
    let cam = DeviceId::lan("1");
    for p in [
        MapPoint { x: 700.0, y: 150.0 },
        MapPoint { x: 600.0, y: 150.0 },
    ] {
        assert_eq!(pos_of(&layout(&cam, &marker(&cam, p)), &cam), (p, true));
    }
}
