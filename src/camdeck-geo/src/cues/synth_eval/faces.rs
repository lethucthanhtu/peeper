//! Structure evidence: ground edges, corners and top edges along the visible faces.

use super::geom::{SEE_RANGE_M, V2, bearing, dist, lerp, nearest_on_segment, sub};
use super::rng::Rng;
use super::scene::Scene;
use crate::cues::{CornerCue, CueSet, GroundEdge, TopEdgeCue};
use crate::synth::CameraMountTruth;

/// Ground-edge endpoint noise, metres.
const EDGE_SIGMA_M: f32 = 0.15;
/// Corner position noise, metres.
const CORNER_SIGMA_M: f32 = 0.2;
/// Top-edge elevation noise, radians (0.5 degrees).
const TOP_SIGMA_RAD: f32 = 0.5 * core::f32::consts::PI / 180.0;
/// Spacing of the visibility samples along a face, metres.
const STEP_M: f32 = 0.25;
/// A visible run needs this many samples (about half a metre) to be read as an edge.
const MIN_RUN: usize = 3;

/// One straight side of a structure.
struct Face {
    structure: u32,
    building: bool,
    a: V2,
    b: V2,
    top_m: f32,
    /// Unit normal pointing out of a building; `None` for a wall, seen from both sides.
    outward: Option<V2>,
}

fn faces(scene: &Scene) -> Vec<Face> {
    let mut out = Vec::new();
    for s in &scene.y.structures {
        let n = s.points.len();
        let count = if s.building { n } else { n.saturating_sub(1) };
        let centre = s.points.iter().fold([0.0, 0.0], |c, p| {
            [c[0] + p[0] / n as f32, c[1] + p[1] / n as f32]
        });
        for i in 0..count {
            let (a, b) = (s.points[i], s.points[(i + 1) % n]);
            let d = sub(b, a);
            let len = d[0].hypot(d[1]).max(f32::EPSILON);
            let mut normal = [d[1] / len, -d[0] / len];
            let mid = lerp(a, b, 0.5);
            let away = sub(mid, centre);
            if normal[0] * away[0] + normal[1] * away[1] < 0.0 {
                normal = [-normal[0], -normal[1]];
            }
            out.push(Face {
                structure: s.id,
                building: s.building,
                a,
                b,
                top_m: s.height_m[1],
                outward: s.building.then_some(normal),
            });
        }
    }
    out
}

/// Whether camera `i` is on the outer side of a building face (always true for a wall).
fn faces_camera(scene: &Scene, i: usize, face: &Face) -> bool {
    face.outward.is_none_or(|n| {
        let d = sub(scene.lens(i).0, lerp(face.a, face.b, 0.5));
        n[0] * d[0] + n[1] * d[1] > 0.0
    })
}

/// The runs of a face camera `i` can see, as sample-point pairs.
fn visible_runs(scene: &Scene, i: usize, face: &Face) -> Vec<[V2; 2]> {
    if !faces_camera(scene, i, face) {
        return Vec::new();
    }
    let pos = scene.lens(i).0;
    let n = (dist(face.a, face.b) / STEP_M).ceil().max(1.0) as usize;
    let sample = |k: usize| lerp(face.a, face.b, k as f32 / n as f32);
    let seen = |k: usize| {
        let p = sample(k);
        dist(pos, p) <= SEE_RANGE_M && scene.clear(i, p, 0.0, Some(face.structure))
    };
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    for k in 0..=n + 1 {
        let on = k <= n && seen(k);
        match (on, start) {
            (true, None) => start = Some(k),
            (false, Some(s)) => {
                if k - s >= MIN_RUN {
                    runs.push([sample(s), sample(k - 1)]);
                }
                start = None;
            }
            _ => {}
        }
    }
    runs
}

/// Adds ground edges, corners and top edges of every structure for every site camera.
pub(super) fn add_structure_cues(scene: &Scene, rng: &mut Rng, cues: &mut CueSet) {
    let faces = faces(scene);
    for i in scene.cameras() {
        let id = i as u32;
        for face in &faces {
            let runs = visible_runs(scene, i, face);
            for run in &runs {
                cues.ground_edges.push(GroundEdge {
                    camera: id,
                    ends: run.map(|p| rng.jitter(p, EDGE_SIGMA_M)),
                    sigma_m: EDGE_SIGMA_M,
                });
            }
            if face.building
                && let Some(top) = top_edge(scene, i, face, &runs, rng)
            {
                cues.top_edges.push(top);
            }
        }
        add_building_corners(scene, i, &faces, rng, cues);
    }
    add_mount_corners(scene, rng, cues);
}

/// The top edge of a face from the middle of its longest visible run.
fn top_edge(
    scene: &Scene,
    i: usize,
    face: &Face,
    runs: &[[V2; 2]],
    rng: &mut Rng,
) -> Option<TopEdgeCue> {
    let longest = runs
        .iter()
        .max_by(|x, y| dist(x[0], x[1]).total_cmp(&dist(y[0], y[1])))?;
    let at = lerp(longest[0], longest[1], 0.5);
    if !scene.clear(i, at, face.top_m, Some(face.structure)) {
        return None;
    }
    let (pos, h) = scene.lens(i);
    let d = dist(pos, at);
    Some(TopEdgeCue {
        camera: i as u32,
        bearing_rad: bearing(pos, at),
        elevation_rad: ((face.top_m - h) / d).atan() + rng.normal(TOP_SIGMA_RAD),
        sigma_rad: TOP_SIGMA_RAD,
    })
}

/// Building corners camera `i` can see: a vertex with at least one adjacent face turned toward
/// the camera and a clear line to it.
fn add_building_corners(scene: &Scene, i: usize, faces: &[Face], rng: &mut Rng, cues: &mut CueSet) {
    let pos = scene.lens(i).0;
    for s in scene.y.structures.iter().filter(|s| s.building) {
        let own: Vec<&Face> = faces.iter().filter(|f| f.structure == s.id).collect();
        let n = own.len();
        for (j, face) in own.iter().enumerate() {
            let prev = own[(j + n - 1) % n];
            let front = faces_camera(scene, i, face) || faces_camera(scene, i, prev);
            let v = face.a;
            if front && dist(pos, v) <= SEE_RANGE_M && scene.clear(i, v, 0.0, Some(s.id)) {
                cues.corners.push(CornerCue {
                    camera: i as u32,
                    at: rng.jitter(v, CORNER_SIGMA_M),
                    sigma_m: CORNER_SIGMA_M,
                });
            }
        }
    }
}

/// Mount cues: a camera on a wall sees the wall point nearest to it.
fn add_mount_corners(scene: &Scene, rng: &mut Rng, cues: &mut CueSet) {
    for i in scene.cameras() {
        let CameraMountTruth::OnWall { structure, .. } = scene.y.cameras[i].mount else {
            continue;
        };
        let Some(wall) = scene.y.structures.iter().find(|s| s.id == structure) else {
            continue;
        };
        if wall.points.len() < 2 {
            continue;
        }
        let pos = scene.lens(i).0;
        let at = nearest_on_segment(wall.points[0], wall.points[1], pos);
        cues.corners.push(CornerCue {
            camera: i as u32,
            at: rng.jitter(at, CORNER_SIGMA_M),
            sigma_m: CORNER_SIGMA_M,
        });
    }
}
