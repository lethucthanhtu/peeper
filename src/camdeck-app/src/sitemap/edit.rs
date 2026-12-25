//! Owner edits: sanitising them, and turning "these two cameras are N metres apart" into one.

use camdeck_sitemap::model::{FRAME_HFOV_DEG, OwnerEdit, SiteFile};
use camdeck_sitemap::{CameraKey, ViewKey};

use super::grid::{MAX_REACH_M, MIN_REACH_M};

/// A camera is never placed further than this from the origin, metres (keeps the grid small).
pub const MAX_POSITION_M: f32 = 100.0;
/// Lowest height the owner can set, metres.
pub const MIN_HEIGHT_M: f32 = 0.5;
/// Highest height the owner can set, metres.
pub const MAX_HEIGHT_M: f32 = 30.0;

/// The edit with every value made usable, or `None` when it is not a finite number.
pub fn clean_edit(edit: OwnerEdit) -> Option<OwnerEdit> {
    match edit {
        OwnerEdit::CameraHeight(m) if m.is_finite() => {
            Some(OwnerEdit::CameraHeight(m.clamp(MIN_HEIGHT_M, MAX_HEIGHT_M)))
        }
        OwnerEdit::CameraPosition([x, y]) if x.is_finite() && y.is_finite() => {
            Some(OwnerEdit::CameraPosition([
                x.clamp(-MAX_POSITION_M, MAX_POSITION_M),
                y.clamp(-MAX_POSITION_M, MAX_POSITION_M),
            ]))
        }
        OwnerEdit::CameraYaw(deg) if deg.is_finite() => Some(OwnerEdit::CameraYaw(
            (deg + 180.0).rem_euclid(360.0) - 180.0,
        )),
        OwnerEdit::CameraHfov(deg) if deg.is_finite() => {
            let (min, max) = (*FRAME_HFOV_DEG.start(), *FRAME_HFOV_DEG.end());
            Some(OwnerEdit::CameraHfov(deg.clamp(min as f32, max as f32)))
        }
        OwnerEdit::CameraReach(m) if m.is_finite() => {
            Some(OwnerEdit::CameraReach(m.clamp(MIN_REACH_M, MAX_REACH_M)))
        }
        _ => None,
    }
}

/// The first view of `camera` in the map.
fn view_of<'a>(site: &'a SiteFile, camera: &CameraKey) -> Option<&'a ViewKey> {
    site.cameras.keys().find(|k| k.camera == *camera)
}

/// Why a known distance is not stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistanceRefused {
    /// Not a positive number, or both ends are the same camera.
    NotUsable,
    /// One of the two cameras is not on the map.
    NotOnMap,
    /// The moved camera would land past [`MAX_POSITION_M`] on an axis. Refused rather than
    /// shortened, so the map never holds a distance other than the one typed.
    TooFar,
}

/// The edit that puts camera `b` exactly `metres` from camera `a`, along the line between them
/// as drawn now, or why that cannot be stored.
pub fn distance_edit(
    site: &SiteFile,
    a: &CameraKey,
    b: &CameraKey,
    metres: f32,
) -> Result<(ViewKey, OwnerEdit), DistanceRefused> {
    if !metres.is_finite() || metres <= 0.0 || a == b {
        return Err(DistanceRefused::NotUsable);
    }
    let at = |k| view_of(site, k).and_then(|v| Some((v, site.cameras.get(v)?.xy.value)));
    let ((_, pa), (view_b, pb)) = at(a).zip(at(b)).ok_or(DistanceRefused::NotOnMap)?;
    let d = [pb[0] - pa[0], pb[1] - pa[1]];
    let len = d[0].hypot(d[1]);
    let u = if len > 1e-3 {
        [d[0] / len, d[1] / len]
    } else {
        [1.0, 0.0]
    };
    let to = [pa[0] + u[0] * metres, pa[1] + u[1] * metres];
    if to.iter().any(|v| v.abs() > MAX_POSITION_M) {
        return Err(DistanceRefused::TooFar);
    }
    let edit = clean_edit(OwnerEdit::CameraPosition(to)).ok_or(DistanceRefused::NotUsable)?;
    Ok((view_b.clone(), edit))
}

/// How far apart cameras `a` and `b` are on the map as stored (their first views), metres.
pub fn distance_between(site: &SiteFile, a: &CameraKey, b: &CameraKey) -> Option<f32> {
    let at = |k| Some(site.cameras.get(view_of(site, k)?)?.xy.value);
    let (pa, pb) = at(a).zip(at(b))?;
    Some((pb[0] - pa[0]).hypot(pb[1] - pa[1]))
}
