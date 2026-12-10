//! Cameras mounted against a wall, in a corner or behind a fence (ADR-0071): how far the solve
//! puts the mounted camera from the truth, whether it lands on the wrong side of a wall, and how
//! much of its drawn view cone goes through a wall.
//!
//! Each yard is the seed's yard plus one mounted camera ([`mounted_yard`]); the evidence is the
//! appearance-on evidence of the main report (look pairs, look and motion cues).

use camdeck_geo::PinholeCamera;
use camdeck_geo::solve::{Placement, WeightedEvidence, solve_fixed};
use camdeck_geo::synth::{Mounting, Polygon, Yard, mounted_yard};

use crate::calibrate;
use crate::evidence::engine_handoffs;
use crate::geo_metrics::{cued_evidence, pct};
use crate::owner_answers::{Answer, answers};
use crate::pose::{self, reach, wrap};
use crate::report::{SeedReport, mean};
use crate::scenario::{Config, Scenario};
use crate::story_run;

/// Spacing of the samples of a drawn view cone, metres and radians.
const CONE_STEP_M: f32 = 0.5;
const CONE_STEP_RAD: f32 = 0.035;

/// One way of solving the mounted yard.
#[derive(Clone, Copy)]
struct Variant {
    group: &'static str,
    /// The owner answers the heading question for every camera that needs one.
    owner_heading: bool,
}

const VARIANTS: [Variant; 2] = [
    Variant {
        group: "weighted solve, no hint",
        owner_heading: false,
    },
    Variant {
        group: "weighted solve, owner sets the guessed headings (exact)",
        owner_heading: true,
    },
];

/// The yard of `seed` with a camera mounted as `how`, solved every way, scored.
pub fn evaluate(seed: u64, how: Mounting, config: &Config) -> SeedReport {
    let yard = mounted_yard(seed, how);
    let walls = yard.obstacles[synth_base_obstacles(seed)..].to_vec();
    let scenario = Scenario::with_yard(yard, seed, config);
    let calibs = calibrate::calibrate(&scenario.yard);
    let cams: Vec<_> = calibs.iter().map(|c| c.camera).collect();
    let run = story_run::run(&scenario, true);
    let engine = engine_handoffs(&run);
    let (_, evidence) = cued_evidence(&scenario, &cams, &run, &engine, true);

    let mut report = SeedReport::default();
    let scene = Scene {
        yard: &scenario.yard,
        walls: &walls,
        cams: &cams,
    };
    for v in &VARIANTS {
        let placements = solve(&scene, &evidence, v, seed);
        rows(&mut report, v.group, &scene, &placements);
    }
    report
}

/// Obstacles of the plain yard of `seed`: the mounted yard's walls follow them.
fn synth_base_obstacles(seed: u64) -> usize {
    camdeck_geo::synth::yard(seed).obstacles.len()
}

/// What the scores compare against.
struct Scene<'a> {
    yard: &'a Yard,
    /// The walls of the mounting.
    walls: &'a [Polygon],
    cams: &'a [Option<PinholeCamera>],
}

impl Scene<'_> {
    /// Index of the mounted camera.
    fn mounted(&self) -> usize {
        self.yard.cameras.len() - 1
    }
}

fn solve(
    scene: &Scene,
    evidence: &[WeightedEvidence],
    v: &Variant,
    seed: u64,
) -> Vec<Option<Placement>> {
    let cams = scene.cams.len();
    let first = solve_fixed(cams, evidence, &[]);
    if !v.owner_heading {
        return first;
    }
    let truth: Vec<f32> = scene.yard.cameras.iter().map(|c| c.2).collect();
    let fixed = answers(&first, &truth, Answer::Exact, seed);
    solve_fixed(cams, evidence, &fixed)
}

fn rows(
    report: &mut SeedReport,
    group: &'static str,
    scene: &Scene,
    placements: &[Option<Placement>],
) {
    let m = scene.mounted();
    let (_, pos, yaw) = scene.yard.cameras[m];
    let placed = placements.get(m).copied().flatten();
    report.push(
        group,
        "mounted camera placed",
        "%",
        pct(usize::from(placed.is_some()), 1),
    );
    let pos_m = placed.map(|p| f64::from(dist(p.position.value, pos)));
    let yaw_deg = placed.map(|p| f64::from(wrap(p.yaw - yaw).abs().to_degrees()));
    report.push(group, "mounted camera position error", "m", pos_m);
    report.push(group, "mounted camera yaw error", "deg", yaw_deg);
    let local = local_error(scene, placements);
    report.push(
        group,
        "mounted camera position error from the camera before it",
        "m",
        local.map(|l| l.0),
    );
    report.push(
        group,
        "mounted camera yaw error from the camera before it",
        "deg",
        local.map(|l| l.1),
    );
    let all = pose::errors(scene.yard, placements);
    report.push(group, "all cameras position error", "m", mean(&all.pos_m));
    report.push(group, "all cameras yaw error", "deg", mean(&all.yaw_deg));
    report.push(
        group,
        "cameras on the wrong side of a wall",
        "count",
        Some(wrong_side(scene, placements) as f64),
    );
    let cone = placed.and_then(|p| scene.cams[m].map(|c| through_wall(scene, &c, &p)));
    report.push(group, "mounted cone through a wall", "%", cone);
}

/// Error of the mounted camera's pose seen from the camera walkers come from (the one before
/// it), in metres and degrees: what the hand-off into it gets wrong, without the errors of the
/// chain up to that camera.
fn local_error(scene: &Scene, placements: &[Option<Placement>]) -> Option<(f64, f64)> {
    let m = scene.mounted();
    let (prev, mounted) = (
        placements.get(m - 1)?.as_ref()?,
        placements.get(m)?.as_ref()?,
    );
    let (_, t_prev, y_prev) = scene.yard.cameras[m - 1];
    let (_, t_m, y_m) = scene.yard.cameras[m];
    let seen = local(prev.position.value, prev.yaw, mounted.position.value);
    let truth = local(t_prev, y_prev, t_m);
    let yaw = wrap((mounted.yaw - prev.yaw) - (y_m - y_prev));
    Some((
        f64::from(dist(seen, truth)),
        f64::from(yaw.abs().to_degrees()),
    ))
}

/// `p` in the frame of a camera at `origin` with heading `yaw`.
fn local(origin: [f32; 2], yaw: f32, p: [f32; 2]) -> [f32; 2] {
    let (dx, dy) = (p[0] - origin[0], p[1] - origin[1]);
    let (s, c) = yaw.sin_cos();
    [dx * c - dy * s, dx * s + dy * c]
}

/// Placed cameras whose way from their true position crosses a wall of the mounting, or that
/// stand inside one.
fn wrong_side(scene: &Scene, placements: &[Option<Placement>]) -> usize {
    placements
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((scene.yard.cameras[i].1, p.as_ref()?.position.value)))
        .filter(|&(truth, at)| scene.walls.iter().any(|w| w.blocks(truth, at)))
        .count()
}

/// Share of the drawn view cone of `placement` that lies behind a wall of the mounting as seen
/// from the camera's true position, percent.
fn through_wall(scene: &Scene, cam: &PinholeCamera, placement: &Placement) -> f64 {
    let (_, truth, _) = scene.yard.cameras[scene.mounted()];
    let samples = cone_samples(cam, placement);
    let hidden = samples
        .iter()
        .filter(|&&p| scene.walls.iter().any(|w| w.blocks(truth, p)))
        .count();
    pct(hidden, samples.len()).unwrap_or(0.0)
}

/// Ground points of the cone drawn for `placement`, as the map draws it (pose::blind_spots).
fn cone_samples(cam: &PinholeCamera, placement: &Placement) -> Vec<[f32; 2]> {
    let (near, far) = reach(cam);
    let half = (cam.cx / cam.f_px).atan();
    let at = placement.position.value;
    let mut out = Vec::new();
    let mut d = near.max(CONE_STEP_M);
    while d <= far {
        let mut a = -half;
        while a <= half {
            let dir = placement.yaw + a;
            out.push([at[0] + dir.sin() * d, at[1] + dir.cos() * d]);
            a += CONE_STEP_RAD;
        }
        d += CONE_STEP_M;
    }
    out
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::DEFAULT_SPACING_S;
    use camdeck_geo::solve::Heading;
    use camdeck_geo::{Estimate, Source};

    #[test]
    fn mounted_report_is_deterministic_and_full() {
        let config = Config::new(8, DEFAULT_SPACING_S);
        let a = evaluate(2, Mounting::InsideCorner, &config);
        assert_eq!(a, evaluate(2, Mounting::InsideCorner, &config));
        assert!(!a.metrics().is_empty());
    }

    fn at(pos: [f32; 2], yaw: f32) -> Option<Placement> {
        Some(Placement {
            position: Estimate {
                value: pos,
                cov: [[0.0; 2]; 2],
                source: Source::Default,
            },
            yaw,
            yaw_var: 0.0,
            heading: Heading::Reference,
        })
    }

    #[test]
    fn only_a_pose_behind_the_wall_is_on_the_wrong_side() {
        for how in Mounting::ALL {
            let yard = mounted_yard(3, how);
            let walls = yard.obstacles[synth_base_obstacles(3)..].to_vec();
            let scene = Scene {
                yard: &yard,
                walls: &walls,
                cams: &[],
            };
            let mut placed: Vec<_> = yard.cameras.iter().map(|c| at(c.1, c.2)).collect();
            assert_eq!(wrong_side(&scene, &placed), 0, "{how:?}");
            if how == Mounting::WallOut {
                let (_, pos, yaw) = yard.cameras[scene.mounted()];
                placed[scene.mounted()] = at([pos[0] - yaw.sin(), pos[1] - yaw.cos()], yaw);
                assert_eq!(wrong_side(&scene, &placed), 1);
            }
        }
    }
}
