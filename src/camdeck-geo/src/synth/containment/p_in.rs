//! The containment cue: a fixed-seed Monte Carlo share of position draws inside a footprint.

use super::{ContainmentCase, P_IN_DRAWS, keyed, normal};
use crate::synth::Polygon;

/// Salt of the p_in stream, apart from the case-construction salts.
const P_IN_SALT: u64 = 0x911D_0C0F_FEE5_EED0;

/// Probability that a draw from `N(position, sigma^2 I)` falls inside any footprint.
///
/// [`P_IN_DRAWS`] draws from a generator keyed on the case seed, camera, replicate and kind, so
/// the value is the same on every call. A case with no footprint gives 0.
pub fn p_in(case: &ContainmentCase) -> f32 {
    let polygons: Vec<Polygon> = case
        .footprints
        .iter()
        .map(|points| Polygon {
            points: points.clone(),
        })
        .collect();
    if polygons.is_empty() {
        return 0.0;
    }
    let mut rng = keyed(
        case.seed,
        P_IN_SALT ^ case.kind.salt(),
        case.camera,
        case.replicate,
    );
    let inside = (0..P_IN_DRAWS)
        .filter(|_| {
            let p = [
                case.position[0] + case.sigma_m * normal(&mut rng),
                case.position[1] + case.sigma_m * normal(&mut rng),
            ];
            polygons.iter().any(|polygon| polygon.contains(p))
        })
        .count();
    inside as f32 / P_IN_DRAWS as f32
}
