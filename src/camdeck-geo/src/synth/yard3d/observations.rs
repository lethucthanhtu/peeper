//! Camera-derived ground masks, visible wall cues and bounded panorama observations.

use super::super::geom::{Polygon, forward, offset, right, to_local};
use super::schema::{CameraTruth, GroundMaskEdge, OccluderTruth, PanoramaEdge, StructureTruth};

const PANORAMA_RANGE_M: f32 = 40.0;

pub(super) fn make_ground_masks(cameras: &[CameraTruth]) -> Vec<GroundMaskEdge> {
    let mut edges = Vec::new();
    if cameras.len() >= 2
        && let Some(reference) = shared_boundary(cameras)
    {
        for (camera_id, camera) in cameras.iter().enumerate().take(2) {
            let world = if camera_id == 0 {
                reference
            } else {
                let across = right(camera.camera.2);
                reference.map(|point| offset(point, across, 0.2))
            };
            if let Some(pixels) = project_edge(camera, world) {
                edges.push(GroundMaskEdge {
                    camera: camera_id,
                    boundary_id: 1,
                    pixels,
                    world,
                    reference_world: reference,
                });
            }
        }
    }
    for (camera_id, camera) in cameras.iter().enumerate().skip(2) {
        let local = [[-2.0, 7.0], [2.0, 7.0]];
        let world = local.map(|point| to_world(camera, point));
        if let Some(pixels) = project_edge(camera, world) {
            edges.push(GroundMaskEdge {
                camera: camera_id,
                boundary_id: 100 + camera_id as u32,
                pixels,
                world,
                reference_world: world,
            });
        }
    }
    edges
}

fn shared_boundary(cameras: &[CameraTruth]) -> Option<[[f32; 2]; 2]> {
    let first = &cameras[0];
    let second = &cameras[1];
    let near = second
        .camera
        .0
        .image_to_ground([second.camera.0.cx, 2.0 * second.camera.0.cy])?[1];
    let yaw = (first.camera.2.sin() + second.camera.2.sin())
        .atan2(first.camera.2.cos() + second.camera.2.cos());
    let across = right(yaw);
    for depth in (5..=55).map(|step| near + step as f32 * 0.1) {
        for lateral in -10..=10 {
            let center = offset(second.camera.1, forward(second.camera.2), depth);
            let center = offset(center, across, lateral as f32 * 0.1);
            let edge = [offset(center, across, -0.5), offset(center, across, 0.5)];
            if project_edge(first, edge).is_some() && project_edge(second, edge).is_some() {
                return Some(edge);
            }
        }
    }
    None
}

fn to_world(camera: &CameraTruth, local: [f32; 2]) -> [f32; 2] {
    let (_, position, yaw) = camera.camera;
    let facing = forward(yaw);
    let across = right(yaw);
    [
        position[0] + facing[0] * local[1] + across[0] * local[0],
        position[1] + facing[1] * local[1] + across[1] * local[0],
    ]
}

fn project_edge(camera: &CameraTruth, world: [[f32; 2]; 2]) -> Option<[[f32; 2]; 2]> {
    let (lens, position, yaw) = camera.camera;
    let pixels = world.map(|point| lens.ground_to_image(to_local(position, yaw, point)));
    let [Some(a), Some(b)] = pixels else {
        return None;
    };
    let in_frame = |point: [f32; 2]| {
        point[0] >= 0.0 && point[0] < lens.cx * 2.0 && point[1] >= 0.0 && point[1] < lens.cy * 2.0
    };
    (in_frame(a) && in_frame(b)).then_some([a, b])
}

pub(super) fn set_wall_cues(
    cameras: &mut [CameraTruth],
    structures: &[StructureTruth],
    occluders: &[OccluderTruth],
) {
    for camera in cameras {
        camera.wall_cue_visible = structures
            .iter()
            .filter(|structure| !structure.building)
            .any(|wall| {
                wall.points.iter().any(|corner| {
                    point_visible(camera, *corner, structures, occluders, Some(wall.id))
                })
            });
    }
}

fn point_visible(
    camera: &CameraTruth,
    point: [f32; 2],
    structures: &[StructureTruth],
    occluders: &[OccluderTruth],
    target_structure: Option<u32>,
) -> bool {
    let local = to_local(camera.camera.1, camera.camera.2, point);
    let Some(pixel) = camera.camera.0.ground_to_image(local) else {
        return false;
    };
    if pixel[0] < 0.0
        || pixel[0] >= camera.camera.0.cx * 2.0
        || pixel[1] < 0.0
        || pixel[1] >= camera.camera.0.cy * 2.0
    {
        return false;
    }
    !structures
        .iter()
        .filter(|structure| Some(structure.id) != target_structure)
        .any(|structure| {
            Polygon {
                points: structure.points.clone(),
            }
            .blocks(camera.camera.1, point)
        })
        && !occluders
            .iter()
            .any(|object| object.footprint.blocks(camera.camera.1, point))
}

pub(super) fn make_panorama_edges(
    cameras: &[CameraTruth],
    structures: &[StructureTruth],
    occluders: &[OccluderTruth],
) -> Vec<PanoramaEdge> {
    let mut edges = Vec::new();
    for (camera_id, camera) in cameras.iter().enumerate() {
        let position = camera.camera.1;
        for structure in structures {
            for corner in &structure.points {
                if distance(position, *corner) > PANORAMA_RANGE_M {
                    continue;
                }
                if structures
                    .iter()
                    .filter(|other| other.id != structure.id)
                    .any(|other| {
                        Polygon {
                            points: other.points.clone(),
                        }
                        .blocks(position, *corner)
                    })
                    || occluders
                        .iter()
                        .any(|object| object.footprint.blocks(position, *corner))
                {
                    continue;
                }
                let site_yaw_deg = (corner[0] - position[0])
                    .atan2(corner[1] - position[1])
                    .to_degrees()
                    .rem_euclid(360.0);
                let camera_yaw = camera.camera.2.to_degrees();
                edges.push(PanoramaEdge {
                    camera: camera_id,
                    structure_id: structure.id,
                    relative_yaw_deg: (site_yaw_deg - camera_yaw).rem_euclid(360.0),
                    site_yaw_deg,
                    corner: *corner,
                    strength: 0.85,
                });
            }
        }
    }
    edges
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
