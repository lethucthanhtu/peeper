//! Construction of the containment cases from a yard's truth.

use super::Rng;
use super::{CaseKind, CaseLabel, ContainmentCase, keyed, normal};
use crate::synth::{CameraMountTruth, Yard3d, yard3d};

/// Position noise levels of a measured camera, metres.
const SIGMAS: [f32; 3] = [0.3, 1.0, 3.0];
/// Reported sigma of an unlinked camera, metres (covariance 36 m2).
const UNLINKED_SIGMA_M: f32 = 6.0;
/// Box an unlinked position is drawn in, metres (x, y).
const UNLINKED_BOX_M: [f32; 2] = [40.0, 30.0];

/// What every kind starts from: the camera, its label and the true building outlines.
struct Base {
    seed: u64,
    camera: usize,
    replicate: usize,
    label: CaseLabel,
    truth: [f32; 2],
    buildings: Vec<Vec<[f32; 2]>>,
}

/// Every case of the fixture for yard `seed`, `replicates` of each kind per labelled camera.
///
/// Cameras with an indoor or outdoor mount are labelled; on-wall and unknown yard cameras are
/// skipped. The order is camera, replicate, kind.
pub fn containment_cases(seed: u64, replicates: usize) -> Vec<ContainmentCase> {
    let yard = yard3d(seed);
    let buildings = building_outlines(&yard);
    let mut out = Vec::new();
    for (camera, truth) in yard.cameras.iter().enumerate() {
        let label = match truth.mount {
            CameraMountTruth::Indoor => CaseLabel::Inside,
            CameraMountTruth::Outdoor => CaseLabel::Outside,
            CameraMountTruth::OnWall { .. } | CameraMountTruth::Unknown => continue,
        };
        for replicate in 0..replicates {
            let base = Base {
                seed,
                camera,
                replicate,
                label,
                truth: truth.camera.1,
                buildings: buildings.clone(),
            };
            let kinds = [
                CaseKind::Clean,
                CaseKind::NoFootprint,
                CaseKind::WrongFootprint,
                CaseKind::OnWall,
                CaseKind::Unlinked,
                CaseKind::NoWallCue,
            ];
            for kind in kinds {
                if kind == CaseKind::NoWallCue && truth.wall_cue_visible {
                    continue;
                }
                out.extend(build(kind, &base));
            }
        }
    }
    out
}

/// The outlines of the yard's buildings.
fn building_outlines(yard: &Yard3d) -> Vec<Vec<[f32; 2]>> {
    yard.structures
        .iter()
        .filter(|s| s.building)
        .map(|s| s.points.clone())
        .collect()
}

/// One case of `kind`; `None` when the yard has no building the kind needs.
fn build(kind: CaseKind, base: &Base) -> Option<ContainmentCase> {
    let mut rng = keyed(base.seed, kind.salt(), base.camera, base.replicate);
    let case = |label, truth, position, sigma_m, defaulted, footprints| ContainmentCase {
        seed: base.seed,
        camera: base.camera,
        replicate: base.replicate,
        kind,
        label,
        truth,
        position,
        sigma_m,
        defaulted,
        footprints,
    };
    Some(match kind {
        CaseKind::Clean => {
            let (position, sigma) = measured(&mut rng, base.truth);
            case(
                base.label,
                base.truth,
                position,
                sigma,
                false,
                base.buildings.clone(),
            )
        }
        CaseKind::NoFootprint | CaseKind::NoWallCue => {
            let (position, sigma) = measured(&mut rng, base.truth);
            case(base.label, base.truth, position, sigma, false, Vec::new())
        }
        CaseKind::WrongFootprint => {
            let (position, sigma) = measured(&mut rng, base.truth);
            let wrong = base
                .buildings
                .iter()
                .map(|outline| distort(&mut rng, outline))
                .collect();
            case(base.label, base.truth, position, sigma, false, wrong)
        }
        CaseKind::OnWall => {
            let truth = point_on_outline(&mut rng, base.buildings.first()?)?;
            let (position, sigma) = measured(&mut rng, truth);
            case(
                CaseLabel::OnWall,
                truth,
                position,
                sigma,
                false,
                base.buildings.clone(),
            )
        }
        CaseKind::Unlinked => {
            let centre = centroid(base.buildings.first()?)?;
            let position = [
                centre[0] + rng.range(-0.5, 0.5) * UNLINKED_BOX_M[0],
                centre[1] + rng.range(-0.5, 0.5) * UNLINKED_BOX_M[1],
            ];
            case(
                base.label,
                base.truth,
                position,
                UNLINKED_SIGMA_M,
                true,
                base.buildings.clone(),
            )
        }
    })
}

/// A position measured with a noise level drawn from [`SIGMAS`], and that level.
fn measured(rng: &mut Rng, truth: [f32; 2]) -> ([f32; 2], f32) {
    let sigma = SIGMAS[rng.below(SIGMAS.len())];
    let x = truth[0] + sigma * normal(rng);
    let y = truth[1] + sigma * normal(rng);
    ([x, y], sigma)
}

/// Mean of the corners, or `None` for an empty outline.
fn centroid(outline: &[[f32; 2]]) -> Option<[f32; 2]> {
    if outline.is_empty() {
        return None;
    }
    let n = outline.len() as f32;
    Some([
        outline.iter().map(|p| p[0]).sum::<f32>() / n,
        outline.iter().map(|p| p[1]).sum::<f32>() / n,
    ])
}

/// The outline scaled 0.6-1.4 about its centroid, then shifted 2-5 m in x (either way) and up to
/// 3 m in y.
fn distort(rng: &mut Rng, outline: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let Some(c) = centroid(outline) else {
        return Vec::new();
    };
    let scale = rng.range(0.6, 1.4);
    let dx = rng.sign() * rng.range(2.0, 5.0);
    let dy = rng.range(-3.0, 3.0);
    outline
        .iter()
        .map(|p| {
            [
                c[0] + (p[0] - c[0]) * scale + dx,
                c[1] + (p[1] - c[1]) * scale + dy,
            ]
        })
        .collect()
}

/// A uniform point on the closed outline's perimeter.
fn point_on_outline(rng: &mut Rng, outline: &[[f32; 2]]) -> Option<[f32; 2]> {
    let edges: Vec<([f32; 2], [f32; 2])> = outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|(a, b)| (*a, *b))
        .collect();
    let length = |e: &([f32; 2], [f32; 2])| (e.1[0] - e.0[0]).hypot(e.1[1] - e.0[1]);
    let total: f32 = edges.iter().map(length).sum();
    if total <= 0.0 {
        return None;
    }
    let mut at = rng.range(0.0, total);
    for edge in &edges {
        let len = length(edge);
        if at <= len && len > 0.0 {
            let t = at / len;
            return Some([
                edge.0[0] + t * (edge.1[0] - edge.0[0]),
                edge.0[1] + t * (edge.1[1] - edge.0[1]),
            ]);
        }
        at -= len;
    }
    edges.last().map(|e| e.1)
}
