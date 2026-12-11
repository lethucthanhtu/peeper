//! Seeded person and independently moving-object tracks.

use super::super::geom::{forward, offset, right};
use super::super::rng::Rng;
use super::schema::{CameraTruth, OccluderTruth, PersonPointTruth, PersonTrackTruth};

pub(super) fn make_tracks(
    rng: &mut Rng,
    cameras: &[CameraTruth],
    solid: &OccluderTruth,
    moving: &OccluderTruth,
    ground_slope: [f32; 2],
) -> Vec<PersonTrackTruth> {
    let yaw = cameras[0].camera.2;
    let along = forward(yaw);
    let across = right(yaw);
    let camera_position = cameras[0].camera.1;
    let center = centroid(&solid.footprint.points);
    let near_edge = solid
        .footprint
        .points
        .iter()
        .map(|point| point[0] * along[0] + point[1] * along[1])
        .fold(f32::INFINITY, f32::min);
    let far_edge = solid
        .footprint
        .points
        .iter()
        .map(|point| point[0] * along[0] + point[1] * along[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let across_center = center[0] * across[0] + center[1] * across[1];
    let across_half_width = solid
        .footprint
        .points
        .iter()
        .map(|point| (point[0] * across[0] + point[1] * across[1] - across_center).abs())
        .fold(0.0_f32, f32::max);
    let moving_center = centroid(&moving.footprint.points);
    let start = offset(camera_position, along, 2.0);
    let mut tracks = Vec::new();

    for id in 0..3 {
        let lane = rng.range(-0.2, 0.2);
        let bypass = across_center + lane + across_half_width + 0.35;
        let feet = [
            start,
            [
                along[0] * (near_edge - 0.15) + across[0] * bypass,
                along[1] * (near_edge - 0.15) + across[1] * bypass,
            ],
            [
                along[0] * (far_edge + 0.15) + across[0] * bypass,
                along[1] * (far_edge + 0.15) + across[1] * bypass,
            ],
            [
                along[0] * (far_edge + 0.2) + across[0] * (across_center + lane),
                along[1] * (far_edge + 0.2) + across[1] * (across_center + lane),
            ],
        ];
        let points = feet
            .into_iter()
            .enumerate()
            .map(|(index, foot)| person_point(index as f32 * 0.5, foot, 1.7, ground_slope))
            .collect();
        tracks.push(PersonTrackTruth {
            id,
            camera: 0,
            points,
            occluder_id: Some(solid.id),
            missed_detection: vec![false, id == 1, false, false],
            moving_object: false,
        });
    }

    let moving_points = (0..3)
        .map(|index| {
            let foot = offset(moving_center, along, (index as f32 - 1.0) * 0.8);
            person_point(index as f32 * 0.25, foot, 1.2, ground_slope)
        })
        .collect();
    tracks.push(PersonTrackTruth {
        id: moving.id,
        camera: 0,
        points: moving_points,
        occluder_id: Some(moving.id),
        missed_detection: vec![false; 3],
        moving_object: true,
    });
    tracks
}

fn person_point(
    time_s: f32,
    foot: [f32; 2],
    height_m: f32,
    ground_slope: [f32; 2],
) -> PersonPointTruth {
    let ground_z = ground_slope[0] * foot[0] + ground_slope[1] * foot[1];
    PersonPointTruth {
        time_s,
        foot: [foot[0], foot[1], ground_z],
        head: [foot[0], foot[1], ground_z + height_m],
    }
}

fn centroid(points: &[[f32; 2]]) -> [f32; 2] {
    let count = points.len() as f32;
    points.iter().fold([0.0, 0.0], |sum, point| {
        [sum[0] + point[0] / count, sum[1] + point[1] / count]
    })
}
