//! Truth schema and seeded generator for the synthetic 2.5D yard.

use core::f32::consts::TAU;

use super::super::geom::{Polygon, forward, offset, right};
use super::super::rng::Rng;
use super::super::yard::{Yard, YardCamera, yard};

const GEOMETRY_STREAM: u64 = 0x3D71_A2D0;

/// A known extruded structure footprint in site metres.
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

/// Kind of a known opaque object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OccluderKind {
    /// A fixed, solid object.
    Solid,
    /// Foliage-like clutter that must not be treated as a building.
    FoliageLike,
    /// A moving object that can create a false track cutoff.
    MovingObject,
}

/// An opaque object with a stable identity and geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct OccluderTruth {
    /// Stable object key.
    pub id: u32,
    /// Classification that distinguishes clutter from structures.
    pub kind: OccluderKind,
    /// Ground footprint in site metres.
    pub footprint: Polygon,
    /// Height range in metres.
    pub height_m: [f32; 2],
}

/// Mount class expressed independently of the sitemap crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraMountTruth {
    /// Indoors within a building.
    Indoor,
    /// Outdoors and not attached to a known structure.
    Outdoor,
    /// Attached to a wall on a given side.
    OnWall { structure: u32, side: TruthSide },
    /// Evidence does not identify a mount.
    Unknown,
}

/// Side of an outline when traversed in point order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TruthSide {
    /// To the left of the outline direction.
    Left,
    /// To the right of the outline direction.
    Right,
}

/// A camera pose and mounting truth.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraTruth {
    /// Lens, world position and heading, in the same convention as [`YardCamera`].
    pub camera: YardCamera,
    /// Lens height above local ground, metres.
    pub height_m: f32,
    /// Downward home-view tilt from horizontal, degrees.
    pub tilt_deg: f32,
    /// Ground-relative mounting truth.
    pub mount: CameraMountTruth,
    /// Whether this view contains an observable wall cue.
    pub wall_cue_visible: bool,
    /// True when an indoor camera's home heading points toward the building boundary.
    pub looks_outward: bool,
}

/// One known foot/head sample on a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PersonPointTruth {
    /// Time since scene start, seconds.
    pub time_s: f32,
    /// Ground point at the feet, site metres.
    pub foot: [f32; 3],
    /// Head position in site metres and height.
    pub head: [f32; 3],
}

/// A known track with an endpoint occluder or an explicit frame/motion exit.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonTrackTruth {
    /// Stable track id.
    pub id: u32,
    /// Camera that observed the track.
    pub camera: usize,
    /// Ordered foot/head samples.
    pub points: Vec<PersonPointTruth>,
    /// Static or moving object responsible for the observed cutoff, if any.
    pub occluder_id: Option<u32>,
    /// Detector dropouts aligned with `points`.
    pub missed_detection: Vec<bool>,
    /// True for an independently moving object rather than a person.
    pub moving_object: bool,
}

/// Ground-mask image edge and its exact corresponding ground-plane points.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundMaskEdge {
    /// Camera index.
    pub camera: usize,
    /// Projected pixel endpoints.
    pub pixels: [[f32; 2]; 2],
    /// Site-coordinate ground endpoints.
    pub world: [[f32; 2]; 2],
    /// Unperturbed site-coordinate endpoints for this view.
    pub reference_world: [[f32; 2]; 2],
}

/// A panorama structural corner observation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanoramaEdge {
    /// Camera index.
    pub camera: usize,
    /// Relative PTZ yaw from the camera's home heading, degrees in `[0, 360)`.
    pub relative_yaw_deg: f32,
    /// Absolute site bearing to the observed structure corner, degrees in `[0, 360)`.
    pub site_yaw_deg: f32,
    /// Corner position that generated the observation.
    pub corner: [f32; 2],
    /// Edge strength in `[0, 1]`.
    pub strength: f32,
}

/// A deliberate ambiguity or failure mode encoded in the observations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardCase {
    /// At least one camera has no wall cue in its view.
    NoWall,
    /// Foliage-like clutter is present as an opaque non-structure.
    FoliageClutter,
    /// A person detection is intentionally missed.
    MissedDetection,
    /// A track ends at the moving-object occluder, not a static structure.
    MovingObjectFalseOccluder,
    /// Ground boundaries disagree across camera views.
    ViewDisagreement,
}

/// Deterministic 2.5D site fixture with geometry and deliberately imperfect observations.
#[derive(Clone, Debug, PartialEq)]
pub struct Yard3d {
    /// Existing synthetic yard and its unchanged 2D truth.
    pub yard: Yard,
    /// Ground samples `(x, y, z)` in site metres.
    pub ground: Vec<[f32; 3]>,
    /// Known walls and buildings with height bounds.
    pub structures: Vec<StructureTruth>,
    /// Cameras with pose and mount truth.
    pub cameras: Vec<CameraTruth>,
    /// Opaque objects, including foliage and a moving false occluder.
    pub occluders: Vec<OccluderTruth>,
    /// Known person and moving-object tracks.
    pub tracks: Vec<PersonTrackTruth>,
    /// Ground-mask edges with image/world correspondences.
    pub ground_mask_edges: Vec<GroundMaskEdge>,
    /// PTZ panorama observations tied to actual structure corners.
    pub panorama_edges: Vec<PanoramaEdge>,
    /// Hard cases encoded in the data.
    pub hard_cases: Vec<HardCase>,
}

/// Builds a seeded synthetic yard without changing the legacy `yard(seed)` output.
pub fn yard3d(seed: u64) -> Yard3d {
    let yard = yard(seed);
    let mut rng = Rng::new(seed ^ GEOMETRY_STREAM);
    let (building_w, building_d) = (rng.range(7.0, 10.0), rng.range(7.0, 10.0));
    let (_, building_center, building_yaw) = yard.cameras[1];
    let building_center = offset(
        offset(building_center, forward(building_yaw), rng.range(-1.0, 1.0)),
        right(building_yaw),
        rng.range(-1.0, 1.0),
    );
    let structures = vec![
        StructureTruth {
            id: 1,
            building: true,
            points: rectangle(building_center, building_w, building_d, building_yaw),
            height_m: {
                let min = rng.range(2.5, 4.0);
                [min, min + rng.range(0.5, 2.0)]
            },
        },
        StructureTruth {
            id: 2,
            building: false,
            points: wall_for_camera(yard.cameras[0], rng.range(0.2, 0.35)),
            height_m: {
                let min = rng.range(1.5, 2.0);
                [min, min + rng.range(0.2, 0.8)]
            },
        },
    ];
    let cameras: Vec<CameraTruth> = yard
        .cameras
        .iter()
        .enumerate()
        .map(|(i, camera)| {
            let mount = if i == 0 {
                CameraMountTruth::OnWall {
                    structure: 2,
                    side: TruthSide::Left,
                }
            } else if i == 1 {
                CameraMountTruth::Indoor
            } else if i == 2 {
                CameraMountTruth::Outdoor
            } else {
                CameraMountTruth::Unknown
            };
            CameraTruth {
                camera: *camera,
                height_m: camera.0.height_m,
                tilt_deg: camera.0.tilt_rad.to_degrees(),
                mount,
                wall_cue_visible: i == 0,
                looks_outward: i == 1,
            }
        })
        .collect();
    let wall = &structures[1];
    let wall_center = midpoint(wall.points[0], wall.points[1]);
    let yaw = yard.cameras[0].2;
    let occ_center = offset(wall_center, forward(yaw), rng.range(4.0, 6.0));
    let width = rng.range(1.2, 2.0);
    let depth = rng.range(0.7, 1.2);
    let solid = OccluderTruth {
        id: 40,
        kind: OccluderKind::Solid,
        footprint: Polygon {
            points: rectangle(occ_center, width, depth, yaw),
        },
        height_m: [rng.range(1.0, 1.8), rng.range(2.0, 3.0)],
    };
    let foliage_center = offset(occ_center, right(yaw), rng.range(4.0, 7.0));
    let foliage = OccluderTruth {
        id: 41,
        kind: OccluderKind::FoliageLike,
        footprint: Polygon {
            points: rectangle(foliage_center, 2.0, 1.5, rng.range(0.0, TAU)),
        },
        height_m: [1.0, rng.range(2.0, 4.0)],
    };
    let moving_center = offset(occ_center, right(yaw), rng.range(-0.3, 0.3));
    let moving = OccluderTruth {
        id: 91,
        kind: OccluderKind::MovingObject,
        footprint: Polygon {
            points: rectangle(moving_center, 0.8, 0.8, yaw),
        },
        height_m: [0.8, 1.8],
    };
    let (ground, ground_slope) = make_ground(&mut rng);
    let tracks = make_tracks(&mut rng, &cameras, &solid, &moving, ground_slope);
    let occluders = vec![solid, foliage, moving];
    let ground_mask_edges = make_ground_masks(&cameras);
    let panorama_edges = make_panorama_edges(&cameras, &structures);
    let hard_cases = vec![
        HardCase::NoWall,
        HardCase::FoliageClutter,
        HardCase::MissedDetection,
        HardCase::MovingObjectFalseOccluder,
        HardCase::ViewDisagreement,
    ];
    Yard3d {
        yard,
        ground,
        structures,
        cameras,
        occluders,
        tracks,
        ground_mask_edges,
        panorama_edges,
        hard_cases,
    }
}

fn make_ground(rng: &mut Rng) -> (Vec<[f32; 3]>, [f32; 2]) {
    let x_step = rng.range(6.0, 10.0);
    let y_step = rng.range(6.0, 10.0);
    let slope_x = rng.range(-0.04, 0.04);
    let slope_y = rng.range(0.01, 0.06);
    let samples = (0..3)
        .flat_map(|x| {
            (0..3).map(move |y| {
                let x = x as f32 * x_step;
                let y = y as f32 * y_step;
                [x, y, slope_x * x + slope_y * y]
            })
        })
        .collect();
    (samples, [slope_x, slope_y])
}

fn make_tracks(
    rng: &mut Rng,
    cameras: &[CameraTruth],
    obstacle: &OccluderTruth,
    moving: &OccluderTruth,
    ground_slope: [f32; 2],
) -> Vec<PersonTrackTruth> {
    let yaw = cameras[0].camera.2;
    let start = offset(cameras[0].camera.1, forward(yaw), 2.0);
    let center = obstacle.footprint.points.iter().fold([0.0, 0.0], |sum, p| {
        [
            sum[0] + p[0] / obstacle.footprint.points.len() as f32,
            sum[1] + p[1] / obstacle.footprint.points.len() as f32,
        ]
    });
    let moving_center = moving.footprint.points.iter().fold([0.0, 0.0], |sum, p| {
        [
            sum[0] + p[0] / moving.footprint.points.len() as f32,
            sum[1] + p[1] / moving.footprint.points.len() as f32,
        ]
    });
    let mut tracks = Vec::new();
    for id in 0..3 {
        let lane = rng.range(-0.2, 0.2);
        let across = right(yaw);
        let along = forward(yaw);
        let endpoint = offset(offset(center, along, 0.9), across, lane);
        let steps = (0..4)
            .map(|i| {
                let fraction = i as f32 / 3.0;
                let foot = [
                    start[0] + (endpoint[0] - start[0]) * fraction,
                    start[1] + (endpoint[1] - start[1]) * fraction,
                ];
                PersonPointTruth {
                    time_s: i as f32 * 0.5,
                    foot: [
                        foot[0],
                        foot[1],
                        ground_slope[0] * foot[0] + ground_slope[1] * foot[1],
                    ],
                    head: [
                        foot[0],
                        foot[1],
                        ground_slope[0] * foot[0] + ground_slope[1] * foot[1] + 1.7,
                    ],
                }
            })
            .collect();
        tracks.push(PersonTrackTruth {
            id,
            camera: 0,
            points: steps,
            occluder_id: Some(40),
            missed_detection: vec![false, id == 1, false, false],
            moving_object: false,
        });
    }
    let moving_points = (0..3)
        .map(|i| {
            let foot = offset(moving_center, forward(yaw), (i as f32 - 1.0) * 0.3);
            PersonPointTruth {
                time_s: i as f32 * 0.25,
                foot: [
                    foot[0],
                    foot[1],
                    ground_slope[0] * foot[0] + ground_slope[1] * foot[1],
                ],
                head: [
                    foot[0],
                    foot[1],
                    ground_slope[0] * foot[0] + ground_slope[1] * foot[1] + 1.2,
                ],
            }
        })
        .collect();
    tracks.push(PersonTrackTruth {
        id: 91,
        camera: 0,
        points: moving_points,
        occluder_id: Some(91),
        missed_detection: vec![false; 3],
        moving_object: true,
    });
    tracks
}

fn make_ground_masks(cameras: &[CameraTruth]) -> Vec<GroundMaskEdge> {
    cameras
        .iter()
        .enumerate()
        .filter_map(|(index, truth)| {
            let (lens, position, yaw) = truth.camera;
            let displacement = if index == 1 { 0.2 } else { 0.0 };
            let local = [[-2.0 + displacement, 7.0], [2.0 + displacement, 7.0]];
            let reference_local = [[-2.0, 7.0], [2.0, 7.0]];
            let to_world = |p: [f32; 2]| {
                let f = forward(yaw);
                let r = right(yaw);
                [
                    position[0] + f[0] * p[1] + r[0] * p[0],
                    position[1] + f[1] * p[1] + r[1] * p[0],
                ]
            };
            let world = local.map(to_world);
            let reference_world = reference_local.map(to_world);
            let pixels = local.map(|p| lens.ground_to_image(p));
            let [Some(a), Some(b)] = pixels else {
                return None;
            };
            Some(GroundMaskEdge {
                camera: index,
                pixels: [a, b],
                world,
                reference_world,
            })
        })
        .collect()
}

fn make_panorama_edges(
    cameras: &[CameraTruth],
    structures: &[StructureTruth],
) -> Vec<PanoramaEdge> {
    cameras
        .iter()
        .enumerate()
        .flat_map(|(camera_id, truth)| {
            let position = truth.camera.1;
            structures.iter().flat_map(move |structure| {
                structure.points.iter().copied().map(move |corner| {
                    let dx = corner[0] - position[0];
                    let dy = corner[1] - position[1];
                    let site_yaw_deg = dx.atan2(dy).to_degrees().rem_euclid(360.0);
                    let camera_yaw = truth.camera.2.to_degrees();
                    let relative_yaw_deg = (site_yaw_deg - camera_yaw).rem_euclid(360.0);
                    PanoramaEdge {
                        camera: camera_id,
                        relative_yaw_deg,
                        site_yaw_deg,
                        corner,
                        strength: 0.85,
                    }
                })
            })
        })
        .collect()
}

fn wall_for_camera(camera: YardCamera, offset_m: f32) -> Vec<[f32; 2]> {
    let (_, position, yaw) = camera;
    let center = offset(position, right(yaw), offset_m);
    let f = forward(yaw);
    [offset(center, f, -5.0), offset(center, f, 5.0)].to_vec()
}

fn rectangle(center: [f32; 2], width: f32, depth: f32, yaw: f32) -> Vec<[f32; 2]> {
    let f = forward(yaw);
    let r = right(yaw);
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(a, b)| offset(offset(center, f, a * depth / 2.0), r, b * width / 2.0))
        .to_vec()
}

fn midpoint(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}
