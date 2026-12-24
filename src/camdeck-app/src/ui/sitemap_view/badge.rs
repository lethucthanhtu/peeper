//! The confidence badge of each camera's position on the map (ADR-0078 S1, M2D-04): a level
//! (Good, Fair or Low), where the position came from (auto, Owner, default) and a short "why".
//!
//! The rule, in one place:
//!
//! - **Levels from a confidence `c`** (T1): Good when `c >= 0.85`, Fair from `0.60`, Low below.
//!   In S1 only the owner's word is Good, so the app uses the Fair cutoff alone.
//! - **Position**, from its source and its 90 % radius `r90 = 2.146 · σ`, where `σ` is the square
//!   root of the largest eigenvalue of the position covariance (site metres):
//!   - set by the owner: Good, Owner. The owner's word is the evidence.
//!   - the camera the map is measured from: Fair, default. It is the map's zero, not a
//!     measurement.
//!   - worked out by the app with `r90 <= 4 m`: Fair, auto. It is capped at Fair: S1 has no
//!     calibration evidence, and a badge never says Good without evidence.
//!   - worked out with `r90 > 4 m`, or placed by default (no anchor links it to the others):
//!     not on the map; the camera goes to the tray with the reason.
//! - **Inside or outside** (`iso::place`): the same cap. The owner's word is Good; the app's own
//!   guess (mount estimate or position) is at most Fair.

use camdeck_geo::{ConfidenceLabel, Estimate, Source};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::SiteFile;
use camdeck_sitemap::pose::CameraPose;

use super::words;
use crate::i18n::map::badge::{self as say, Word};

/// From this confidence a value is Fair; below it is Low.
pub const FAIR_AT: f32 = 0.60;
/// A position whose 90 % radius is above this many metres is too unsure to draw.
pub const FAIR_R90_M: f32 = 4.0;
/// The 90 % radius of a round 2D normal, in standard deviations: `sqrt(-2 ln 0.1)`.
const R90_PER_SIGMA: f32 = 2.146;

/// A badge: how sure, from where, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    pub level: ConfidenceLabel,
    /// [`Word::Auto`], [`Word::Owner`] or [`Word::Default`].
    pub source: Word,
    /// One sentence, in the app language.
    pub why: String,
}

impl Badge {
    /// "Fair · Auto", or "100% · Owner".
    pub fn text(&self) -> String {
        say::badge(&sureness(self.level, Some(self.source)), self.source)
    }
}

/// How sure a badge is, for every text that says it: "100%" for the owner's word, which is taken
/// as it is, else Good, Fair or Low.
pub fn sureness(level: ConfidenceLabel, source: Option<Word>) -> String {
    if source == Some(Word::Owner) {
        return format!("{}%", say::OWNER_PERCENT);
    }
    words::word(level).to_owned()
}

/// Why a camera is in the tray and not on the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unlinked {
    /// No measurement ties it to the other cameras.
    NotLinked,
    /// It was placed, but only to within this 90 % radius, metres.
    TooUnsure(f32),
}

impl Unlinked {
    /// The short reason shown in the tray.
    pub fn reason(self) -> String {
        match self {
            Self::NotLinked => say::t(Word::NotLinked).to_owned(),
            Self::TooUnsure(r) => say::too_unsure(&words::num(r)),
        }
    }
}

/// The badge of the position of `camera` at `pose`, or why it is not on the map.
pub fn position(site: &SiteFile, camera: &CameraKey, pose: &CameraPose) -> Result<Badge, Unlinked> {
    match pose.xy.source {
        Source::OwnerSet => Ok(Badge {
            level: ConfidenceLabel::Good,
            source: Word::Owner,
            why: say::t(Word::WhyOwnerPosition).to_owned(),
        }),
        _ if *camera == site.origin.camera => Ok(Badge {
            level: ConfidenceLabel::Fair,
            source: Word::Default,
            why: say::t(Word::WhyOrigin).to_owned(),
        }),
        Source::Default => Err(Unlinked::NotLinked),
        Source::Auto(_) => match r90_m(&pose.xy) {
            Some(r) if r <= FAIR_R90_M => Ok(Badge {
                level: ConfidenceLabel::Fair,
                source: Word::Auto,
                why: say::why_auto(&words::num(r)),
            }),
            Some(r) => Err(Unlinked::TooUnsure(r)),
            None => Err(Unlinked::NotLinked),
        },
    }
}

/// Whether `camera` at `pose` is drawn on the map (else it is in the tray).
pub fn linked(site: &SiteFile, camera: &CameraKey, pose: &CameraPose) -> bool {
    position(site, camera, pose).is_ok()
}

/// Where `camera` is drawn on the map (its first view), or `None` when it is in the tray or not
/// on the map at all.
pub fn drawn_at(site: &SiteFile, camera: &CameraKey) -> Option<[f32; 2]> {
    let (view, pose) = site.cameras.iter().find(|(v, _)| v.camera == *camera)?;
    linked(site, &view.camera, pose).then_some(pose.xy.value)
}

/// The 90 % radius of a position, metres; `None` when its covariance is not a number.
fn r90_m(xy: &Estimate<[f32; 2]>) -> Option<f32> {
    let [[a, b], [_, d]] = xy.cov;
    // The largest eigenvalue of the symmetric 2x2 covariance.
    let half_trace = (a + d) / 2.0;
    let gap = (((a - d) / 2.0).powi(2) + b * b).sqrt();
    let widest = half_trace + gap;
    widest
        .is_finite()
        .then(|| widest.max(0.0).sqrt() * R90_PER_SIGMA)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owner_s_word_is_a_percentage() {
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let good = ConfidenceLabel::Good;
        assert_eq!(sureness(good, Some(Word::Owner)), "100%");
        assert_eq!(sureness(good, Some(Word::Auto)), "Good");
        assert_eq!(sureness(good, None), "Good");
    }

    #[test]
    fn the_radius_uses_the_widest_axis() {
        let mut xy = Estimate {
            value: [0.0, 0.0],
            cov: [[4.0, 0.0], [0.0, 1.0]],
            source: Source::Default,
        };
        let r = r90_m(&xy).unwrap();
        assert!((r - 2.0 * R90_PER_SIGMA).abs() < 1e-4, "{r}");
        xy.cov = [[f32::NAN, 0.0], [0.0, 1.0]];
        assert_eq!(r90_m(&xy), None);
    }
}
