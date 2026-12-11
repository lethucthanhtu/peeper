//! Truth and observation invariants of the generated 2.5D yard.

use super::super::geom::Polygon;
use super::schema::{CameraMountTruth, HardCase, OccluderKind, TruthSide};
use super::yard3d as build_yard3d;

#[test]
fn yard3d_is_deterministic_for_seed() {
    assert_eq!(build_yard3d(17), build_yard3d(17));
    assert_ne!(build_yard3d(17), build_yard3d(18));
}

#[test]
fn structures_occluders_and_tracks_vary_by_seed() {
    let pose = super::super::yard::yard(1);
    let mut rng_a = super::super::rng::Rng::new(1);
    let mut rng_b = super::super::rng::Rng::new(2);
    let a = super::structures::make_structures(&mut rng_a, &pose).0;
    let b = super::structures::make_structures(&mut rng_b, &pose).0;
    let building_dimensions = |structures: &[super::StructureTruth]| {
        let building = structures.iter().find(|s| s.building).unwrap();
        [
            distance(building.points[0], building.points[1]),
            distance(building.points[1], building.points[2]),
        ]
    };
    assert_ne!(building_dimensions(&a), building_dimensions(&b));
}

#[test]
fn camera_truth_maps_to_original_yard_camera_and_unknown_mount_is_present() {
    for seed in 0..64 {
        let scene = build_yard3d(seed);
        for camera in &scene.cameras {
            if let Some(index) = camera.yard_camera_index {
                assert_eq!(
                    Some(&camera.camera),
                    scene.yard.cameras.get(index),
                    "seed {seed}"
                );
            } else {
                assert!(
                    matches!(camera.mount, CameraMountTruth::Indoor),
                    "seed {seed}"
                );
            }
        }
        for (index, camera) in scene.yard.cameras.iter().enumerate() {
            assert!(
                scene.cameras.iter().any(|truth| {
                    truth.yard_camera_index == Some(index) && &truth.camera == camera
                }),
                "yard camera {index} has no truth mapping for seed {seed}"
            );
        }
        assert!(scene.cameras.iter().any(|camera| {
            camera.yard_camera_index.is_some() && camera.mount == CameraMountTruth::Unknown
        }));
    }
}

#[test]
fn person_tracks_stop_before_solid_and_the_moving_track_moves() {
    for seed in 0..64 {
        let scene = build_yard3d(seed);
        let solids: Vec<_> = scene
            .occluders
            .iter()
            .filter(|o| o.kind == OccluderKind::Solid)
            .collect();
        assert!(
            solids
                .iter()
                .all(|solid| { solid.height_m[0] == 0.0 && solid.height_m[1] >= 1.7 }),
            "seed {seed}"
        );
        let moving = scene.occluders.iter().find(|o| o.id == 91).unwrap();
        let foliage = scene
            .occluders
            .iter()
            .find(|o| o.kind == OccluderKind::FoliageLike)
            .unwrap();
        assert!(
            solids
                .iter()
                .all(|solid| !polygons_overlap(&solid.footprint, &moving.footprint)),
            "moving object overlaps solid for seed {seed}"
        );
        assert!(
            !polygons_overlap(&foliage.footprint, &moving.footprint),
            "foliage overlaps moving object for seed {seed}"
        );
        for track in scene.tracks.iter().filter(|t| !t.moving_object) {
            assert!(
                track.points.iter().all(|point| solids
                    .iter()
                    .all(|solid| { !solid.footprint.contains([point.foot[0], point.foot[1]]) })),
                "seed {seed}, track {}",
                track.id
            );
        }
        let solid = solids[0];
        assert!(
            scene
                .tracks
                .iter()
                .filter(|track| !track.moving_object)
                .any(|track| {
                    let endpoint = track.points.last().unwrap().foot;
                    solid.footprint.blocks(
                        scene.cameras[track.camera].camera.1,
                        [endpoint[0], endpoint[1]],
                    )
                }),
            "no person endpoint is hidden by the solid for seed {seed}"
        );
        let moving_track = scene.tracks.iter().find(|track| track.id == 91).unwrap();
        let moving = scene
            .occluders
            .iter()
            .find(|object| object.id == 91)
            .unwrap();
        assert!(
            moving_track.points.windows(2).any(|pair| {
                moving.footprint.blocks(
                    [pair[0].foot[0], pair[0].foot[1]],
                    [pair[1].foot[0], pair[1].foot[1]],
                )
            }),
            "moving track does not cross its false-occluder footprint for seed {seed}"
        );
    }
    let scene = build_yard3d(8);
    for track in scene.tracks.iter().filter(|track| !track.moving_object) {
        let endpoint = track.points.last().expect("track has final sample").foot;
        let occluder = scene
            .occluders
            .iter()
            .find(|o| Some(o.id) == track.occluder_id)
            .expect("cutoff names an occluder");
        assert!(!occluder.footprint.contains([endpoint[0], endpoint[1]]));
        assert!(
            occluder.footprint.blocks(
                scene.cameras[track.camera].camera.1,
                [endpoint[0], endpoint[1]]
            ),
            "track {} endpoint is not hidden by its occluder",
            track.id
        );
        assert!(track.points.iter().all(|p| p.head[2] > p.foot[2]));
    }
    let moving = scene.tracks.iter().find(|t| t.id == 91).unwrap();
    assert!(moving.moving_object && moving.occluder_id == Some(91));
    assert_ne!(
        moving.points.first().unwrap().foot,
        moving.points.last().unwrap().foot
    );
    let moving_occluder = scene.occluders.iter().find(|o| o.id == 91).unwrap();
    assert!(
        !moving_occluder.footprint.contains([
            moving.points.first().unwrap().foot[0],
            moving.points.first().unwrap().foot[1]
        ]) && !moving_occluder.footprint.contains([
            moving.points.last().unwrap().foot[0],
            moving.points.last().unwrap().foot[1]
        ])
    );
    let solid = scene
        .occluders
        .iter()
        .find(|o| o.kind == OccluderKind::Solid)
        .unwrap();
    assert!(!polygons_overlap(
        &solid.footprint,
        &moving_occluder.footprint
    ));
    assert_eq!(solid.height_m[0], 0.0);
    assert!(solid.height_m[1] >= 1.7);
}

#[test]
fn view_disagreement_is_generated_for_every_seed() {
    for seed in 0..64 {
        let scene = build_yard3d(seed);
        assert!(
            scene.hard_cases.contains(&HardCase::ViewDisagreement),
            "missing ViewDisagreement for seed {seed}"
        );
        assert!(
            scene.ground_mask_edges.iter().any(|a| {
                scene.ground_mask_edges.iter().any(|b| {
                    a.boundary_id == b.boundary_id && a.camera != b.camera && a.world != b.world
                })
            }),
            "no shared-boundary disagreement for seed {seed}"
        );
    }
}

#[test]
fn moving_false_occluder_case_requires_a_track_crossing() {
    for seed in 0..64 {
        let scene = build_yard3d(seed);
        let object = scene
            .occluders
            .iter()
            .find(|object| object.id == 91)
            .unwrap();
        let track = scene.tracks.iter().find(|track| track.id == 91).unwrap();
        let crossed = track.points.windows(2).any(|pair| {
            object.footprint.blocks(
                [pair[0].foot[0], pair[0].foot[1]],
                [pair[1].foot[0], pair[1].foot[1]],
            )
        });
        assert!(
            crossed,
            "moving track does not cross its footprint for seed {seed}"
        );
        assert!(
            scene
                .hard_cases
                .contains(&HardCase::MovingObjectFalseOccluder),
            "crossing did not derive the hard case for seed {seed}"
        );
    }
}

#[test]
fn camera_mount_truth_matches_footprints_and_wall_sides() {
    for seed in 0..64 {
        let scene = build_yard3d(seed);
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
}

#[test]
fn ground_mask_pixels_are_projection_of_world_edges() {
    let scene = build_yard3d(4);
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
    let scene = build_yard3d(22);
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
    let shared: Vec<_> = scene
        .ground_mask_edges
        .iter()
        .filter(|edge| edge.boundary_id == 1)
        .collect();
    assert!(shared.len() >= 2);
    assert!(shared.iter().any(|edge| edge.world != edge.reference_world));
    assert_ne!(shared[0].world, shared[1].world);
    assert_eq!(shared[0].reference_world, shared[1].reference_world);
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
    for seed in 0..64 {
        let scene = build_yard3d(seed);
        assert!(!scene.panorama_edges.is_empty(), "seed {seed}");
        for edge in &scene.panorama_edges {
            let position = scene.cameras[edge.camera].camera.1;
            let bearing = (edge.corner[0] - position[0])
                .atan2(edge.corner[1] - position[1])
                .to_degrees()
                .rem_euclid(360.0);
            assert!((bearing - edge.site_yaw_deg).abs() < 1e-4, "seed {seed}");
            let camera_yaw = scene.cameras[edge.camera].camera.2.to_degrees();
            assert!(
                (wrap_degrees(edge.site_yaw_deg - camera_yaw) - edge.relative_yaw_deg).abs() < 1e-4,
                "seed {seed}"
            );
            assert!(scene.structures.iter().any(|structure| {
                structure.id == edge.structure_id
                    && structure
                        .points
                        .iter()
                        .any(|point| distance(*point, edge.corner) < 1e-4)
            }));
            assert!(distance(position, edge.corner) <= 40.0);
            assert!(
                scene
                    .occluders
                    .iter()
                    .all(|object| { !object.footprint.blocks(position, edge.corner) })
            );
            assert!(
                scene
                    .structures
                    .iter()
                    .filter(|s| s.id != edge.structure_id)
                    .all(|other| {
                        !Polygon {
                            points: other.points.clone(),
                        }
                        .blocks(position, edge.corner)
                    })
            );
            assert!((0.0..360.0).contains(&edge.site_yaw_deg));
            assert!((0.0..360.0).contains(&edge.relative_yaw_deg));
        }
    }
}

#[test]
fn wall_cue_and_hard_cases_match_generated_evidence() {
    let scene = build_yard3d(31);
    assert_eq!(
        scene.hard_cases.contains(&HardCase::NoWall),
        scene.cameras.iter().any(|camera| !camera.wall_cue_visible)
    );
    for camera in &scene.cameras {
        let wall_visible = scene.structures.iter().filter(|s| !s.building).any(|wall| {
            wall.points.iter().any(|corner| {
                let local = super::super::geom::to_local(camera.camera.1, camera.camera.2, *corner);
                let in_frame = camera.camera.0.ground_to_image(local).is_some_and(|pixel| {
                    pixel[0] >= 0.0
                        && pixel[0] < camera.camera.0.cx * 2.0
                        && pixel[1] >= 0.0
                        && pixel[1] < camera.camera.0.cy * 2.0
                });
                let unobstructed = scene
                    .structures
                    .iter()
                    .filter(|other| other.id != wall.id)
                    .all(|other| {
                        !Polygon {
                            points: other.points.clone(),
                        }
                        .blocks(camera.camera.1, *corner)
                    })
                    && scene
                        .occluders
                        .iter()
                        .all(|object| !object.footprint.blocks(camera.camera.1, *corner));
                in_frame && unobstructed
            })
        });
        assert_eq!(camera.wall_cue_visible, wall_visible);
    }
    let on_wall = scene
        .cameras
        .iter()
        .find(|camera| matches!(camera.mount, CameraMountTruth::OnWall { .. }))
        .unwrap();
    let CameraMountTruth::OnWall { structure, .. } = on_wall.mount else {
        unreachable!()
    };
    assert!(
        scene
            .structures
            .iter()
            .find(|s| s.id == structure)
            .unwrap()
            .height_m[1]
            >= on_wall.height_m
    );
    assert_eq!(
        scene.hard_cases.contains(&HardCase::FoliageClutter),
        scene
            .occluders
            .iter()
            .any(|o| o.kind == OccluderKind::FoliageLike)
    );
    assert_eq!(
        scene.hard_cases.contains(&HardCase::MissedDetection),
        scene
            .tracks
            .iter()
            .any(|t| t.missed_detection.iter().any(|missed| *missed))
    );
    assert_eq!(
        scene
            .hard_cases
            .contains(&HardCase::MovingObjectFalseOccluder),
        scene
            .tracks
            .iter()
            .any(|t| t.id == 91 && t.moving_object && t.occluder_id == Some(91))
    );
    assert_eq!(
        scene.hard_cases.contains(&HardCase::ViewDisagreement),
        scene
            .ground_mask_edges
            .iter()
            .any(|a| scene.ground_mask_edges.iter().any(|b| {
                a.boundary_id == b.boundary_id && a.camera != b.camera && a.world != b.world
            }))
    );
}

#[test]
fn building_does_not_overlap_the_walking_route_or_other_site_geometry() {
    for seed in 0..64 {
        let scene = build_yard3d(seed);
        let building = scene.structures.iter().find(|s| s.building).unwrap();
        let footprint = Polygon {
            points: building.points.clone(),
        };
        assert!(
            scene.yard.route.windows(2).all(|leg| {
                !footprint.blocks(leg[0], leg[1])
                    && !footprint.contains(leg[0])
                    && !footprint.contains(leg[1])
            }),
            "building overlaps route for seed {seed}"
        );
        assert!(
            scene
                .yard
                .obstacles
                .iter()
                .all(|obstacle| !polygons_overlap(&footprint, obstacle)),
            "building overlaps parked car for seed {seed}"
        );
        let wall = scene.structures.iter().find(|s| !s.building).unwrap();
        assert!(!polygons_overlap(
            &footprint,
            &Polygon {
                points: wall.points.clone()
            }
        ));
    }
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn polygons_overlap(a: &Polygon, b: &Polygon) -> bool {
    a.points.iter().any(|p| b.contains(*p))
        || b.points.iter().any(|p| a.contains(*p))
        || a.points.iter().enumerate().any(|(index, start)| {
            let end = a.points[(index + 1) % a.points.len()];
            b.blocks(*start, end)
        })
}

fn wrap_degrees(degrees: f32) -> f32 {
    degrees.rem_euclid(360.0)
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
