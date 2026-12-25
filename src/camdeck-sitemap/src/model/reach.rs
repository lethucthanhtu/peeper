//! How far a PTZ camera can turn, learned from a panorama scan (ADR-0064 P1).
//!
//! A scan gives a pan range around the camera's home position. The range is shown to the owner
//! as a rounded span and a word, never as a bare precise number: the [`Estimate`] on the span makes
//! the confidence label (rough, fair or good) come out of the same rule as every other value
//! on the map.

use std::ops::RangeInclusive;

use camdeck_geo::{ConfidenceLabel, Estimate, Method, Source};
use serde::{Deserialize, Serialize};

/// Widest a pan range can be: a full turn.
const FULL_TURN_DEG: f32 = 360.0;
/// Registered share of frames from which the range is good, when the scan was not cut short.
const GOOD_SHARE: f32 = 0.9;
/// Registered share of frames from which the range is fair.
const FAIR_SHARE: f32 = 0.6;
/// Relative sigma that makes the label good (the rule says below 0.10).
const GOOD_SIGMA: f32 = 0.05;
/// Relative sigma that makes the label fair (the rule says 0.10 to 0.30).
const FAIR_SIGMA: f32 = 0.20;
/// Relative sigma that makes the label rough (the rule says above 0.30).
const ROUGH_SIGMA: f32 = 0.50;
/// Horizontal fields of view a frame can have, degrees. Narrower is a zoomed-in lens and wider a
/// fisheye; the stitch models neither, so such a value means its focal length went wrong.
pub const FRAME_HFOV_DEG: RangeInclusive<f64> = 20.0..=130.0;

/// The pan range a PTZ camera was seen to cover, in degrees around its home position.
///
/// `from_deg` is the left end and `to_deg` the right end, both relative to home (0 is the
/// direction the camera faces at home, positive is to the right). The confidence is kept as an
/// [`Estimate`] over the span so [`Estimate::label`] gives the word to show; build it with
/// [`PanReach::from_scan`] rather than by hand.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanReach {
    /// Left end of the range, degrees from home.
    pub from_deg: f32,
    /// Right end of the range, degrees from home.
    pub to_deg: f32,
    /// The span (`to_deg - from_deg`) with how sure the scan is of it.
    pub confidence: Estimate<f32>,
    /// The horizontal field of view of one frame, degrees, as the stitch of the scan measured
    /// it; `None` when it gave none, as in a file from before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hfov_deg: Option<Estimate<f32>>,
}

impl PanReach {
    /// The reach of one finished scan, or `None` when the range is not usable: an end that is
    /// not a number, an end that comes before the start, an empty range or one wider than a
    /// full turn.
    ///
    /// `registered_share` is the share of frames the stitch could place, from 0 to 1.
    /// The confidence label is encoded in the sigma of the span:
    /// - good when at least 90 % of the frames were placed and the scan was not cut short
    ///   (`budget_cut` false);
    /// - fair from 60 %, or when the scan was cut short but still placed 90 %;
    /// - rough below that.
    pub fn from_scan(
        from_deg: f32,
        to_deg: f32,
        registered_share: f32,
        budget_cut: bool,
    ) -> Option<Self> {
        let span = to_deg - from_deg;
        let usable = from_deg.is_finite()
            && to_deg.is_finite()
            && span > 0.0
            && span <= FULL_TURN_DEG
            && registered_share.is_finite();
        if !usable {
            return None;
        }
        let sigma = if registered_share >= GOOD_SHARE && !budget_cut {
            GOOD_SIGMA
        } else if registered_share >= FAIR_SHARE {
            FAIR_SIGMA
        } else {
            ROUGH_SIGMA
        };
        Some(Self {
            from_deg,
            to_deg,
            confidence: Estimate {
                value: span,
                cov: (sigma * span) * (sigma * span),
                source: Source::Auto(Method::SharedFeatures),
            },
            hfov_deg: None,
        })
    }

    /// The reach with the field of view the scan's stitch measured, which is fair at best
    /// (ADR-0078). A value that is missing, not a number or outside [`FRAME_HFOV_DEG`] changes
    /// nothing.
    #[must_use]
    pub fn with_hfov(mut self, deg: Option<f64>) -> Self {
        if let Some(deg) = deg.filter(|deg| FRAME_HFOV_DEG.contains(deg)) {
            let value = deg as f32;
            self.hfov_deg = Some(Estimate {
                value,
                cov: (FAIR_SIGMA * value) * (FAIR_SIGMA * value),
                source: Source::Auto(Method::SharedFeatures),
            });
        }
        self
    }

    /// This reach, with the field of view of the `older` one when this scan measured none.
    #[must_use]
    pub(super) fn or_hfov_of(mut self, older: Option<&Self>) -> Self {
        self.hfov_deg = self.hfov_deg.or(older.and_then(|o| o.hfov_deg));
        self
    }

    /// How wide the range is, degrees.
    pub fn span_deg(&self) -> f32 {
        self.confidence.value
    }

    /// The word for how sure the scan is of the range.
    pub fn label(&self) -> ConfidenceLabel {
        self.confidence.label()
    }
}
