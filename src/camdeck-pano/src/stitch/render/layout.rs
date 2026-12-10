//! The size and angular extent of the panorama picture.

use crate::geom::Equirect;
use crate::geom::frame::angles_of;
use crate::geom::mat3::{Mat3, mul_vec};

/// Widest panorama picture (ADR-0046 step 9).
pub const MAX_WIDTH: u32 = 8192;
/// Tallest panorama picture.
pub const MAX_HEIGHT: u32 = 4096;
/// Border points taken per frame edge to find the covered area.
const EDGE_SAMPLES: u32 = 12;
/// A gap between neighbouring edge samples below this is sampling spacing, not missing view.
const FULL_CIRCLE_GAP_DEG: f64 = 8.0;

/// Plans the picture that just covers every frame, at the angular resolution of the frames'
/// centres. Yaw runs from just after the widest empty gap, so a sweep that crosses 180 degrees
/// is stored as one continuous range such as `-170..190`.
pub fn plan_layout(rotations: &[Mat3], width: u32, height: u32, focal: f64) -> Equirect {
    let (w, h) = (f64::from(width), f64::from(height));
    let mut yaws = Vec::new();
    let (mut pitch_min, mut pitch_max) = (f64::MAX, f64::MIN);
    for r in rotations {
        for k in 0..=EDGE_SAMPLES {
            let t = f64::from(k) / f64::from(EDGE_SAMPLES);
            let border = [[t * w, 0.0], [t * w, h], [0.0, t * h], [w, t * h]];
            for [x, y] in border {
                let (yaw, pitch) = angles_of(mul_vec(r, [x - w / 2.0, y - h / 2.0, focal]));
                yaws.push(yaw);
                pitch_min = pitch_min.min(pitch);
                pitch_max = pitch_max.max(pitch);
            }
        }
    }
    let (yaw_min, span) = yaw_extent(&mut yaws);
    let deg_per_px = (1.0 / focal).to_degrees().max(span / f64::from(MAX_WIDTH));
    let pano_w = ((span / deg_per_px).ceil() as u32).clamp(1, MAX_WIDTH);
    let deg_per_px = span / f64::from(pano_w);
    let pano_h = (((pitch_max - pitch_min) / deg_per_px).ceil() as u32).clamp(1, MAX_HEIGHT);
    Equirect {
        width: pano_w,
        height: pano_h,
        yaw_min_deg: yaw_min,
        yaw_max_deg: yaw_min + span,
        pitch_min_deg: pitch_min,
        pitch_max_deg: pitch_max,
    }
}

/// Start and span of the shortest arc that holds every yaw. A full circle starts at -180.
fn yaw_extent(yaws: &mut [f64]) -> (f64, f64) {
    yaws.sort_by(f64::total_cmp);
    let (mut gap, mut start) = (0.0, yaws[0]);
    for pair in yaws.windows(2) {
        if pair[1] - pair[0] > gap {
            (gap, start) = (pair[1] - pair[0], pair[1]);
        }
    }
    let wrap_gap = yaws[0] + 360.0 - yaws[yaws.len() - 1];
    // Frames edge to edge all the way round leave only sampling gaps.
    if gap.max(wrap_gap) < FULL_CIRCLE_GAP_DEG {
        return (-180.0, 360.0);
    }
    if wrap_gap >= gap {
        return (yaws[0], yaws[yaws.len() - 1] - yaws[0]);
    }
    (start, 360.0 - gap)
}
