//! The product's mount guess (`camdeck_sitemap::mount::guess`, ADR-0073) on a containment case,
//! so the gate table can show today's guess as the baseline of the inside/outside gates.

use camdeck_geo::synth::{ContainmentCase, Decision};
use camdeck_geo::{Estimate, Method, Source};
use camdeck_sitemap::model::{HeightRange, Mount, Provenance, Spatial, Structure, StructureKind};
use camdeck_sitemap::mount::{ASK_BELOW, Cues, guess};
use serde_json::Map;

/// Confidence of a detected footprint of the fixture.
const FOOTPRINT_CONFIDENCE: f32 = 0.9;
/// One standard deviation of a footprint outline of the fixture, metres.
const FOOTPRINT_SIGMA_M: f32 = 0.3;

/// The product's call on `case` with the open-sky share `sky`: inside or outside when the guess
/// reaches [`ASK_BELOW`], otherwise undecided (the product would ask).
pub fn decide(case: &ContainmentCase, sky: Option<f32>) -> Decision {
    let g = guess(&spatial(case), &position(case), Cues { sky });
    match g.mount {
        _ if g.confidence < ASK_BELOW => Decision::Undecided,
        Mount::Indoor => Decision::Inside,
        Mount::Outdoor => Decision::Outside,
        Mount::OnWall { .. } | Mount::Unknown => Decision::Undecided,
    }
}

/// The case's footprints as detected buildings.
fn spatial(case: &ContainmentCase) -> Spatial {
    let structures = case
        .footprints
        .iter()
        .zip(1..)
        .map(|(points, id)| Structure {
            id,
            kind: StructureKind::Building,
            points: points.clone(),
            height: HeightRange::default(),
            source: Provenance::Detected,
            confidence: FOOTPRINT_CONFIDENCE,
            uncertainty_m: FOOTPRINT_SIGMA_M,
            replaces: None,
            seen_by: Vec::new(),
            extra: Map::new(),
        })
        .collect();
    Spatial {
        structures,
        ..Spatial::default()
    }
}

/// The case's position estimate; a defaulted one has the Default source, as the app's would.
fn position(case: &ContainmentCase) -> Estimate<[f32; 2]> {
    let var = case.sigma_m * case.sigma_m;
    Estimate {
        value: case.position,
        cov: [[var, 0.0], [0.0, var]],
        source: if case.defaulted {
            Source::Default
        } else {
            Source::Auto(Method::Transit)
        },
    }
}
