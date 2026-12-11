//! Truth and observation invariants of the generated 2.5D yard.

use super::super::geom::Polygon;
use super::types::yard3d as build_yard3d;
use super::types::{CameraMountTruth, HardCase, OccluderKind, TruthSide, yard3d};

#[test]
fn yard3d_is_deterministic_for_seed() {
    assert_eq!(yard3d(17), yard3d(17));
    assert_ne!(yard3d(17), yard3d(18));
}

#[test]
fn structures_occluders_and_tracks_vary_by_seed() {
    let a = yard3d(1);
    let b = yard3d(2);
    assert_ne!(a.structures, b.structures);
    assert_ne!(a.occluders, b.occluders);
    assert_ne!(a.tracks, b.tracks);
}

#[test]
fn person_and_moving_track_endpoints_intersect_their_occluders() {
    let scene = yard3d(8);
    for track in &scene.tracks {
        let endpoint = track.points.last().expect("track has final sample").foot;
        let camera = scene.cameras[track.camera].camera.1;
        let occluder = scene
            .occluders
            .iter()
            .find(|o| Some(o.id) == track.occluder_id)
            .expect("cutoff names an occluder");
        assert!(
            occluder
                .footprint
                .blocks(camera, [endpoint[0], endpoint[1]])
        );
        assert!(track.points.iter().all(|p| p.head[2] > p.foot[2]));
    }
    let moving = scene.tracks.iter().find(|t| t.id == 91).unwrap();
    assert!(moving.moving_object && moving.occluder_id == Some(91));
}

#[test]
fn camera_mount_truth_matches_footprints_and_wall_sides() {
    for seed in 0..64 {
        let scene = yard3d(seed);
        for camera in &scene.cameras {
            let position = camera.camera.1;
            match camera.mount {
                CameraMountTruth::OnWall { structure, side } => {
                    let wall = scene.structures.iter().find(|s| s.id == structure).unwrap();
                    let a = wall.points[0];
                    let b = wall.points[1];
                    assert!(distance_to_segment(position, a, b) < 0.5, "seed {seed}");
                    assert_eq!(side_of_line(position, a, b), Some(side), "seed {seed}");
                }
                CameraMountTruth::Indoor => {
                    let building = scene.structures.iter().find(|s| s.building).unwrap();
                    assert!(
                        Polygon {
                            points: building.points.clone()
                        }
                        .contains(position)
                    );
                    assert!(camera.looks_outward);
                    let yaw = camera.camera.2;
                    let outside = [
                        position[0] + yaw.sin() * 10.0,
                        position[1] + yaw.cos() * 10.0,
                    ];
                    assert!(
                        !Polygon {
                            points: building.points.clone()
                        }
                        .contains(outside),
                        "seed {seed}"
                    );
                }
                CameraMountTruth::Outdoor => {
                    assert!(
                        scene.structures.iter().filter(|s| s.building).all(|s| {
                            !Polygon {
                                points: s.points.clone(),
                            }
                            .contains(position)
                        }),
                        "seed {seed}"
                    );
                }
                CameraMountTruth::Unknown => {}
            }
        }
    }
    assert!((0..100).any(|seed| {
        build_yard3d(seed)
            .cameras
            .iter()
            .any(|camera| camera.mount == CameraMountTruth::Unknown)
    }));
}

#[test]
fn ground_mask_pixels_are_projection_of_world_edges() {
    let scene = yard3d(4);
    for edge in &scene.ground_mask_edges {
        let (lens, position, yaw) = scene.cameras[edge.camera].camera;
        for n in 0..2 {
            let d = [
                edge.world[n][0] - position[0],
                edge.world[n][1] - position[1],
            ];
            let local = [
                d[0] * yaw.cos() - d[1] * yaw.sin(),
                d[0] * yaw.sin() + d[1] * yaw.cos(),
            ];
            let pixel = lens.ground_to_image(local).expect("edge projects");
            assert!((pixel[0] - edge.pixels[n][0]).abs() < 0.01);
            assert!((pixel[1] - edge.pixels[n][1]).abs() < 0.01);
        }
    }
}

#[test]
fn hard_cases_are_present_in_observation_data() {
    let scene = yard3d(22);
    assert!(scene.cameras.iter().any(|c| !c.wall_cue_visible));
    assert!(
        scene
            .occluders
            .iter()
            .any(|o| o.kind == OccluderKind::FoliageLike)
    );
    assert!(
        scene
            .tracks
            .iter()
            .any(|t| t.missed_detection.iter().any(|m| *m))
    );
    assert!(scene.tracks.iter().any(|t| t.id == 91 && t.moving_object));
    assert!(scene.ground_mask_edges.len() > 1);
    assert!(
        scene
            .ground_mask_edges
            .iter()
            .any(|edge| edge.world != edge.reference_world)
    );
    assert!(scene.hard_cases.contains(&HardCase::NoWall));
    assert!(scene.hard_cases.contains(&HardCase::FoliageClutter));
    assert!(scene.hard_cases.contains(&HardCase::MissedDetection));
    assert!(
        scene
            .hard_cases
            .contains(&HardCase::MovingObjectFalseOccluder)
    );
    assert!(scene.hard_cases.contains(&HardCase::ViewDisagreement));
}

#[test]
fn panorama_edges_are_bearings_to_structure_corners() {
    let scene = yard3d(7);
    for edge in &scene.panorama_edges {
        let position = scene.cameras[edge.camera].camera.1;
        let bearing = (edge.corner[0] - position[0])
            .atan2(edge.corner[1] - position[1])
            .to_degrees()
            .rem_euclid(360.0);
        assert!((bearing - edge.site_yaw_deg).abs() < 1e-4);
        assert!((0.0..360.0).contains(&edge.site_yaw_deg));
        assert!((0.0..360.0).contains(&edge.relative_yaw_deg));
    }
}

fn distance_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len_sq = d[0] * d[0] + d[1] * d[1];
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len_sq).clamp(0.0, 1.0);
    (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
}

fn side_of_line(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> Option<TruthSide> {
    let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    if cross > 0.0 {
        Some(TruthSide::Left)
    } else if cross < 0.0 {
        Some(TruthSide::Right)
    } else {
        None
    }
}
