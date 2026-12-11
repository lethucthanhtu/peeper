//! Deterministic 2.5D synthetic yard and explicit geometry/evidence truth.

use super::yard::yard;
use super::{Yard, YardCamera};

/// A known extruded wall or building in site metres.
#[derive(Clone, Debug, PartialEq)]
pub struct StructureTruth {
    /// Stable structure key.
    pub id: u32,
    /// `true` for a closed building footprint, false for an open wall.
    pub building: bool,
    /// Ground-plane outline in site metres.
    pub points: Vec<[f32; 2]>,
    /// Minimum and maximum supported height in metres.
    pub height_m: [f32; 2],
}

/// Camera mounting truth in the vocabulary of `camdeck_sitemap::Mount`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraMountTruth {
    /// Indoors within a building footprint.
    Indoor,
    /// Outdoors and not attached to a structure.
    Outdoor,
    /// Attached to a structure on a named side.
    OnWall { structure: u32, side: TruthSide },
}

/// Side of an outline when traversed in point order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TruthSide {
    /// Left side.
    Left,
    /// Right side.
    Right,
}

/// Camera pose and its known mount in the synthetic yard.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraTruth {
    /// Lens, site position and yaw, same camera as the base yard.
    pub camera: YardCamera,
    /// Lens height above local ground, metres.
    pub height_m: f32,
    /// Downward home-view tilt in degrees.
    pub tilt_deg: f32,
    /// Ground-relative mount class.
    pub mount: CameraMountTruth,
}

/// A known foot/head sample on a moving person's track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PersonPointTruth {
    /// Time since scene start, seconds.
    pub time_s: f32,
    /// Ground point at the feet, site metres.
    pub foot: [f32; 2],
    /// Head point in 3D site metres.
    pub head: [f32; 3],
}

/// Known moving-person track, including its true occluding endpoint.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonTrackTruth {
    /// Stable track identifier.
    pub id: u32,
    /// Samples before the occlusion.
    pub points: Vec<PersonPointTruth>,
    /// Structure or opaque object that hides the track.
    pub occluder_id: u32,
    /// Whether the detector misses a sample in this track.
    pub missed_detection: Vec<bool>,
}

/// A ground-mask boundary with its exact world edge.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundMaskEdge {
    /// Camera index.
    pub camera: usize,
    /// Pixel edge endpoints.
    pub pixels: [[f32; 2]; 2],
    /// Exact ground edge endpoints in site metres.
    pub world: [[f32; 2]; 2],
}

/// A panorama structural edge whose yaw remains absolute truth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanoramaEdge {
    /// Camera index.
    pub camera: usize,
    /// Relative PTZ yaw in degrees.
    pub relative_yaw_deg: f32,
    /// Absolute site yaw in degrees.
    pub site_yaw_deg: f32,
    /// Edge strength in `[0, 1]`.
    pub strength: f32,
}

/// Extended synthetic site with geometry, camera pose, and deliberately imperfect observations.
#[derive(Clone, Debug, PartialEq)]
pub struct Yard3d {
    /// Existing 2D yard observations and truth.
    pub yard: Yard,
    /// Known terrain samples `(x, y, z)` in metres.
    pub ground: Vec<[f32; 3]>,
    /// Walls and buildings with bounded heights.
    pub structures: Vec<StructureTruth>,
    /// Camera mounting and orientation truth.
    pub cameras: Vec<CameraTruth>,
    /// Opaque non-structural clutter with stable ids and bounded heights.
    pub opaque_occluders: Vec<StructureTruth>,
    /// Tracks with known feet, heads, dropout pattern and cut-off occluder.
    pub tracks: Vec<PersonTrackTruth>,
    /// Ground-mask boundaries, including disagreement between views.
    pub ground_mask_edges: Vec<GroundMaskEdge>,
    /// PTZ panorama edge observations.
    pub panorama_edges: Vec<PanoramaEdge>,
    /// Track endings caused by motion/frame exit rather than static structure.
    pub moving_object_false_occluder_ids: Vec<u32>,
    /// Evidence traps represented by this scene.
    pub hard_cases: Vec<HardCase>,
}

/// Deliberate ambiguity or failure mode in generated observations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardCase {
    /// A camera view without a wall cue.
    NoWall,
    /// Foliage-like clutter that must not be promoted to a building.
    FoliageClutter,
    /// A person sample intentionally omitted by the detector.
    MissedDetection,
    /// A moving object ends a track without being a static occluder.
    MovingObjectFalseOccluder,
    /// Independent views report different ground-mask edges.
    ViewDisagreement,
}

/// Builds a deterministic 3D truth scene without changing the legacy `yard(seed)` generator.
pub fn yard3d(seed: u64) -> Yard3d {
    let yard = yard(seed);
    let terrain = (seed % 7) as f32 * 0.03;
    let (_, origin, yaw) = yard.cameras[0];
    let forward = [yaw.sin(), yaw.cos()];
    let right = [yaw.cos(), -yaw.sin()];
    let point = |along: f32, across: f32| {
        [
            origin[0] + forward[0] * along + right[0] * across,
            origin[1] + forward[1] * along + right[1] * across,
        ]
    };
    let structures = vec![
        StructureTruth {
            id: 1,
            building: true,
            points: vec![
                point(8.0, 4.0),
                point(14.0, 4.0),
                point(14.0, 10.0),
                point(8.0, 10.0),
            ],
            height_m: [3.2, 4.4],
        },
        StructureTruth {
            id: 2,
            building: false,
            points: vec![point(5.0, -5.0), point(5.0, 5.0)],
            height_m: [1.8, 2.2],
        },
    ];
    let cameras = yard
        .cameras
        .iter()
        .enumerate()
        .map(|(i, camera)| CameraTruth {
            camera: *camera,
            height_m: camera.0.height_m,
            tilt_deg: camera.0.tilt_rad.to_degrees(),
            mount: match i % 3 {
                0 => CameraMountTruth::Outdoor,
                1 => CameraMountTruth::OnWall {
                    structure: 2,
                    side: TruthSide::Left,
                },
                _ => CameraMountTruth::Indoor,
            },
        })
        .collect();
    let mut tracks = Vec::new();
    for id in 0..3 {
        let occluder_id = if id == 2 { 90 } else { 2 };
        let points = (0..6)
            .map(|step| {
                let along = 1.0 + step as f32 * 0.6;
                let foot = point(along, -1.0 + id as f32);
                PersonPointTruth {
                    time_s: step as f32 * 0.5,
                    foot,
                    head: [foot[0], foot[1], 1.7],
                }
            })
            .collect();
        tracks.push(PersonTrackTruth {
            id,
            points,
            occluder_id,
            missed_detection: vec![false, false, id == 1, false, false, false],
        });
    }
    Yard3d {
        ground: vec![
            [0.0, 0.0, terrain],
            [8.0, 0.0, terrain],
            [0.0, 8.0, terrain + 0.2],
            [8.0, 8.0, terrain + 0.2],
            [16.0, 8.0, terrain + 0.4],
            [16.0, 16.0, terrain + 0.6],
        ],
        structures,
        cameras,
        opaque_occluders: vec![StructureTruth {
            id: 90,
            building: false,
            points: vec![
                point(4.0, 2.0),
                point(5.0, 2.0),
                point(5.0, 3.0),
                point(4.0, 3.0),
            ],
            height_m: [1.2, 2.0],
        }],
        tracks,
        ground_mask_edges: yard
            .cameras
            .iter()
            .enumerate()
            .map(|(i, _)| GroundMaskEdge {
                camera: i,
                pixels: [[100.0, 500.0], [1180.0, 500.0]],
                world: [
                    point(6.0 + i as f32 * 0.25, -8.0),
                    point(6.0 + i as f32 * 0.25, 8.0),
                ],
            })
            .collect(),
        panorama_edges: yard
            .cameras
            .iter()
            .enumerate()
            .flat_map(|(i, camera)| {
                let site_yaw = camera.2.to_degrees();
                [-45.0, 0.0, 45.0]
                    .into_iter()
                    .map(move |relative| PanoramaEdge {
                        camera: i,
                        relative_yaw_deg: relative,
                        site_yaw_deg: site_yaw + relative,
                        strength: if i == 0 && relative == 45.0 {
                            0.35
                        } else {
                            0.9
                        },
                    })
            })
            .collect(),
        moving_object_false_occluder_ids: vec![91],
        hard_cases: vec![
            HardCase::NoWall,
            HardCase::FoliageClutter,
            HardCase::MissedDetection,
            HardCase::MovingObjectFalseOccluder,
            HardCase::ViewDisagreement,
        ],
        yard,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yard3d_is_deterministic_for_seed() {
        assert_eq!(yard3d(17), yard3d(17));
        assert_ne!(yard3d(17), yard3d(18));
    }

    #[test]
    fn wall_and_building_truth_is_known() {
        let scene = yard3d(3);
        assert!(
            scene
                .structures
                .iter()
                .any(|s| s.building && s.height_m[1] > s.height_m[0])
        );
        assert!(
            scene
                .structures
                .iter()
                .any(|s| !s.building && s.points.len() == 2)
        );
        assert!(
            scene
                .cameras
                .iter()
                .any(|c| matches!(c.mount, CameraMountTruth::OnWall { .. }))
        );
        assert!(
            scene
                .cameras
                .iter()
                .any(|c| c.height_m > 0.0 && c.tilt_deg > 0.0)
        );
    }

    #[test]
    fn person_tracks_end_at_known_occluders() {
        let scene = yard3d(8);
        assert!(scene.tracks.iter().all(|track| {
            !track.points.is_empty()
                && track.points.len() == track.missed_detection.len()
                && (scene.structures.iter().any(|s| s.id == track.occluder_id)
                    || scene
                        .opaque_occluders
                        .iter()
                        .any(|s| s.id == track.occluder_id))
                && track
                    .points
                    .iter()
                    .all(|p| (p.head[2] - 1.7).abs() < f32::EPSILON)
        }));
        assert!(
            scene
                .tracks
                .iter()
                .any(|t| t.missed_detection.iter().any(|m| *m))
        );
        assert!(scene.moving_object_false_occluder_ids.contains(&91));
    }

    #[test]
    fn ground_masks_have_known_edges() {
        let scene = yard3d(2);
        assert!(!scene.ground.is_empty());
        assert_eq!(scene.ground_mask_edges.len(), scene.yard.cameras.len());
        assert!(
            scene
                .ground_mask_edges
                .iter()
                .all(|e| e.world[0] != e.world[1])
        );
        assert!(
            scene
                .ground_mask_edges
                .iter()
                .any(|e| e.world[0][1] != scene.ground_mask_edges[0].world[0][1])
        );
    }

    #[test]
    fn panorama_edges_preserve_yaw_truth() {
        let scene = yard3d(5);
        for edge in &scene.panorama_edges {
            let camera = scene.cameras[edge.camera].camera.2.to_degrees();
            assert!((edge.site_yaw_deg - (camera + edge.relative_yaw_deg)).abs() < 1e-4);
        }
        assert!(scene.hard_cases.contains(&HardCase::NoWall));
        assert!(scene.hard_cases.contains(&HardCase::FoliageClutter));
        assert!(scene.hard_cases.contains(&HardCase::ViewDisagreement));
    }
}
