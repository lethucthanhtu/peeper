//! Seeded structures, mounting truth and fixed/moving occluder footprints.

use core::f32::consts::TAU;

use super::super::geom::{Polygon, forward, offset, right};
use super::super::rng::Rng;
use super::super::yard::{Yard, YardCamera};
use super::schema::{
    CameraMountTruth, CameraTruth, OccluderKind, OccluderTruth, StructureTruth, TruthSide,
};

pub(super) fn make_structures(
    rng: &mut Rng,
    yard: &Yard,
) -> (
    Vec<StructureTruth>,
    Vec<CameraTruth>,
    OccluderTruth,
    OccluderTruth,
    OccluderTruth,
) {
    let (_, indoor_anchor, building_yaw) = yard.cameras[1];
    let building_width = rng.range(7.0, 10.0);
    let building_depth = rng.range(7.0, 10.0);
    let wall_camera = yard.cameras[0];
    let wall_offset = rng.range(0.2, 0.35);
    let wall_points = wall_for_camera(wall_camera, wall_offset);
    let wall_height = wall_camera.0.height_m;
    let wall = StructureTruth {
        id: 2,
        building: false,
        points: wall_points,
        height_m: [wall_height, wall_height + rng.range(0.2, 0.8)],
    };

    let phase = rng.range(0.0, TAU);
    let mut ring = 0usize;
    let building_center = loop {
        let radius = 24.0 + ring as f32 * 6.0;
        let candidate = (0..48).find_map(|step| {
            let angle = phase + step as f32 * TAU / 48.0;
            let center = offset(indoor_anchor, [angle.sin(), angle.cos()], radius);
            let footprint = Polygon {
                points: rectangle(center, building_width, building_depth, building_yaw),
            };
            let available = yard.route.windows(2).all(|leg| {
                !footprint.contains(leg[0])
                    && !footprint.contains(leg[1])
                    && !footprint.blocks(leg[0], leg[1])
            }) && yard
                .obstacles
                .iter()
                .all(|obstacle| !overlaps(&footprint, obstacle))
                && !overlaps(
                    &footprint,
                    &Polygon {
                        points: wall.points.clone(),
                    },
                );
            available.then_some(center)
        });
        if let Some(center) = candidate {
            break center;
        }
        ring = ring.saturating_add(1);
    };

    let building_height = rng.range(2.5, 4.0);
    let building = StructureTruth {
        id: 1,
        building: true,
        points: rectangle(
            building_center,
            building_width,
            building_depth,
            building_yaw,
        ),
        height_m: [building_height, building_height + rng.range(0.5, 2.0)],
    };
    let structures = vec![building, wall];

    let mut cameras: Vec<CameraTruth> = yard
        .cameras
        .iter()
        .enumerate()
        .map(|(index, camera)| CameraTruth {
            camera: *camera,
            yard_camera_index: Some(index),
            height_m: camera.0.height_m,
            tilt_deg: camera.0.tilt_rad.to_degrees(),
            mount: if index == 0 {
                CameraMountTruth::OnWall {
                    structure: 2,
                    side: TruthSide::Left,
                }
            } else if index == 1 {
                // The base layout has no mount evidence for this camera.
                CameraMountTruth::Unknown
            } else {
                CameraMountTruth::Outdoor
            },
            wall_cue_visible: false,
            looks_outward: false,
        })
        .collect();
    let outward_yaw =
        (indoor_anchor[0] - building_center[0]).atan2(indoor_anchor[1] - building_center[1]);
    let indoor_lens = yard.cameras[1].0;
    cameras.push(CameraTruth {
        camera: (indoor_lens, building_center, outward_yaw),
        yard_camera_index: None,
        height_m: indoor_lens.height_m,
        tilt_deg: indoor_lens.tilt_rad.to_degrees(),
        mount: CameraMountTruth::Indoor,
        wall_cue_visible: false,
        looks_outward: true,
    });

    let wall_center = midpoint(structures[1].points[0], structures[1].points[1]);
    let yaw = wall_camera.2;
    let along = forward(yaw);
    let across = right(yaw);
    let solid_depth = rng.range(0.7, 1.2);
    let solid_width = rng.range(1.2, 2.0);
    let solid_center = offset(wall_center, along, rng.range(6.0, 8.0));
    let solid = OccluderTruth {
        id: 40,
        kind: OccluderKind::Solid,
        footprint: Polygon {
            points: rectangle(solid_center, solid_width, solid_depth, yaw),
        },
        height_m: [0.0, rng.range(2.0, 3.0)],
    };
    let foliage_center = offset(solid_center, across, rng.range(4.0, 7.0));
    let foliage = OccluderTruth {
        id: 41,
        kind: OccluderKind::FoliageLike,
        footprint: Polygon {
            points: rectangle(foliage_center, 2.0, 1.5, rng.range(0.0, TAU)),
        },
        height_m: [1.0, rng.range(2.0, 4.0)],
    };
    let moving_center = offset(solid_center, across, -rng.range(2.0, 2.6));
    let moving = OccluderTruth {
        id: 91,
        kind: OccluderKind::MovingObject,
        footprint: Polygon {
            points: rectangle(moving_center, 0.8, 0.8, yaw),
        },
        height_m: [0.8, 1.8],
    };
    (structures, cameras, solid, foliage, moving)
}

pub(super) fn rectangle(center: [f32; 2], width: f32, depth: f32, yaw: f32) -> Vec<[f32; 2]> {
    let f = forward(yaw);
    let r = right(yaw);
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(a, b)| offset(offset(center, f, a * depth / 2.0), r, b * width / 2.0))
        .to_vec()
}

fn wall_for_camera(camera: YardCamera, offset_m: f32) -> Vec<[f32; 2]> {
    let (_, position, yaw) = camera;
    let center = offset(position, right(yaw), offset_m);
    let facing = forward(yaw);
    [offset(center, facing, -5.0), offset(center, facing, 5.0)].to_vec()
}

fn midpoint(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn overlaps(a: &Polygon, b: &Polygon) -> bool {
    a.points.iter().any(|point| b.contains(*point))
        || b.points.iter().any(|point| a.contains(*point))
        || a.points
            .iter()
            .enumerate()
            .any(|(index, start)| b.blocks(*start, a.points[(index + 1) % a.points.len()]))
}
