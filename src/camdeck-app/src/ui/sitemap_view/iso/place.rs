//! Inside or outside: one guess per camera, read by both the flat map's label and the 3D view's
//! camera name, so the two never disagree (ADR-0078 S1, M2D-07). The map never asks: the guess
//! comes from the owner's fact, else the build's mount estimate (position, pictures and the 2D
//! sketch, `camdeck_sitemap::mount`), else the position against the building footprints.
//!
//! - The owner said: that side, Good.
//! - The mount estimate leans at [`FAIR_AT`] or more: that side, Fair. It is capped at Fair like
//!   an auto position: S1 has no calibration evidence, so only the owner's word is Good.
//! - No mount estimate, and a placed camera stands clearly inside or outside a building: that
//!   side, Fair.
//! - Anything else is unsure. Unsure is shown as such, never as a weak guess.

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{Placement, SiteFile};
use camdeck_sitemap::mount;

use crate::ui::sitemap_view::badge::FAIR_AT;

mod sketch;

pub use sketch::Sketches;

/// Where a guess came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// The owner's mount fact.
    Owner,
    /// The build's mount estimate (position, pictures and sketch).
    Mount,
    /// The position against the building footprints.
    Position,
}

/// Inside, outside or unsure, how sure, and from where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// [`Placement::Unknown`] when unsure.
    pub side: Placement,
    /// Low when unsure.
    pub level: ConfidenceLabel,
    /// `None` when unsure.
    pub from: Option<From>,
}

impl Place {
    /// Not known: no side, no source.
    pub const UNSURE: Self = Self {
        side: Placement::Unknown,
        level: ConfidenceLabel::Low,
        from: None,
    };
}

/// The guess for `camera` on `shown`, the map as shown (with the sketch applied).
pub fn guess(shown: &SiteFile, camera: &CameraKey) -> Place {
    let Some(spatial) = shown.spatial.as_ref() else {
        return Place::UNSURE;
    };
    let side = shown.placement(camera);
    if side == Placement::Unknown {
        return Place::UNSURE;
    }
    if spatial.mount_facts.contains_key(camera) {
        return Place {
            side,
            level: ConfidenceLabel::Good,
            from: Some(From::Owner),
        };
    }
    match spatial.mounts.get(camera) {
        Some(m) if m.confidence >= FAIR_AT => Place {
            side,
            level: ConfidenceLabel::Fair,
            from: Some(From::Mount),
        },
        Some(_) => Place::UNSURE,
        None if placed(shown, camera) => Place {
            side,
            level: ConfidenceLabel::Fair,
            from: Some(From::Position),
        },
        None => Place::UNSURE,
    }
}

/// Whether the build really placed some view of `camera` (not the made-up spot of an unlinked
/// one), so its position can say inside or outside.
fn placed(site: &SiteFile, camera: &CameraKey) -> bool {
    site.cameras
        .iter()
        .any(|(v, pose)| v.camera == *camera && mount::is_placed(site, camera, pose))
}
