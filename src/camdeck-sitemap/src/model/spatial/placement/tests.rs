use super::*;
use crate::model::spatial::tests::{estimate, structure};
use crate::model::spatial::{Mount, StructureKind};
use crate::model::tests::{cam, site_with};

/// A 10 x 10 m house, anticlockwise, so its inside is on the left.
const HOUSE: [[f32; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

/// Cameras: one in the living room, one out in the yard, one on the east wall's eave, one on a
/// pole by the fence.
fn yard() -> SiteFile {
    let mut file = site_with(
        &[
            ("a", 5.0, 5.0, 2.4),
            ("yard", 20.0, 5.0, 3.0),
            ("eave", 10.1, 5.0, 2.8),
            ("pole", 5.0, -9.0, 3.0),
        ],
        Vec::new(),
    );
    let mut spatial = Spatial::default();
    spatial
        .structures
        .push(structure(1, StructureKind::Building, &HOUSE));
    spatial.structures.push(structure(
        2,
        StructureKind::Wall,
        &[[-5.0, -10.0], [25.0, -10.0]],
    ));
    file.spatial = Some(spatial);
    file
}

fn spatial_mut(file: &mut SiteFile) -> &mut Spatial {
    file.spatial.get_or_insert_with(Spatial::default)
}

#[test]
fn the_nearest_wall_and_its_side() {
    let file = yard();
    let spatial = file.spatial.as_ref().expect("section");
    let near = spatial.nearest_wall([5.0, -9.0]).expect("a wall");
    assert_eq!(near.structure, 2);
    assert!((near.distance_m - 1.0).abs() < 1e-4);
    assert_eq!(near.side, Some(Side::Left));

    let near = spatial.nearest_wall([12.0, 5.0]).expect("a wall");
    assert_eq!(near.structure, 1);
    assert!((near.distance_m - 2.0).abs() < 1e-4);
    assert_eq!(
        near.side,
        Some(Side::Right),
        "outside an anticlockwise house"
    );

    assert_eq!(Spatial::default().nearest_wall([0.0, 0.0]), None);
}

#[test]
fn a_camera_outside_the_house_is_not_wrapped_in_with_it() {
    let file = yard();
    assert_eq!(file.placement(&cam("a")), Placement::Inside);
    assert_eq!(file.placement(&cam("yard")), Placement::Outside);
    assert_eq!(file.placement(&cam("pole")), Placement::Outside);
    assert_eq!(
        file.placement(&cam("eave")),
        Placement::Unknown,
        "within the outline's uncertainty, the position cannot tell"
    );
    assert_eq!(file.outside_cameras(), vec![cam("pole"), cam("yard")]);
}

#[test]
fn the_mount_decides_before_the_position() {
    let mut file = yard();
    let spatial = spatial_mut(&mut file);
    // The build saw the eave camera on the outside face of the house.
    spatial.mounts.insert(
        cam("eave"),
        estimate(
            Mount::OnWall {
                structure: 1,
                side: Side::Right,
            },
            [10.1, 5.0],
        ),
    );
    // The owner says the yard camera looks out of a window from inside.
    spatial.set_mount_fact(cam("yard"), Mount::Indoor);
    assert_eq!(file.placement(&cam("eave")), Placement::Outside);
    assert_eq!(file.placement(&cam("yard")), Placement::Inside);

    // On the inside face of the house: indoors. On a standalone wall: outdoors.
    let spatial = spatial_mut(&mut file);
    let on = |structure, side| Mount::OnWall { structure, side };
    spatial.set_mount_fact(cam("eave"), on(1, Side::Left));
    spatial.set_mount_fact(cam("pole"), on(2, Side::Left));
    assert_eq!(file.placement(&cam("eave")), Placement::Inside);
    assert_eq!(file.placement(&cam("pole")), Placement::Outside);

    // A mount on a structure that is gone falls back to the position.
    spatial_mut(&mut file).set_mount_fact(cam("a"), on(99, Side::Right));
    assert_eq!(file.placement(&cam("a")), Placement::Inside);
    spatial_mut(&mut file).set_mount_fact(cam("a"), Mount::Outdoor);
    assert_eq!(file.outside_cameras(), vec![cam("a"), cam("pole")]);
}

#[test]
fn without_buildings_nobody_is_known_to_be_outside() {
    let mut file = yard();
    spatial_mut(&mut file)
        .structures
        .retain(|s| s.kind == StructureKind::Wall);
    assert_eq!(file.placement(&cam("yard")), Placement::Unknown);
    assert_eq!(file.outside_cameras(), Vec::<CameraKey>::new());
    // A camera not on the map has no placement, whatever its facts say.
    spatial_mut(&mut file).set_mount_fact(cam("gone"), Mount::Outdoor);
    assert_eq!(file.placement(&cam("gone")), Placement::Unknown);
    assert_eq!(file.outside_cameras(), Vec::<CameraKey>::new());
}
