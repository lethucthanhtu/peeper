//! A measured or assumed value together with its uncertainty and where it came from.

/// Covariance type for a value: a variance for a scalar, a 2x2 matrix for a 2D point.
pub trait CovOf {
    /// Uncertainty of the value.
    type Cov;
}

impl CovOf for f32 {
    /// Variance.
    type Cov = f32;
}

impl CovOf for [f32; 2] {
    /// 2x2 covariance (position errors are not round).
    type Cov = [[f32; 2]; 2];
}

/// How an estimate was obtained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Source {
    /// Measured automatically by the given method.
    Auto(Method),
    /// Entered or corrected by the owner.
    OwnerSet,
    /// A built-in default, not measured.
    Default,
}

/// Automatic measurement methods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Method {
    /// Vanishing points of straight lines in the scene.
    VanishingPoint,
    /// Foot and head points of standing people.
    PersonHeight,
    /// Monocular depth model used as a scale prior.
    DepthPrior,
    /// Features matched between overlapping views.
    SharedFeatures,
    /// Exit and entry zones with transit times between cameras.
    Transit,
}

/// A value with its covariance and source.
///
/// With the `serde` feature the covariance type is bounded explicitly because it is an associated
/// type (`T::Cov`), which the derive cannot infer.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(bound(
        serialize = "T: serde::Serialize, T::Cov: serde::Serialize",
        deserialize = "T: serde::Deserialize<'de>, T::Cov: serde::Deserialize<'de>"
    ))
)]
pub struct Estimate<T: CovOf> {
    /// Best estimate.
    pub value: T,
    /// Uncertainty of `value`.
    pub cov: T::Cov,
    /// Where the estimate came from.
    pub source: Source,
}

/// Coarse confidence shown to the owner instead of numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ConfidenceLabel {
    /// Relative error above 30 %. Was `Rough`; the alias reads data written before the rename.
    #[cfg_attr(feature = "serde", serde(alias = "Rough"))]
    Low,
    /// Relative error from 10 % to 30 %.
    Fair,
    /// Relative error below 10 %.
    Good,
}

impl Estimate<f32> {
    /// Standard deviation divided by the magnitude of the value; infinite when the value is zero
    /// or when the value or variance is not finite.
    pub fn relative_sigma(&self) -> f32 {
        if self.value == 0.0 || !self.value.is_finite() || !self.cov.is_finite() {
            return f32::INFINITY;
        }
        self.cov.max(0.0).sqrt() / self.value.abs()
    }

    /// Confidence label for the relative sigma (non-finite inputs count as `Low`).
    pub fn label(&self) -> ConfidenceLabel {
        let s = self.relative_sigma();
        if s < 0.10 {
            ConfidenceLabel::Good
        } else if s <= 0.30 {
            ConfidenceLabel::Fair
        } else {
            ConfidenceLabel::Low
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_relative_sigma(sigma: f32) -> Estimate<f32> {
        Estimate {
            value: 10.0,
            cov: (10.0 * sigma).powi(2),
            source: Source::Default,
        }
    }

    #[test]
    fn labels() {
        assert_eq!(with_relative_sigma(0.35).label(), ConfidenceLabel::Low);
        assert_eq!(with_relative_sigma(0.2).label(), ConfidenceLabel::Fair);
        assert_eq!(with_relative_sigma(0.05).label(), ConfidenceLabel::Good);
    }

    #[test]
    fn zero_value_is_rough() {
        let e = Estimate {
            value: 0.0,
            cov: 1.0,
            source: Source::Default,
        };
        assert_eq!(e.label(), ConfidenceLabel::Low);
    }

    #[test]
    fn non_finite_value_or_variance_is_rough() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for (value, cov) in [(bad, 1.0), (10.0, bad), (bad, bad)] {
                let e = Estimate {
                    value,
                    cov,
                    source: Source::Default,
                };
                assert_eq!(e.relative_sigma(), f32::INFINITY, "{value} {cov}");
                assert_eq!(e.label(), ConfidenceLabel::Low, "{value} {cov}");
            }
        }
    }

    #[test]
    fn point_estimate_holds_a_matrix() {
        let e = Estimate {
            value: [1.0, 2.0],
            cov: [[1.0, 0.0], [0.0, 4.0]],
            source: Source::Auto(Method::Transit),
        };
        assert_eq!(e, e);
    }

    /// The types the site files store implement both serde traits (compile-time check; the
    /// covariance of a point is an array of arrays).
    #[cfg(feature = "serde")]
    #[test]
    fn estimates_are_serde_types() {
        fn both<T: serde::Serialize + serde::de::DeserializeOwned>() {}
        both::<Estimate<f32>>();
        both::<Estimate<[f32; 2]>>();
        both::<Source>();
        both::<Method>();
        both::<ConfidenceLabel>();
    }
}
