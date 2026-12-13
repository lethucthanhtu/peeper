//! Footprint-containment fixture (ADR-0078 section 5e, class G, no pixels).
//!
//! Each case is one camera of a [`yard3d`](crate::synth::yard3d) as an estimator would see it:
//! an estimated position with an isotropic covariance and a list of estimated building
//! footprints. The cue is [`p_in`], the share of position draws that fall inside a footprint,
//! and [`decide`] turns it into inside, outside or undecided against the accept line [`T2`].
//! The label comes from the yard's mount truth and never from a perturbed input, except for the
//! [`CaseKind::OnWall`] kind, whose truth is moved onto the outline.
//! Every perturbation is drawn from a generator keyed on the yard seed, a fixed salt per kind,
//! the camera and the replicate, so the same seed always gives the same cases.

mod cases;
mod p_in;
#[cfg(test)]
mod tests;

use super::rng::Rng;

pub use cases::containment_cases;
pub use p_in::p_in;

/// Accept line T2 of ADR-0078: inside at p_in >= T2, outside at p_in <= 1 - T2.
pub const T2: f32 = 0.80;
/// Monte Carlo draws per p_in.
pub const P_IN_DRAWS: usize = 2000;

/// The true answer for a case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseLabel {
    /// The camera is inside a building.
    Inside,
    /// The camera is outside, away from any building.
    Outside,
    /// The camera sits on the outer face of a building wall.
    OnWall,
}

/// What a case changes in a clean one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseKind {
    /// True footprints, honest position and covariance.
    Clean,
    /// The structure list is empty.
    NoFootprint,
    /// The outline is scaled and shifted but still reported with high confidence.
    WrongFootprint,
    /// The true position lies on a building outline.
    OnWall,
    /// The position is a made-up point with a wide covariance and source Default.
    Unlinked,
    /// A camera with no visible wall cue, whose footprint is dropped.
    NoWallCue,
}

impl CaseKind {
    /// The five hard kinds; [`CaseKind::Clean`] is the clean set.
    pub const HARD: [CaseKind; 5] = [
        CaseKind::NoFootprint,
        CaseKind::WrongFootprint,
        CaseKind::OnWall,
        CaseKind::Unlinked,
        CaseKind::NoWallCue,
    ];

    /// Row name for reports.
    pub fn name(self) -> &'static str {
        match self {
            CaseKind::Clean => "clean",
            CaseKind::NoFootprint => "no footprint",
            CaseKind::WrongFootprint => "wrong footprint",
            CaseKind::OnWall => "on a wall",
            CaseKind::Unlinked => "unlinked",
            CaseKind::NoWallCue => "no wall cue",
        }
    }

    /// Fixed salt that keys this kind's generator.
    pub(super) fn salt(self) -> u64 {
        match self {
            CaseKind::Clean => 0xC1EA_4001_5EED_0001,
            CaseKind::NoFootprint => 0x40F0_07F0_5EED_0002,
            CaseKind::WrongFootprint => 0x3406_6F00_5EED_0003,
            CaseKind::OnWall => 0x0A11_0A11_5EED_0004,
            CaseKind::Unlinked => 0x0711_1135_5EED_0005,
            CaseKind::NoWallCue => 0x4034_A11C_5EED_0006,
        }
    }
}

/// What a cue decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Decided inside (p_in >= T2).
    Inside,
    /// Decided outside (p_in <= 1 - T2).
    Outside,
    /// In between: the cue abstains.
    Undecided,
}

/// One camera with its estimated inputs and its true label.
#[derive(Clone, Debug, PartialEq)]
pub struct ContainmentCase {
    /// Yard seed the case was built from.
    pub seed: u64,
    /// Index into the yard's `cameras`.
    pub camera: usize,
    /// Replicate number within the camera.
    pub replicate: usize,
    /// What the case changes in a clean one.
    pub kind: CaseKind,
    /// True answer; never depends on the perturbed inputs.
    pub label: CaseLabel,
    /// True camera position, site metres.
    pub truth: [f32; 2],
    /// Estimated camera position, site metres.
    pub position: [f32; 2],
    /// Reported standard deviation in metres (covariance is sigma squared, isotropic).
    pub sigma_m: f32,
    /// Whether the position came from the Default source (nothing was measured).
    pub defaulted: bool,
    /// Estimated building footprints, one outline each.
    pub footprints: Vec<Vec<[f32; 2]>>,
}

/// Decision of a cue value: inside at `p_in >= T2`, outside at `p_in <= 1 - T2`, else undecided.
pub fn decide(p_in: f32) -> Decision {
    // The slack keeps the lines themselves decided despite f32 rounding of `1 - T2`.
    if p_in >= T2 - f32::EPSILON {
        Decision::Inside
    } else if p_in <= 1.0 - T2 + f32::EPSILON {
        Decision::Outside
    } else {
        Decision::Undecided
    }
}

impl ContainmentCase {
    /// Whether decision `d` is right for this case.
    ///
    /// `None` for [`Decision::Undecided`] on an inside or outside label: it is not scored. For an
    /// on-wall label the true side is outside, so any answer except inside is right and abstaining
    /// counts as right.
    pub fn right(&self, d: Decision) -> Option<bool> {
        match (self.label, d) {
            (CaseLabel::OnWall, d) => Some(d != Decision::Inside),
            (_, Decision::Undecided) => None,
            (CaseLabel::Inside, d) => Some(d == Decision::Inside),
            (CaseLabel::Outside, d) => Some(d == Decision::Outside),
        }
    }
}

/// SplitMix64 finalizer, so nearby keys give unrelated streams.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Generator keyed on the yard seed, a salt, the camera and the replicate.
pub(super) fn keyed(seed: u64, salt: u64, camera: usize, replicate: usize) -> Rng {
    let key = mix(seed ^ salt);
    let key = mix(key ^ camera as u64);
    Rng::new(mix(key ^ (replicate as u64).wrapping_add(0xA5A5_0000)))
}

/// A standard normal draw (Box-Muller).
pub(super) fn normal(rng: &mut Rng) -> f32 {
    let u = rng.unit().max(1e-7);
    let v = rng.unit();
    (-2.0 * u.ln()).sqrt() * (core::f32::consts::TAU * v).cos()
}
