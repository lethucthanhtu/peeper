//! The perception adapter: the truth of a yard as the cues a real detector would report.

use super::cutoffs::{add_clutter_cutoffs, add_wall_cutoffs};
use super::faces::add_structure_cues;
use super::people::camera_cue;
use super::rng::Rng;
use super::scene::Scene;
use crate::cues::{CueSet, GroundEdge, PanoramaCue};
use crate::synth::{Yard3d, yard3d};

/// Noise on the ends of a lone lawn boundary, metres.
const LAWN_SIGMA_M: f32 = 0.15;
/// First boundary id of the lawn boundaries; lower ids belong to the shared yard boundary.
const LAWN_FIRST_ID: u32 = 100;

// One stream per purpose, so the scene with and without structures shares its camera and
// clutter cues exactly.
const CAMERAS: u64 = 0xC0DE_0001;
const STRUCTURES: u64 = 0xC0DE_0002;
const WALL_CUTOFFS: u64 = 0xC0DE_0003;
const CLUTTER: u64 = 0xC0DE_0004;
const LAWNS: u64 = 0xC0DE_0005;

/// The cues of `y` for `seed`: camera cues, wall and building evidence, and clutter.
pub(super) fn cues_from_yard(y: &Yard3d, seed: u64) -> CueSet {
    build(y, seed, true)
}

/// The same scene as `yard3d(seed)` without any wall or building evidence: camera cues, panorama,
/// clutter, the moving object, frame exits and lone lawn boundaries only.
pub(super) fn cues_no_structure(seed: u64) -> CueSet {
    build(&yard3d(seed), seed, false)
}

fn build(y: &Yard3d, seed: u64, with_structures: bool) -> CueSet {
    let scene = Scene::new(y);
    let mut cues = CueSet::default();
    let mut rng = Rng::new(seed, CAMERAS);
    for i in scene.cameras() {
        cues.cameras.push(camera_cue(&scene, i, &mut rng));
    }
    if with_structures {
        add_structure_cues(&scene, &mut Rng::new(seed, STRUCTURES), &mut cues);
        add_wall_cutoffs(&scene, &mut Rng::new(seed, WALL_CUTOFFS), &mut cues);
    }
    add_clutter_cutoffs(&scene, &mut Rng::new(seed, CLUTTER), &mut cues);
    add_lawn_edges(&scene, &mut Rng::new(seed, LAWNS), &mut cues);
    add_panorama(&scene, &mut cues);
    cues
}

/// One lone lawn boundary per camera: a ground-mask edge no other cue backs up.
fn add_lawn_edges(scene: &Scene, rng: &mut Rng, cues: &mut CueSet) {
    let cameras = scene.cameras();
    for e in scene
        .y
        .ground_mask_edges
        .iter()
        .filter(|e| e.boundary_id >= LAWN_FIRST_ID && cameras.contains(&e.camera))
    {
        cues.ground_edges.push(GroundEdge {
            camera: e.camera as u32,
            ends: e.world.map(|p| rng.jitter(p, LAWN_SIGMA_M)),
            sigma_m: LAWN_SIGMA_M,
        });
    }
}

/// Panorama bearings of the site cameras: the site yaw of the edge, exact.
fn add_panorama(scene: &Scene, cues: &mut CueSet) {
    let cameras = scene.cameras();
    for e in scene
        .y
        .panorama_edges
        .iter()
        .filter(|e| cameras.contains(&e.camera))
    {
        cues.panorama.push(PanoramaCue {
            camera: e.camera as u32,
            bearing_rad: e.site_yaw_deg.to_radians(),
            strength: e.strength,
        });
    }
}
