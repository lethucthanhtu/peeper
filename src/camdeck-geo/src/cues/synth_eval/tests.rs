//! Accuracy of the estimator on synthetic yards seen through the perception adapter.

use super::adapter::{cues_from_yard, cues_no_structure};
use super::metrics::{Score, best_match, score, summarise};
use crate::cues::{CueSet, Findings, FoundKind, FoundStructure, estimate};
use crate::synth::{Yard3d, yard3d};

/// Seeds of the accuracy run.
const SEEDS: u64 = 25;
/// Elevation added to one camera's top edges to make the cameras disagree, radians (8 degrees).
const CONFLICT_RAD: f32 = 8.0 * core::f32::consts::PI / 180.0;

/// One-line description of what was found, for the per-seed diagnostics.
fn describe(f: &FoundStructure) -> String {
    format!(
        "{:?} pts={:?} h=[{:?},{:?}] est={:?} cams={:?} conf={:.2}",
        f.kind,
        f.points,
        f.height.min_m,
        f.height.max_m,
        f.height.estimate.map(|e| e.value),
        f.cameras,
        f.confidence
    )
}

fn scores_of(y: &Yard3d, findings: &Findings, seed: u64, all: &mut Vec<Score>) {
    let scores = score(y, findings);
    for t in &y.structures {
        eprintln!(
            "seed {seed:2} truth {} points {:?} height {:?}",
            t.id, t.points, t.height_m
        );
    }
    for s in &scores {
        eprintln!(
            "seed {seed:2} truth {} {} iou {:.2} matched {} height_err {:?}",
            s.id,
            if s.building { "building" } else { "wall" },
            s.iou,
            s.matched,
            s.height_err
        );
    }
    for f in &findings.structures {
        eprintln!("seed {seed:2}   found {}", describe(f));
    }
    all.extend(scores);
}

#[test]
fn accuracy_over_yard3d_seeds() {
    let mut all = Vec::new();
    let mut false_positives = 0;
    for seed in 0..SEEDS {
        let y = yard3d(seed);
        let findings = estimate(&cues_from_yard(&y, seed));
        scores_of(&y, &findings, seed, &mut all);
        let clutter = estimate(&cues_no_structure(seed));
        if !clutter.structures.is_empty() {
            false_positives += 1;
            for f in &clutter.structures {
                eprintln!("seed {seed:2} FALSE POSITIVE {}", describe(f));
            }
        }
    }
    let summary = summarise(&all);
    let fp_rate = false_positives as f32 / SEEDS as f32;
    eprintln!(
        "wall IoU mean {:.3}, building IoU mean {:.3}, height error median {:?}, \
         recall {:.3}, FP rate {:.3}",
        summary.wall_iou, summary.building_iou, summary.height_err, summary.recall, fp_rate
    );
    assert!(
        summary.wall_iou >= 0.75,
        "wall IoU mean {}",
        summary.wall_iou
    );
    assert!(
        summary.building_iou >= 0.7,
        "building IoU mean {}",
        summary.building_iou
    );
    let (median, _) = summary.height_err.unwrap_or((f32::MAX, 0));
    assert!(median <= 0.20, "median height error {median}");
    assert!(summary.recall >= 0.90, "recall {}", summary.recall);
    assert!(fp_rate <= 0.10, "FP rate {fp_rate}");
}

/// Width of a found height range, when both ends are bounded.
fn width(f: &FoundStructure) -> Option<f32> {
    Some(f.height.max_m? - f.height.min_m?)
}

/// Adds `CONFLICT_RAD` to every top edge of `camera`.
fn disagree(cues: &CueSet, camera: u32) -> CueSet {
    let mut out = cues.clone();
    for t in out.top_edges.iter_mut().filter(|t| t.camera == camera) {
        t.elevation_rad += CONFLICT_RAD;
    }
    out
}

#[test]
fn conflicting_cues_widen_height_range() {
    let mut checked = 0;
    for seed in 0..SEEDS {
        let y = yard3d(seed);
        let cues = cues_from_yard(&y, seed);
        let findings = estimate(&cues);
        let Some(truth) = y.structures.iter().find(|s| s.building) else {
            continue;
        };
        let Some((found, _)) = best_match(truth, &findings).filter(|(f, iou)| {
            f.kind == FoundKind::Building
                && *iou >= super::metrics::MATCH_IOU
                && f.support.top_edges >= 2
        }) else {
            continue;
        };
        let Some(before) = width(found) else {
            continue;
        };
        // A sighting measures only the nearest structure on its bearing, so not every camera that
        // sees the building measures it: try each camera that has a top edge, keep the widest range.
        let widest = found
            .cameras
            .iter()
            .filter(|c| cues.top_edges.iter().any(|t| t.camera == **c))
            .filter_map(|&camera| {
                let after = estimate(&disagree(&cues, camera));
                let (building, _) = best_match(truth, &after)?;
                Some((camera, width(building)?))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((camera, after_width)) = widest else {
            continue;
        };
        eprintln!(
            "seed {seed:2} camera {camera}: height range width {before:.2} -> {after_width:.2}"
        );
        assert!(
            after_width > before,
            "seed {seed}: {before} -> {after_width}"
        );
        checked += 1;
    }
    assert!(
        checked > 0,
        "no seed had a building with two top-edge sightings"
    );
}
