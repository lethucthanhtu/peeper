//! Seeded synthetic 2.5D yard fixtures, including geometry and observation truth.

mod observations;
mod schema;
mod structures;
#[cfg(test)]
mod tests;
mod tracks;

use super::rng::Rng;
use super::yard::yard;

pub use schema::{
    CameraMountTruth, CameraTruth, GroundMaskEdge, HardCase, OccluderKind, OccluderTruth,
    PanoramaEdge, PersonPointTruth, PersonTrackTruth, StructureTruth, TruthSide, Yard3d,
};

/// Builds a seeded synthetic yard without changing the legacy `yard(seed)` output.
pub fn yard3d(seed: u64) -> Yard3d {
    let yard = yard(seed);
    let mut rng = Rng::new(seed ^ 0x3D71_A2D0);
    let (structures, mut cameras, solid, foliage, moving) =
        structures::make_structures(&mut rng, &yard);
    let (ground, ground_slope) = make_ground(&mut rng);
    let tracks = tracks::make_tracks(&mut rng, &cameras, &solid, &moving, ground_slope);
    let occluders = vec![solid, foliage, moving];
    let ground_mask_edges = observations::make_ground_masks(&cameras);
    let panorama_edges = observations::make_panorama_edges(&cameras, &structures, &occluders);
    observations::set_wall_cues(&mut cameras, &structures, &occluders);
    let hard_cases = derive_hard_cases(&cameras, &occluders, &tracks, &ground_mask_edges);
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

fn derive_hard_cases(
    cameras: &[CameraTruth],
    occluders: &[OccluderTruth],
    tracks: &[PersonTrackTruth],
    masks: &[GroundMaskEdge],
) -> Vec<HardCase> {
    let mut cases = Vec::new();
    if cameras.iter().any(|camera| !camera.wall_cue_visible) {
        cases.push(HardCase::NoWall);
    }
    if occluders
        .iter()
        .any(|object| object.kind == OccluderKind::FoliageLike)
    {
        cases.push(HardCase::FoliageClutter);
    }
    if tracks
        .iter()
        .any(|track| track.missed_detection.iter().any(|missed| *missed))
    {
        cases.push(HardCase::MissedDetection);
    }
    if tracks.iter().any(|track| {
        track.moving_object
            && track.occluder_id.is_some_and(|id| {
                occluders.iter().any(|object| {
                    object.id == id
                        && object.kind == OccluderKind::MovingObject
                        && track.points.windows(2).any(|pair| {
                            object.footprint.blocks(
                                [pair[0].foot[0], pair[0].foot[1]],
                                [pair[1].foot[0], pair[1].foot[1]],
                            )
                        })
                })
            })
    }) {
        cases.push(HardCase::MovingObjectFalseOccluder);
    }
    if masks.iter().any(|a| {
        masks
            .iter()
            .any(|b| a.boundary_id == b.boundary_id && a.camera != b.camera && a.world != b.world)
    }) {
        cases.push(HardCase::ViewDisagreement);
    }
    cases
}
