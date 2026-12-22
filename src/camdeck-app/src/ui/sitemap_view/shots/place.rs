//! Where the solver would have put each demo camera: the pose that draws the mockup's cone, sure
//! enough for a Fair label. A pose left at the build's defaults has an unknown height, and the map
//! rightly draws its cone 30 m long with a dashed edge.

use camdeck_geo::{Estimate, Method, Source};
use camdeck_sitemap::pose::CameraPose;

use super::demo::Cam;
use crate::sitemap::measured;

/// How high every demo camera hangs, metres.
const HEIGHT_M: f32 = 2.8;
/// The error of a measured value, as a share of it: Fair.
const SIGMA: f32 = 0.15;
/// The error of a measured heading, degrees.
const YAW_SIGMA_DEG: f32 = 10.0;
/// The variance of a place on each axis, m²: sure to within about a metre, a Fair badge.
const XY_VAR: f32 = 0.09;

/// Puts `pose` where `cam` stands.
pub(super) fn place(pose: &mut CameraPose, cam: &Cam) {
    pose.xy.value = cam.at;
    pose.xy.cov = [[XY_VAR, 0.0], [0.0, XY_VAR]];
    pose.xy.source = if cam.by_owner {
        Source::OwnerSet
    } else {
        Source::Auto(Method::Transit)
    };
    pose.yaw_deg = measured(cam.yaw, YAW_SIGMA_DEG.powi(2), Method::SharedFeatures);
    pose.height_m = fair(HEIGHT_M, Method::PersonHeight);
    pose.hfov_deg = fair(cam.hfov, Method::VanishingPoint);
    pose.tilt_deg = fair(tilt_deg(cam), Method::VanishingPoint);
}

/// `value` measured by `method` with an error of [`SIGMA`].
fn fair(value: f32, method: Method) -> Estimate<f32> {
    measured(value, (value * SIGMA).powi(2), method)
}

/// The tilt at which the top of the picture meets the ground at `cam.reach`: `reach_m` solved
/// for the tilt, the picture's vertical half angle being 0.375 of its width.
fn tilt_deg(cam: &Cam) -> f32 {
    cam.hfov * 0.375 + (HEIGHT_M / cam.reach).atan().to_degrees()
}
