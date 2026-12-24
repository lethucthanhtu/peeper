//! Drawing what each camera sees onto the occupancy grid, and finding the blind spots.

use std::collections::BTreeMap;

use camdeck_geo::grid::{BlindSpot, MAX_CAMERAS, OccupancyGrid, PackedGrid};
use camdeck_sitemap::model::SiteFile;
use camdeck_sitemap::pose::CameraPose;
use camdeck_sitemap::{CameraKey, ViewKey};

/// Shortest ground reach drawn for a camera, metres.
pub(super) const MIN_REACH_M: f32 = 3.0;
/// Longest ground reach drawn for a camera, metres.
pub(super) const MAX_REACH_M: f32 = 30.0;
/// Smallest angle below the horizon a ray is assumed to meet the ground at, degrees.
const MIN_GROUND_ANGLE_DEG: f32 = 5.0;
/// The picture is wider than tall: the vertical half angle is this share of the horizontal one.
const VERTICAL_SHARE: f32 = 0.75;

/// How far from the camera it sees the ground, metres: the owner's own value when set. Else
/// the ray along the top of the picture meets the ground at
/// `height / tan(tilt - vertical half angle)`, kept between 3 and 30 m: a rough rule. The map
/// draws it as a cone and the camera pane prints it.
pub fn reach_m(pose: &CameraPose) -> f32 {
    // A damaged file can hold any number, and the time to draw grows with the reach. `clamp`
    // lets NaN through, so NaN counts as not set.
    if let Some(set) = pose.reach_set_m.filter(|m| !m.is_nan()) {
        return set.clamp(MIN_REACH_M, MAX_REACH_M);
    }
    let half_v = pose.hfov_deg.value * 0.5 * VERTICAL_SHARE;
    let angle = (pose.tilt_deg.value - half_v).max(MIN_GROUND_ANGLE_DEG);
    let reach = pose.height_m.value / angle.to_radians().tan();
    if reach.is_finite() {
        reach.clamp(MIN_REACH_M, MAX_REACH_M)
    } else {
        MIN_REACH_M
    }
}

/// The grid and blind spots of a set of camera poses.
pub(super) fn draw(cameras: &BTreeMap<ViewKey, CameraPose>) -> (PackedGrid, Vec<BlindSpot>) {
    let mut keys: Vec<&CameraKey> = Vec::new();
    for view in cameras.keys() {
        if !keys.contains(&&view.camera) {
            keys.push(&view.camera);
        }
    }
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    for pose in cameras.values() {
        let reach = reach_m(pose);
        for axis in 0..2 {
            lo[axis] = lo[axis].min(pose.xy.value[axis] - reach);
            hi[axis] = hi[axis].max(pose.xy.value[axis] + reach);
        }
    }
    let mut grid = OccupancyGrid::covering(lo, hi);
    for (view, pose) in cameras {
        let index = keys.iter().position(|k| **k == view.camera).unwrap_or(0);
        let Ok(index) = u8::try_from(index) else {
            continue;
        };
        if index >= MAX_CAMERAS {
            continue;
        }
        grid.mark_cone(
            index,
            pose.xy.value,
            pose.yaw_deg.value.to_radians(),
            (pose.hfov_deg.value * 0.5).to_radians(),
            reach_m(pose),
        );
    }
    (PackedGrid::from(&grid), grid.blind_spots())
}

/// Draws the grid again from the poses in `site` (after an edit moved a camera), keeping the
/// owner's edits, the names of blind spots that are still there and every unknown field.
pub fn regrid(site: &mut SiteFile) {
    let (grid, spots) = draw(&site.cameras);
    let fresh = SiteFile::new(
        site.origin.clone(),
        site.cameras.clone(),
        grid,
        spots,
        site.scale,
        site.built_at,
    );
    let extra = std::mem::take(&mut site.extra);
    *site = site.rebuilt(fresh);
    site.extra = extra;
}
