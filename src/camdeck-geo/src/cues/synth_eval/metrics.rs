//! Scores of the findings against the truth structures of a yard.

use super::geom::{V2, dist, inside, sub};
use crate::cues::{Findings, FoundKind, FoundStructure};
use crate::synth::{StructureTruth, Yard3d};

/// A match needs at least this overlap.
pub(super) const MATCH_IOU: f32 = 0.5;
/// A found wall turned more than this from the truth wall scores 0, radians (10 degrees).
const MAX_ANGLE_RAD: f32 = 10.0 * core::f32::consts::PI / 180.0;
/// A found wall whose points lie farther than this from the truth line on average scores 0.
const MAX_OFFSET_M: f32 = 0.5;
/// Cell size of the footprint raster, metres.
const CELL_M: f32 = 0.1;

/// How one truth structure fared.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Score {
    /// The truth structure id.
    pub id: u32,
    /// True for a building.
    pub building: bool,
    /// Overlap with the best found structure of the same kind; 0 when nothing was found.
    pub iou: f32,
    /// Whether `iou` reaches [`MATCH_IOU`].
    pub matched: bool,
    /// Relative height error of the matched structure, when it has a height estimate.
    pub height_err: Option<f32>,
}

/// Overlap of the found wall extent with the truth wall along the truth wall line: the 1-D IoU
/// of the two extents. 0 when the found wall is turned more than 10 degrees or lies on average
/// more than half a metre off the line.
pub(super) fn wall_iou(truth: &[V2], found: &[V2]) -> f32 {
    let (Some(&a), Some(&b)) = (truth.first(), truth.last()) else {
        return 0.0;
    };
    if found.len() < 2 {
        return 0.0;
    }
    let len = dist(a, b);
    if len <= f32::EPSILON {
        return 0.0;
    }
    let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let along = |p: V2| {
        let d = sub(p, a);
        d[0] * u[0] + d[1] * u[1]
    };
    let across = |p: V2| {
        let d = sub(p, a);
        (d[0] * u[1] - d[1] * u[0]).abs()
    };
    let (f0, f1) = (found[0], found[found.len() - 1]);
    let d = sub(f1, f0);
    let fl = d[0].hypot(d[1]);
    if fl <= f32::EPSILON {
        return 0.0;
    }
    let cos = ((d[0] * u[0] + d[1] * u[1]) / fl).abs().clamp(0.0, 1.0);
    if cos.acos() > MAX_ANGLE_RAD {
        return 0.0;
    }
    let offset = found.iter().map(|&p| across(p)).sum::<f32>() / found.len() as f32;
    if offset > MAX_OFFSET_M {
        return 0.0;
    }
    let (lo, hi) = found.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &p| {
        (lo.min(along(p)), hi.max(along(p)))
    });
    let overlap = (hi.min(len) - lo.max(0.0)).max(0.0);
    let union = (hi - lo).max(0.0) + len - overlap;
    if union <= f32::EPSILON {
        0.0
    } else {
        overlap / union
    }
}

/// Area of a polygon by the shoelace formula.
fn area(ring: &[V2]) -> f32 {
    let n = ring.len();
    let twice: f32 = (0..n)
        .map(|i| {
            let (p, q) = (ring[i], ring[(i + 1) % n]);
            p[0] * q[1] - q[0] * p[1]
        })
        .sum();
    twice.abs() / 2.0
}

/// Overlap of two footprints. The intersection is counted on a 0.1 m raster over the truth
/// bounding box (nothing outside it can intersect); the areas are exact.
pub(super) fn footprint_iou(truth: &[V2], found: &[V2]) -> f32 {
    if truth.len() < 3 || found.len() < 3 {
        return 0.0;
    }
    let (lo, hi) = truth
        .iter()
        .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        });
    let (nx, ny) = (
        ((hi[0] - lo[0]) / CELL_M).ceil() as usize,
        ((hi[1] - lo[1]) / CELL_M).ceil() as usize,
    );
    let mut both = 0usize;
    for col in 0..nx {
        for row in 0..ny {
            let c = [
                lo[0] + (col as f32 + 0.5) * CELL_M,
                lo[1] + (row as f32 + 0.5) * CELL_M,
            ];
            if inside(truth, c) && inside(found, c) {
                both += 1;
            }
        }
    }
    let inter = both as f32 * CELL_M * CELL_M;
    let union = area(truth) + area(found) - inter;
    if union <= f32::EPSILON {
        0.0
    } else {
        (inter / union).clamp(0.0, 1.0)
    }
}

/// The IoU of a found structure against a truth structure of the same kind.
fn iou(truth: &StructureTruth, found: &FoundStructure) -> f32 {
    match (truth.building, found.kind) {
        (false, FoundKind::Wall) => wall_iou(&truth.points, &found.points),
        (true, FoundKind::Building) => footprint_iou(&truth.points, &found.points),
        _ => 0.0,
    }
}

/// The found structure that overlaps `truth` most, with its IoU.
pub(super) fn best_match<'a>(
    truth: &StructureTruth,
    findings: &'a Findings,
) -> Option<(&'a FoundStructure, f32)> {
    findings
        .structures
        .iter()
        .map(|f| (f, iou(truth, f)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Scores every truth structure of `y` against `findings`.
pub(super) fn score(y: &Yard3d, findings: &Findings) -> Vec<Score> {
    y.structures
        .iter()
        .map(|t| {
            let best = best_match(t, findings);
            let iou = best.map_or(0.0, |(_, v)| v);
            let matched = iou >= MATCH_IOU;
            let height_err = best
                .filter(|_| matched)
                .and_then(|(f, _)| f.height.estimate)
                .map(|e| (e.value - t.height_m[1]).abs() / t.height_m[1]);
            Score {
                id: t.id,
                building: t.building,
                iou,
                matched,
                height_err,
            }
        })
        .collect()
}

/// Aggregate numbers over many yards.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Summary {
    /// Mean IoU of the truth walls.
    pub wall_iou: f32,
    /// Mean footprint IoU of the truth buildings (reported only).
    pub building_iou: f32,
    /// Median relative height error and the number of samples behind it.
    pub height_err: Option<(f32, usize)>,
    /// Matched truth structures over all truth structures.
    pub recall: f32,
}

fn mean(values: impl Iterator<Item = f32>) -> f32 {
    let (sum, n) = values.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    if n == 0 { 0.0 } else { sum / n as f32 }
}

/// Summarises the scores of all yards.
pub(super) fn summarise(scores: &[Score]) -> Summary {
    let mut errs: Vec<f32> = scores.iter().filter_map(|s| s.height_err).collect();
    errs.sort_by(f32::total_cmp);
    let height_err = (!errs.is_empty()).then(|| {
        let n = errs.len();
        let median = if n % 2 == 1 {
            errs[n / 2]
        } else {
            (errs[n / 2 - 1] + errs[n / 2]) / 2.0
        };
        (median, n)
    });
    Summary {
        wall_iou: mean(scores.iter().filter(|s| !s.building).map(|s| s.iou)),
        building_iou: mean(scores.iter().filter(|s| s.building).map(|s| s.iou)),
        height_err,
        recall: mean(scores.iter().map(|s| f32::from(u8::from(s.matched)))),
    }
}
