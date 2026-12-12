use super::*;
use crate::camera::PinholeCamera;
use crate::estimate::{Method, Source};

const CAM_H: f32 = 4.0;
const WALL_Y: f32 = 5.0;
const WALL_H: f32 = 2.5;
/// Persons stand this many times further than the wall along each ray.
const BEHIND: f32 = 1.6;

fn cam(id: u32, xy: [f32; 2]) -> CameraCue {
    CameraCue {
        id,
        xy,
        xy_sigma_m: 0.1,
        height: Some(Estimate {
            value: CAM_H,
            cov: 0.01,
            source: Source::Auto(Method::PersonHeight),
        }),
        view: None,
        people: Vec::new(),
    }
}

/// A partial cut-off by a wall of height `WALL_H` at `wall_pt`, seen from `from`.
fn cut_behind(camera: u32, track: u32, from: [f32; 2], wall_pt: [f32; 2]) -> Cutoff {
    let person = [
        from[0] + (wall_pt[0] - from[0]) * BEHIND,
        from[1] + (wall_pt[1] - from[1]) * BEHIND,
    ];
    Cutoff {
        camera,
        track,
        person,
        kind: CutoffKind::Partial {
            hidden_below_m: CAM_H - (CAM_H - WALL_H) * BEHIND,
        },
    }
}

const WALL_XS: [f32; 7] = [-2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0];

/// Two cameras whose tracks are cut off by a wall along `y = WALL_Y`, `x` in `[-2, 4]`.
fn two_view_scene() -> CueSet {
    // Camera 1 sits off the line through camera 0 parallel to the wall: with both
    // cameras on that line, scaled "ghost" crossings imply equal heights.
    let (a, b) = ([0.0, 0.0], [6.0, -2.0]);
    let mut cutoffs = Vec::new();
    for (k, &x) in WALL_XS.iter().enumerate() {
        cutoffs.push(cut_behind(0, k as u32, a, [x, WALL_Y]));
        cutoffs.push(cut_behind(1, 100 + k as u32, b, [x, WALL_Y]));
    }
    CueSet {
        cameras: vec![cam(0, a), cam(1, b)],
        cutoffs,
        ..CueSet::default()
    }
}

/// A ground edge and an ADR-0071 corner from the camera mounted in it; no cut-offs.
fn corner_scene() -> CueSet {
    CueSet {
        cameras: vec![cam(0, [0.0, 0.0]), cam(1, [-3.0, WALL_Y])],
        ground_edges: vec![GroundEdge {
            camera: 0,
            ends: [[-2.4, WALL_Y], [2.0, WALL_Y]],
            sigma_m: 0.1,
        }],
        corners: vec![CornerCue {
            camera: 1,
            at: [-3.0, WALL_Y],
            sigma_m: 0.05,
        }],
        ..CueSet::default()
    }
}

fn walls(f: &Findings) -> Vec<&FoundStructure> {
    f.structures
        .iter()
        .filter(|s| s.kind == FoundKind::Wall)
        .collect()
}

fn max_offset(s: &FoundStructure) -> f32 {
    s.points
        .iter()
        .map(|p| (p[1] - WALL_Y).abs())
        .fold(0.0, f32::max)
}

fn x_extent(s: &FoundStructure) -> (f32, f32) {
    let xs = s.points.iter().map(|p| p[0]);
    (
        xs.clone().fold(f32::MAX, f32::min),
        xs.fold(f32::MIN, f32::max),
    )
}

#[test]
fn repeated_track_cutoffs_recover_occlusion_edge() {
    let f = estimate(&two_view_scene());
    let w = walls(&f);
    assert_eq!(w.len(), 1, "{:?}", f.structures);
    assert!(max_offset(w[0]) < 0.15, "{:?}", w[0].points);
    let (lo, hi) = x_extent(w[0]);
    assert!(
        (lo + 2.0).abs() < 0.3 && (hi - 4.0).abs() < 0.3,
        "{lo} {hi}"
    );
    assert!(w[0].support.tracks >= 2);
    assert_eq!(w[0].cameras, vec![0, 1]);
}

#[test]
fn single_track_cutoff_is_not_a_wall() {
    let a = [0.0, 0.0];
    let mut cutoffs: Vec<Cutoff> = WALL_XS
        .iter()
        .map(|&x| cut_behind(0, 7, a, [x, WALL_Y]))
        .collect();
    // Whole-track exits at the frame boundary are never evidence.
    for (k, &x) in WALL_XS.iter().enumerate() {
        cutoffs.push(Cutoff {
            kind: CutoffKind::FrameEdge,
            ..cut_behind(0, 20 + k as u32, a, [x, WALL_Y])
        });
    }
    let cues = CueSet {
        cameras: vec![cam(0, a)],
        cutoffs,
        // A lone ground-mask boundary elsewhere is one cue, not a wall.
        ground_edges: vec![GroundEdge {
            camera: 0,
            ends: [[-3.0, -4.0], [3.0, -4.0]],
            sigma_m: 0.1,
        }],
        ..CueSet::default()
    };
    assert!(estimate(&cues).structures.is_empty());
}

#[test]
fn ground_mask_edge_refines_footprint() {
    let mut cues = two_view_scene();
    // Camera 1's pose is off by 0.3 m, so its crossings land off the wall.
    cues.cameras[1].xy[1] += 0.3;
    let rough = estimate(&cues);
    cues.ground_edges.push(GroundEdge {
        camera: 0,
        ends: [[-2.5, WALL_Y], [4.5, WALL_Y]],
        sigma_m: 0.05,
    });
    let refined = estimate(&cues);
    let (r, f) = (walls(&rough), walls(&refined));
    assert_eq!(f.len(), 1, "{:?}", refined.structures);
    assert!(f[0].support.ground_edges == 1);
    assert!(max_offset(f[0]) < 0.05, "{:?}", f[0].points);
    let rough_err = r.first().map_or(f32::MAX, |w| max_offset(w));
    assert!(max_offset(f[0]) < rough_err, "{rough_err}");
    let (lo, hi) = x_extent(f[0]);
    assert!(lo <= -2.4 && hi >= 4.4, "{lo} {hi}");
}

#[test]
fn adr71_corner_cue_anchors_wall() {
    let f = estimate(&corner_scene());
    let w = walls(&f);
    assert_eq!(w.len(), 1, "{:?}", f.structures);
    let corner = [-3.0, WALL_Y];
    let near = w[0]
        .points
        .iter()
        .map(|p| (p[0] - corner[0]).hypot(p[1] - corner[1]))
        .fold(f32::MAX, f32::min);
    assert!(near < 0.1, "{:?}", w[0].points);
    assert_eq!(w[0].support.corners, 1);
    assert_eq!(w[0].support.ground_edges, 1);
}

#[test]
fn panorama_edge_adds_coverage_not_depth() {
    let base = estimate(&corner_scene());
    let mut cues = corner_scene();
    let pano = [0.0, -10.0];
    cues.cameras.push(cam(2, pano));
    let end = base.structures[0].points[1];
    cues.panorama.push(PanoramaCue {
        camera: 2,
        bearing_rad: (end[0] - pano[0]).atan2(end[1] - pano[1]),
        strength: 0.9,
    });
    let with = estimate(&cues);
    assert_eq!(with.structures[0].points, base.structures[0].points);
    assert_eq!(with.structures[0].support.panorama, 1);
    assert!(with.structures[0].cameras.contains(&2));
    assert_eq!(with.coverage.len(), 1);

    let alone = CueSet {
        cameras: vec![cam(2, pano)],
        panorama: cues.panorama.clone(),
        ..CueSet::default()
    };
    let f = estimate(&alone);
    assert!(f.structures.is_empty());
    assert_eq!(f.coverage.len(), 1);
}

#[test]
fn two_view_height_bound_within_target() {
    let f = estimate(&two_view_scene());
    let h = f.structures[0].height;
    let est = h.estimate.map(|e| e.value).unwrap_or(f32::NAN);
    assert!((est - WALL_H).abs() / WALL_H <= 0.2, "{h:?}");
    let (lo, hi) = (h.min_m.unwrap_or(f32::NAN), h.max_m.unwrap_or(f32::NAN));
    assert!(lo <= WALL_H && WALL_H <= hi && hi - lo < 1.5, "{h:?}");
}

#[test]
fn unobserved_height_stays_unknown() {
    let f = estimate(&corner_scene());
    assert_eq!(f.structures.len(), 1);
    assert!(f.structures[0].height.is_unknown());
    assert!(f.structures[0].height.estimate.is_none());
}

#[test]
fn clutter_does_not_become_building() {
    // Bushes: short ground-mask blobs at scattered places and angles, each hiding one track.
    let a = [0.0, 0.0];
    let bushes: [([f32; 2], f32); 8] = [
        ([-4.0, 4.0], 0.3),
        ([-1.5, 6.5], 1.4),
        ([1.0, 3.5], 2.2),
        ([3.5, 7.0], 0.9),
        ([5.0, 3.0], 2.8),
        ([-3.0, 9.0], 1.9),
        ([0.5, 10.0], 0.1),
        ([4.0, 11.0], 2.5),
    ];
    let mut cues = CueSet {
        cameras: vec![cam(0, a)],
        ..CueSet::default()
    };
    for (k, &(c, angle)) in bushes.iter().enumerate() {
        let d = [0.3 * angle.cos(), 0.3 * angle.sin()];
        cues.ground_edges.push(GroundEdge {
            camera: 0,
            ends: [[c[0] - d[0], c[1] - d[1]], [c[0] + d[0], c[1] + d[1]]],
            sigma_m: 0.1,
        });
        cues.cutoffs.push(cut_behind(0, k as u32, a, c));
    }
    let f = estimate(&cues);
    assert!(f.structures.iter().all(|s| s.kind != FoundKind::Building));
    assert!(f.structures.is_empty(), "{:?}", f.structures);
}

#[test]
fn two_walls_at_a_corner_close_a_building() {
    let edge = |ends| GroundEdge {
        camera: 0,
        ends,
        sigma_m: 0.05,
    };
    let corner = |at| CornerCue {
        camera: 0,
        at,
        sigma_m: 0.05,
    };
    let cues = CueSet {
        cameras: vec![cam(0, [0.0, 0.0])],
        ground_edges: vec![
            edge([[2.0, 5.0], [8.0, 5.0]]),
            edge([[2.0, 5.0], [2.0, 12.0]]),
        ],
        corners: vec![corner([8.0, 5.0]), corner([2.0, 12.0])],
        ..CueSet::default()
    };
    let f = estimate(&cues);
    assert_eq!(f.structures.len(), 1, "{:?}", f.structures);
    let b = &f.structures[0];
    assert_eq!(b.kind, FoundKind::Building);
    assert_eq!(b.points.len(), 4);
    let far = b
        .points
        .iter()
        .any(|p| (p[0] - 8.0).abs() < 0.2 && (p[1] - 12.0).abs() < 0.2);
    assert!(far, "{:?}", b.points);
}

#[test]
fn camera_height_fuses_pose_and_people() {
    let view = ViewCue {
        f_px: 800.0,
        cx: 640.0,
        cy: 360.0,
        tilt_rad: 0.3,
        roll_rad: 0.0,
    };
    let at = |h: f32, g: [f32; 2]| {
        PinholeCamera::new(800.0, [640.0, 360.0], [0.0, 0.0], h, 0.3, 0.0)
            .ok()
            .and_then(|c| c.ground_to_image(g))
            .unwrap_or([f32::NAN; 2])
    };
    let people: Vec<[[f32; 2]; 2]> = [[-1.0, 6.0], [0.5, 8.0], [1.5, 10.0]]
        .iter()
        .map(|&g| [at(CAM_H, g), at(CAM_H - 1.7, g)])
        .collect();
    let mut c = cam(0, [0.0, 0.0]);
    c.view = Some(view);
    c.people = people;
    let f = estimate(&CueSet {
        cameras: vec![c],
        ..CueSet::default()
    });
    let h = f.cameras[0].height.map(|e| e.value).unwrap_or(f32::NAN);
    assert!((h - CAM_H).abs() < 0.1, "{h}");
    assert_eq!(f.cameras[0].person_heights.len(), 3);
    for p in &f.cameras[0].person_heights {
        assert!((p.value - 1.7).abs() < 0.1, "{p:?}");
    }
}

#[test]
fn conflicting_heights_widen_the_range() {
    // A ground-mask boundary places the wall, so the cut-offs anchor on it whatever
    // heights they imply.
    let mut cues = two_view_scene();
    cues.ground_edges.push(GroundEdge {
        camera: 0,
        ends: [[-2.5, WALL_Y], [4.5, WALL_Y]],
        sigma_m: 0.05,
    });
    let agree = estimate(&cues).structures[0].height;
    // Camera 1 now reports a much taller wall.
    for c in cues.cutoffs.iter_mut().filter(|c| c.camera == 1) {
        c.kind = CutoffKind::Partial {
            hidden_below_m: CAM_H - (CAM_H - 3.6) * BEHIND,
        };
    }
    let conflict = estimate(&cues);
    let width = |h: HeightBound| h.max_m.unwrap_or(f32::NAN) - h.min_m.unwrap_or(f32::NAN);
    assert_eq!(conflict.structures.len(), 1, "{:?}", conflict.structures);
    let h = conflict.structures[0].height;
    assert!(width(h) > width(agree), "{h:?} vs {agree:?}");
    assert!(h.min_m <= Some(WALL_H) && h.max_m >= Some(3.6), "{h:?}");
}
