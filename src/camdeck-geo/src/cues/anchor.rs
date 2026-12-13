//! Anchors: places on a cut-off ray where a second, independent cue puts the occluder.
//!
//! A cut-off says only that something stands between the camera and the person. The ray is
//! anchored where it crosses a ground-mask boundary, where it passes a corner, or where it
//! crosses a ray from another well-placed camera whose implied occluder height agrees. A ray with
//! none of these stays unplaced and is dropped.

use super::cameras::height_of;
use super::height::HeightObs;
use super::vec2::{V2, crossing, dist, dot, sub};
use super::{CameraCue, CameraFinding, CueSet, Cutoff, CutoffKind, MAX_MATCH_SIGMA_M};

/// An occluder must stand at least this far from the camera.
const MIN_FROM_CAMERA_M: f32 = 0.5;
/// ... and at least this far in front of the person.
const MIN_BEFORE_PERSON_M: f32 = 0.2;
/// A corner this close to a ray (or within two of its sigmas) anchors it.
const CORNER_REACH_M: f32 = 0.75;
/// Two cameras' implied occluder heights at a crossing must agree this well.
const CROSSING_HEIGHT_TOL_M: f32 = 0.4;
/// Height of a person's head used for a vanished person (a short adult, so the bound holds).
const VANISHED_HEAD_M: f32 = 1.6;
/// Standard deviation of where on the body a cut-off is read, metres.
const CUT_READ_SIGMA_M: f32 = 0.15;

/// Which cue placed an anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AnchorBy {
    /// The ground-mask boundary with this index.
    GroundEdge(usize),
    /// The corner with this index.
    Corner(usize),
    /// A ray from this other camera.
    Crossing(u32),
}

/// A placed cut-off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Anchor {
    pub camera: u32,
    pub track: u32,
    pub at: V2,
    pub sigma_m: f32,
    pub by: AnchorBy,
    pub height: Option<HeightObs>,
}

/// A cut-off ray from its camera to the person.
struct Ray<'a> {
    cut: &'a Cutoff,
    cam: &'a CameraCue,
    len: f32,
}

impl Ray<'_> {
    fn from(&self) -> V2 {
        self.cam.xy
    }

    fn to(&self) -> V2 {
        self.cut.person
    }

    /// True when parameter `t` (0 at the camera, 1 at the person) is a possible occluder place.
    fn admits(&self, t: f32) -> bool {
        let d = t * self.len;
        d >= MIN_FROM_CAMERA_M && d <= self.len - MIN_BEFORE_PERSON_M
    }

    fn point(&self, t: f32) -> V2 {
        let (a, b) = (self.from(), self.to());
        [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
    }
}

/// One anchor per placeable cut-off, preferring a ground-mask boundary, then a corner, then a
/// crossing.
pub(super) fn anchors(cues: &CueSet, cameras: &[CameraFinding]) -> Vec<Anchor> {
    let rays: Vec<Ray> = cues
        .cutoffs
        .iter()
        .filter(|c| !matches!(c.kind, CutoffKind::FrameEdge))
        .filter_map(|cut| {
            let cam = cues.cameras.iter().find(|c| c.id == cut.camera)?;
            let len = dist(cam.xy, cut.person);
            (len.is_finite() && len > MIN_FROM_CAMERA_M + MIN_BEFORE_PERSON_M).then_some(Ray {
                cut,
                cam,
                len,
            })
        })
        .collect();
    rays.iter()
        .enumerate()
        .filter_map(|(i, ray)| {
            let (t, sigma, by) = by_ground_edge(ray, cues)
                .or_else(|| by_corner(ray, cues))
                .or_else(|| by_crossing(i, &rays, cameras))?;
            let at = ray.point(t);
            Some(Anchor {
                camera: ray.cut.camera,
                track: ray.cut.track,
                at,
                sigma_m: sigma,
                by,
                height: occluder_height(ray, t, sigma, cameras),
            })
        })
        .collect()
}

/// The ground-mask boundary crossing nearest the camera.
fn by_ground_edge(ray: &Ray, cues: &CueSet) -> Option<(f32, f32, AnchorBy)> {
    cues.ground_edges
        .iter()
        .enumerate()
        .filter_map(|(k, e)| {
            if !e.sigma_m.is_finite() {
                return None;
            }
            let (t, u) = crossing(ray.from(), ray.to(), e.ends[0], e.ends[1])?;
            ((0.0..=1.0).contains(&u) && ray.admits(t)).then_some((t, e.sigma_m.max(0.01), k))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(t, s, k)| (t, s, AnchorBy::GroundEdge(k)))
}

/// The corner closest to the ray, placed at its foot on the ray.
fn by_corner(ray: &Ray, cues: &CueSet) -> Option<(f32, f32, AnchorBy)> {
    let dir = sub(ray.to(), ray.from());
    cues.corners
        .iter()
        .enumerate()
        .filter_map(|(k, c)| {
            if !c.sigma_m.is_finite() {
                return None;
            }
            let t = dot(sub(c.at, ray.from()), dir) / (ray.len * ray.len);
            let off = dist(ray.point(t), c.at);
            let reach = CORNER_REACH_M.max(2.0 * c.sigma_m);
            (ray.admits(t) && off <= reach).then_some((t, off.max(c.sigma_m).max(0.01), k, off))
        })
        .min_by(|a, b| a.3.total_cmp(&b.3))
        .map(|(t, s, k, _)| (t, s, AnchorBy::Corner(k)))
}

/// The crossing with another well-placed camera's ray whose implied height agrees best.
fn by_crossing(i: usize, rays: &[Ray], cameras: &[CameraFinding]) -> Option<(f32, f32, AnchorBy)> {
    let ray = &rays[i];
    if ray.cam.xy_sigma_m > MAX_MATCH_SIGMA_M {
        return None;
    }
    rays.iter()
        .filter(|o| o.cut.camera != ray.cut.camera && o.cam.xy_sigma_m <= MAX_MATCH_SIGMA_M)
        .filter_map(|o| {
            let (t, u) = crossing(ray.from(), ray.to(), o.from(), o.to())?;
            if !(ray.admits(t) && o.admits(u)) {
                return None;
            }
            let h1 = partial_height(ray, t, cameras)?;
            let h2 = partial_height(o, u, cameras)?;
            let gap = (h1 - h2).abs();
            let sigma = ray.cam.xy_sigma_m.hypot(o.cam.xy_sigma_m).max(0.05);
            (gap <= CROSSING_HEIGHT_TOL_M).then_some((t, sigma, o.cut.camera, gap))
        })
        .min_by(|a, b| a.3.total_cmp(&b.3))
        .map(|(t, s, cam, _)| (t, s, AnchorBy::Crossing(cam)))
}

/// Occluder top implied by a partial cut-off at parameter `t`, ignoring uncertainty.
fn partial_height(ray: &Ray, t: f32, cameras: &[CameraFinding]) -> Option<f32> {
    let h = height_of(cameras, ray.cut.camera)?.value;
    match ray.cut.kind {
        CutoffKind::Partial { hidden_below_m } => Some(h - (h - hidden_below_m) * t),
        _ => None,
    }
}

/// The occluder top the line of sight implies at parameter `t`: the line from the camera lens
/// to the cut point on the body passes over the occluder's top.
fn occluder_height(
    ray: &Ray,
    t: f32,
    sigma_m: f32,
    cameras: &[CameraFinding],
) -> Option<HeightObs> {
    let cam_h = height_of(cameras, ray.cut.camera)?;
    let h = cam_h.value;
    let h_sigma = cam_h.cov.max(0.0).sqrt();
    match ray.cut.kind {
        CutoffKind::Partial { hidden_below_m } => {
            let drop = h - hidden_below_m;
            let sigma = (h_sigma * (1.0 - t))
                .hypot(drop / ray.len * sigma_m)
                .hypot(CUT_READ_SIGMA_M);
            Some(HeightObs::Measured {
                value: h - drop * t,
                sigma,
            })
        }
        CutoffKind::Vanished => Some(HeightObs::AtLeast(h - (h - VANISHED_HEAD_M) * t)),
        CutoffKind::FrameEdge => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::vec2::norm;
    use super::super::{CornerCue, GroundEdge};
    use super::*;

    fn camera() -> CameraCue {
        CameraCue {
            id: 0,
            xy: [0.0, 0.0],
            xy_sigma_m: 0.1,
            height: None,
            view: None,
            people: Vec::new(),
        }
    }

    fn vanished() -> Cutoff {
        Cutoff {
            camera: 0,
            track: 0,
            person: [0.0, 10.0],
            kind: CutoffKind::Vanished,
        }
    }

    #[test]
    fn non_finite_sigma_never_becomes_a_precise_anchor() {
        let cues = CueSet {
            cameras: vec![camera()],
            cutoffs: vec![vanished()],
            ground_edges: vec![GroundEdge {
                camera: 0,
                ends: [[-2.0, 5.0], [2.0, 5.0]],
                sigma_m: f32::NAN,
            }],
            corners: vec![CornerCue {
                camera: 0,
                at: [0.0, 6.0],
                sigma_m: f32::NAN,
            }],
            ..CueSet::default()
        };
        assert!(anchors(&cues, &[]).is_empty());
        let mut finite = cues.clone();
        finite.ground_edges[0].sigma_m = 0.1;
        assert_eq!(anchors(&finite, &[]).len(), 1);
    }

    #[test]
    fn ray_parameter_bounds_keep_occluder_between() {
        let cam = CameraCue {
            id: 0,
            xy: [0.0, 0.0],
            xy_sigma_m: 0.1,
            height: None,
            view: None,
            people: Vec::new(),
        };
        let cut = Cutoff {
            camera: 0,
            track: 0,
            person: [0.0, 10.0],
            kind: CutoffKind::Vanished,
        };
        let ray = Ray {
            cut: &cut,
            cam: &cam,
            len: norm(cut.person),
        };
        assert!(!ray.admits(0.01));
        assert!(ray.admits(0.5));
        assert!(!ray.admits(0.99));
    }
}
