//! Height measurements of one structure and their fusion into a range.

use super::HeightBound;
use crate::estimate::{Estimate, Method, Source};

/// Measurements further apart than this many combined standard deviations conflict.
const CONFLICT_SIGMAS: f32 = 3.0;
/// The range covers this many standard deviations each side of the fused value.
const RANGE_SIGMAS: f32 = 2.0;

/// One height measurement of a structure, metres above the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum HeightObs {
    /// A measured height with its standard deviation.
    Measured { value: f32, sigma: f32 },
    /// The structure is at least this tall (a person vanished behind it).
    AtLeast(f32),
}

/// Fuses `obs` into a range: inverse-variance mean with ±2σ when the measurements agree, the
/// union of their ±2σ intervals when they conflict, a lower bound alone from `AtLeast`, and
/// unknown with nothing.
pub(super) fn fuse(obs: &[HeightObs]) -> HeightBound {
    let measured: Vec<(f32, f32)> = obs
        .iter()
        .filter_map(|o| match *o {
            HeightObs::Measured { value, sigma }
                if value.is_finite() && sigma.is_finite() && sigma > 0.0 =>
            {
                Some((value, sigma))
            }
            _ => None,
        })
        .collect();
    let floor = obs
        .iter()
        .filter_map(|o| match *o {
            HeightObs::AtLeast(v) if v.is_finite() && v > 0.0 => Some(v),
            _ => None,
        })
        .reduce(f32::max);
    let mut bound = match fuse_measured(&measured) {
        Some((lo, hi, est)) => HeightBound {
            min_m: Some(lo.max(0.0)),
            max_m: Some(hi.max(0.0)),
            estimate: Some(est),
        },
        None => HeightBound::default(),
    };
    if let Some(floor) = floor {
        bound.min_m = Some(bound.min_m.map_or(floor, |m| m.max(floor)));
        if let Some(max) = bound.max_m {
            bound.max_m = Some(max.max(floor));
        }
    }
    bound
}

fn fuse_measured(m: &[(f32, f32)]) -> Option<(f32, f32, Estimate<f32>)> {
    if m.is_empty() {
        return None;
    }
    let w: f32 = m.iter().map(|(_, s)| 1.0 / (s * s)).sum();
    let mean = m.iter().map(|(v, s)| v / (s * s)).sum::<f32>() / w;
    let sigma = (1.0 / w).sqrt();
    let conflict = m
        .iter()
        .any(|(v, s)| (v - mean).abs() > CONFLICT_SIGMAS * s.hypot(sigma));
    let (lo, hi, sigma) = if conflict {
        let lo = m
            .iter()
            .map(|(v, s)| v - RANGE_SIGMAS * s)
            .fold(f32::MAX, f32::min);
        let hi = m
            .iter()
            .map(|(v, s)| v + RANGE_SIGMAS * s)
            .fold(f32::MIN, f32::max);
        (lo, hi, (hi - lo) / (2.0 * RANGE_SIGMAS))
    } else {
        (
            mean - RANGE_SIGMAS * sigma,
            mean + RANGE_SIGMAS * sigma,
            sigma,
        )
    };
    let value = 0.5 * (lo + hi);
    Some((
        lo,
        hi,
        Estimate {
            value,
            cov: sigma * sigma,
            source: Source::Auto(Method::SharedFeatures),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_never_inverts_for_heights_below_ground() {
        for value in [-5.0, -1.0, -0.1, 0.0, 0.1, 1.0, 3.0] {
            for sigma in [0.01, 0.1, 1.0] {
                let h = fuse(&[HeightObs::Measured { value, sigma }]);
                let (lo, hi) = (h.min_m.unwrap_or(f32::NAN), h.max_m.unwrap_or(f32::NAN));
                assert!(lo <= hi, "value {value} sigma {sigma}: {h:?}");
                assert!(lo >= 0.0, "value {value} sigma {sigma}: {h:?}");
            }
        }
    }

    #[test]
    fn range_stays_ordered_with_a_floor() {
        let h = fuse(&[
            HeightObs::Measured {
                value: -2.0,
                sigma: 0.1,
            },
            HeightObs::AtLeast(1.5),
        ]);
        assert!(h.min_m <= h.max_m, "{h:?}");
        assert_eq!(h.min_m, Some(1.5));
    }
}
