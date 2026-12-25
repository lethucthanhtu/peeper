//! A deterministic synthetic site file for the 3D first-build budget run.
//!
//! The yards come from `camdeck_geo::synth::yard3d`; extra yards are laid side by side along x
//! so that any camera count is reachable. Camera keys are `cam-01`, `cam-02`, ... (no real ids).

use std::collections::BTreeMap;

use camdeck_geo::grid::{CELL_M, PackedGrid};
use camdeck_geo::synth::yard3d;
use camdeck_geo::{Estimate, Source};
use camdeck_sitemap::key::{CameraKey, View, ViewKey};
use camdeck_sitemap::model::{Origin, PanRange, RangeSource, SiteFile};
use camdeck_sitemap::pose::CameraPose;

/// Fixed build time of the synthetic site, seconds since the Unix epoch.
const BUILT_AT: u64 = 1_800_000_000;
/// Free ground kept between two neighbouring yards along x, metres.
const YARD_GAP_M: f32 = 20.0;
/// Ground kept around the outermost cameras in the grid, metres.
const GRID_MARGIN_M: f32 = 4.0;
/// Most cells along either side of the synthetic grid.
const GRID_MAX_SIDE: u32 = 64;
/// Distance within which a camera counts as seeing a grid cell, metres.
const SEE_M: f32 = 6.0;
/// Horizontal field of view used when a lens has no usable focal length, degrees.
const FALLBACK_HFOV_DEG: f32 = 90.0;

/// A synthetic yard of `cameras` cameras, the first `ptz` of them PTZ, as a site file the build helper reads.
///
/// The same arguments always give the same file. `ptz` above `cameras` is cut to `cameras`.
pub fn synthetic_site(seed: u64, cameras: usize, ptz: usize) -> SiteFile {
    let placed = place_cameras(seed, cameras);
    let mut poses = BTreeMap::new();
    for (i, pose) in placed.iter().enumerate() {
        poses.insert(view_key(i), pose.clone());
    }
    let xy: Vec<[f32; 2]> = placed.iter().map(|p| p.xy.value).collect();
    let mut site = SiteFile::new(
        Origin {
            camera: camera_key(0),
        },
        poses,
        grid_around(&xy),
        Vec::new(),
        Estimate {
            value: 1.0,
            cov: 0.01,
            source: Source::Default,
        },
        BUILT_AT,
    );
    for i in 0..ptz.min(cameras) {
        site.set_range(camera_key(i), pan_range(i));
    }
    site
}

/// The key of camera `index`: `cam-01` for the first.
fn camera_key(index: usize) -> CameraKey {
    CameraKey(format!("cam-{:02}", index + 1))
}

/// The home view of camera `index`.
fn view_key(index: usize) -> ViewKey {
    ViewKey {
        camera: camera_key(index),
        view: View::Home,
    }
}

/// A plausible measured pan range for PTZ camera `index`: 180, 210 or 240 degrees, centred.
fn pan_range(index: usize) -> PanRange {
    let span = 180.0 + 30.0 * (index % 3) as f32;
    PanRange {
        left_limit: Some(-0.5),
        right_limit: Some(0.5),
        span_deg: Some(span),
        left_deg: Some(span / 2.0),
        full_turn: false,
        source: RangeSource::Device,
    }
}

/// `count` poses taken from `yard3d(seed)`, `yard3d(seed + 1)`, ... with each extra yard shifted
/// along x so it starts [`YARD_GAP_M`] after the previous one.
fn place_cameras(seed: u64, count: usize) -> Vec<CameraPose> {
    let mut out = Vec::with_capacity(count);
    let mut next_x = 0.0_f32;
    let mut yard_seed = seed;
    while out.len() < count {
        let yard = yard3d(yard_seed).yard;
        yard_seed = yard_seed.wrapping_add(1);
        let min_x = yard.cameras.iter().map(|c| c.1[0]).fold(f32::MAX, f32::min);
        let max_x = yard.cameras.iter().map(|c| c.1[0]).fold(f32::MIN, f32::max);
        // The first yard keeps its own frame so camera 1 stays at the origin.
        let shift = if out.is_empty() { 0.0 } else { next_x - min_x };
        next_x = max_x + shift + YARD_GAP_M;
        for (lens, pos, heading) in &yard.cameras {
            if out.len() == count {
                break;
            }
            out.push(pose_of(lens, [pos[0] + shift, pos[1]], *heading));
        }
    }
    out
}

/// A pose from a yard camera: lens, site position, heading in radians.
fn pose_of(lens: &camdeck_geo::PinholeCamera, xy: [f32; 2], heading_rad: f32) -> CameraPose {
    let hfov = if lens.f_px > 0.0 {
        2.0 * (lens.cx / lens.f_px).atan().to_degrees()
    } else {
        FALLBACK_HFOV_DEG
    };
    let exact = |value: f32, cov: f32| Estimate {
        value,
        cov,
        source: Source::Default,
    };
    CameraPose {
        xy: Estimate {
            value: xy,
            cov: [[0.25, 0.0], [0.0, 0.25]],
            source: Source::Default,
        },
        height_m: exact(lens.height_m, 0.04),
        yaw_deg: exact(heading_rad.to_degrees(), 25.0),
        tilt_deg: exact(lens.tilt_rad.to_degrees(), 9.0),
        hfov_deg: exact(hfov, 16.0),
        distortion: [lens.k1, lens.k2],
        reach_set_m: None,
    }
}

/// A grid of at most [`GRID_MAX_SIDE`] cells a side around the cameras. A cell is free ground
/// when a camera is within [`SEE_M`] of its centre, and that camera's bit is set.
fn grid_around(xy: &[[f32; 2]]) -> PackedGrid {
    let fold =
        |axis: usize, init: f32, f: fn(f32, f32) -> f32| xy.iter().map(|p| p[axis]).fold(init, f);
    let (min_x, max_x) = (fold(0, f32::MAX, f32::min), fold(0, f32::MIN, f32::max));
    let (min_y, max_y) = (fold(1, f32::MAX, f32::min), fold(1, f32::MIN, f32::max));
    if xy.is_empty() {
        return PackedGrid {
            origin: [0, 0],
            w: 0,
            h: 0,
            kinds: Vec::new(),
            cams: Vec::new(),
        };
    }
    let cell = |m: f32| ((m - GRID_MARGIN_M) / CELL_M).floor() as i32;
    let side = |lo: f32, hi: f32| {
        let cells = ((hi - lo + 2.0 * GRID_MARGIN_M) / CELL_M).ceil() as u32;
        cells.clamp(1, GRID_MAX_SIDE)
    };
    let origin = [cell(min_x), cell(min_y)];
    let (w, h) = (side(min_x, max_x), side(min_y, max_y));
    let mut kinds = Vec::with_capacity((w * h) as usize);
    let mut cams = Vec::with_capacity((w * h) as usize);
    for row in 0..h as i32 {
        for col in 0..w as i32 {
            let centre = [
                (origin[0] + col) as f32 * CELL_M + CELL_M / 2.0,
                (origin[1] + row) as f32 * CELL_M + CELL_M / 2.0,
            ];
            let mask = xy
                .iter()
                .take(32)
                .enumerate()
                .filter(|(_, p)| (p[0] - centre[0]).hypot(p[1] - centre[1]) <= SEE_M)
                .fold(0_u32, |m, (i, _)| m | (1 << i));
            kinds.push(u8::from(mask != 0));
            cams.push(mask);
        }
    }
    PackedGrid {
        origin,
        w,
        h,
        kinds,
        cams,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_cameras_and_ptz() {
        let site = synthetic_site(7, 8, 4);
        assert_eq!(site.cameras.len(), 8);
        assert_eq!(site.ranges.len(), 4);
        assert!(site.ranges.contains_key(&camera_key(0)));
        assert!(site.ranges.contains_key(&camera_key(3)));
        assert!(!site.ranges.contains_key(&camera_key(4)));
        assert_eq!(site.origin.camera, camera_key(0));
    }

    #[test]
    fn ptz_is_cut_to_the_camera_count() {
        let site = synthetic_site(7, 2, 5);
        assert_eq!(site.cameras.len(), 2);
        assert_eq!(site.ranges.len(), 2);
    }

    #[test]
    fn extra_yards_do_not_stack_cameras() {
        let site = synthetic_site(3, 12, 0);
        let mut xy: Vec<[f32; 2]> = site.cameras.values().map(|p| p.xy.value).collect();
        assert_eq!(xy.len(), 12);
        xy.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        xy.dedup();
        assert_eq!(xy.len(), 12, "two cameras share a position");
    }

    #[test]
    fn same_seed_gives_identical_bytes() {
        let a = synthetic_site(11, 8, 4).to_bytes().expect("bytes");
        let b = synthetic_site(11, 8, 4).to_bytes().expect("bytes");
        assert_eq!(a, b);
    }

    #[test]
    fn bytes_round_trip() {
        let site = synthetic_site(5, 8, 4);
        let bytes = site.to_bytes().expect("bytes");
        let opened = SiteFile::from_bytes(&bytes).expect("opens");
        assert!(!opened.read_only);
        assert_eq!(opened.file.cameras.len(), 8);
        assert_eq!(opened.file.ranges.len(), 4);
        assert!(opened.file.grid.w <= GRID_MAX_SIDE && opened.file.grid.h <= GRID_MAX_SIDE);
    }

    #[test]
    fn different_seeds_differ() {
        let a = synthetic_site(1, 8, 4).to_bytes().expect("bytes");
        let b = synthetic_site(2, 8, 4).to_bytes().expect("bytes");
        assert_ne!(a, b);
    }
}
