//! Cut-off evidence: people hidden or clipped by a wall, and clutter that is not a structure.

use super::geom::{SEE_RANGE_M, V2, crossing, dist, inside, lerp, sub, to_world};
use super::people::image_size;
use super::rng::Rng;
use super::scene::Scene;
use crate::cues::{CueSet, Cutoff, CutoffKind};
use crate::synth::OccluderKind;

/// Noise on the ground position of a person, metres.
const PERSON_SIGMA_M: f32 = 0.25;
/// Noise on the reported hidden height of a partial cut-off, metres.
const HIDDEN_SIGMA_M: f32 = 0.05;
/// Hidden below this is not a cut-off at all, metres.
const HIDDEN_MIN_M: f32 = 0.1;
/// A partial cut-off needs the visible part to be at least this fraction of the person.
const PARTIAL_MAX_FRACTION: f32 = 0.85;
/// People walking behind the wall, inclusive range.
const WALL_PEOPLE: (usize, usize) = (3, 5);
/// Foliage cut-offs, inclusive range.
const FOLIAGE_CUTOFFS: (usize, usize) = (4, 6);
/// Track id of the independently moving object in the truth.
const MOVING_TRACK: u32 = 91;
/// Track id of the foliage track.
const FOLIAGE_TRACK: u32 = 3000;

/// How a person of height `person_m` is cut off when the body below `hidden_m` is hidden.
fn classify(hidden_m: f32, person_m: f32) -> Option<CutoffKind> {
    if hidden_m <= HIDDEN_MIN_M {
        None
    } else if hidden_m >= person_m {
        Some(CutoffKind::Vanished)
    } else if hidden_m < PARTIAL_MAX_FRACTION * person_m {
        Some(CutoffKind::Partial {
            hidden_below_m: hidden_m,
        })
    } else {
        None
    }
}

/// Cut-offs of 3 to 5 people walking 1.5 to 4 m behind the wall, seen by every camera whose
/// line to them crosses the wall.
pub(super) fn add_wall_cutoffs(scene: &Scene, rng: &mut Rng, cues: &mut CueSet) {
    let Some(wall) = scene
        .y
        .structures
        .iter()
        .find(|s| !s.building && s.points.len() >= 2)
    else {
        return;
    };
    let (a, b) = (wall.points[0], wall.points[1]);
    let len = dist(a, b).max(f32::EPSILON);
    let along = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let mid = lerp(a, b, 0.5);
    let mut normal = [along[1], -along[0]];
    // "Behind" is the side away from camera 0, the camera mounted on the wall.
    let ref_pos = scene.lens(0).0;
    let to_ref = sub(ref_pos, mid);
    if normal[0] * to_ref[0] + normal[1] * to_ref[1] > 0.0 {
        normal = [-normal[0], -normal[1]];
    }
    let count = WALL_PEOPLE.0 + rng.below(WALL_PEOPLE.1 - WALL_PEOPLE.0 + 1);
    for k in 0..count {
        let (s, d) = (rng.range(-4.0, 4.0), rng.range(1.5, 4.0));
        let person = [
            mid[0] + along[0] * s + normal[0] * d,
            mid[1] + along[1] * s + normal[1] * d,
        ];
        let height = rng.range(1.6, 1.85);
        for i in scene.cameras() {
            let (pos, hc) = scene.lens(i);
            let dp = dist(pos, person);
            let Some(t) = crossing(pos, person, a, b) else {
                continue;
            };
            if dp > SEE_RANGE_M || !scene.clear(i, person, height * 0.5, Some(wall.id)) {
                continue;
            }
            let dx = (dp * t).max(f32::EPSILON);
            let hidden = hc + (wall.height_m[1] - hc) * dp / dx + rng.normal(HIDDEN_SIGMA_M);
            let Some(kind) = classify(hidden, height) else {
                continue;
            };
            cues.cutoffs.push(Cutoff {
                camera: i as u32,
                track: 1000 + (i * 100 + k) as u32,
                person: rng.jitter(person, PERSON_SIGMA_M),
                kind,
            });
        }
    }
}

/// Clutter cut-offs that must not become structures: foliage, the moving object and people
/// leaving the picture.
pub(super) fn add_clutter_cutoffs(scene: &Scene, rng: &mut Rng, cues: &mut CueSet) {
    add_foliage(scene, rng, cues);
    add_moving_object(scene, rng, cues);
    add_frame_exits(scene, rng, cues);
}

/// Four to six partial cut-offs from one track behind foliage; the ragged top gives scattered
/// hidden heights and there is no ground edge to anchor them.
fn add_foliage(scene: &Scene, rng: &mut Rng, cues: &mut CueSet) {
    let Some(foliage) = scene
        .y
        .occluders
        .iter()
        .find(|o| o.kind == OccluderKind::FoliageLike)
    else {
        return;
    };
    let ring = &foliage.footprint.points;
    let centre = ring.iter().fold([0.0, 0.0], |c, p| {
        [
            c[0] + p[0] / ring.len() as f32,
            c[1] + p[1] / ring.len() as f32,
        ]
    });
    let Some(camera) = scene
        .cameras()
        .into_iter()
        .filter(|&i| dist(scene.lens(i).0, centre) <= SEE_RANGE_M)
        .min_by(|&x, &y| dist(scene.lens(x).0, centre).total_cmp(&dist(scene.lens(y).0, centre)))
    else {
        return;
    };
    let (pos, hc) = scene.lens(camera);
    let top = foliage.height_m[1];
    let want = FOLIAGE_CUTOFFS.0 + rng.below(FOLIAGE_CUTOFFS.1 - FOLIAGE_CUTOFFS.0 + 1);
    let (lo, hi) = ring
        .iter()
        .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        });
    let (mut found, mut attempts) = (0, 0);
    while found < want && attempts < 400 {
        attempts += 1;
        let q = [rng.range(lo[0], hi[0]), rng.range(lo[1], hi[1])];
        if !inside(ring, q) {
            continue;
        }
        let dx = dist(pos, q).max(f32::EPSILON);
        let dir = [(q[0] - pos[0]) / dx, (q[1] - pos[1]) / dx];
        let behind = rng.range(1.5, 6.0);
        let person = [q[0] + dir[0] * behind, q[1] + dir[1] * behind];
        let ragged = rng.range(1.0, top.max(1.1));
        let dp = dx + behind;
        let hidden = hc - (hc - ragged) * dp / dx + rng.normal(HIDDEN_SIGMA_M);
        if let Some(CutoffKind::Partial { .. }) = classify(hidden, 1.7) {
            cues.cutoffs.push(Cutoff {
                camera: camera as u32,
                track: FOLIAGE_TRACK,
                person: rng.jitter(person, PERSON_SIGMA_M),
                kind: CutoffKind::Partial {
                    hidden_below_m: hidden,
                },
            });
            found += 1;
        }
    }
}

/// One vanished cut-off where the moving object's track ends.
fn add_moving_object(scene: &Scene, rng: &mut Rng, cues: &mut CueSet) {
    let Some(track) = scene.y.tracks.iter().find(|t| t.moving_object) else {
        return;
    };
    let Some(last) = track.points.last() else {
        return;
    };
    cues.cutoffs.push(Cutoff {
        camera: track.camera as u32,
        track: MOVING_TRACK,
        person: rng.jitter([last.foot[0], last.foot[1]], PERSON_SIGMA_M),
        kind: CutoffKind::Vanished,
    });
}

/// One or two people per camera leaving through the left or right picture border.
fn add_frame_exits(scene: &Scene, rng: &mut Rng, cues: &mut CueSet) {
    for i in scene.cameras() {
        let (lens, pos, yaw) = scene.y.cameras[i].camera;
        let [w, h] = image_size(&lens);
        for k in 0..1 + rng.below(2) {
            let x = if rng.coin() { 0.0 } else { w - 1.0 };
            let px: V2 = [x, rng.range(0.35 * h, 0.9 * h)];
            let Some(local) = lens.image_to_ground(px) else {
                continue;
            };
            cues.cutoffs.push(Cutoff {
                camera: i as u32,
                track: 5000 + (i * 10 + k) as u32,
                person: rng.jitter(to_world(pos, yaw, local), PERSON_SIGMA_M),
                kind: CutoffKind::FrameEdge,
            });
        }
    }
}
