//! Motion detection by frame differencing on a small grey picture.
//!
//! Each sampled frame is box-averaged to a grey grid of at most [`GRID`] cells on its long side
//! and compared with the previous grid. Cells whose brightness changed by more than a
//! sensitivity-dependent threshold are grouped into 8-connected regions; regions smaller than a
//! sensitivity-dependent minimum are noise. A change over most of the picture is a lighting or
//! day/night switch, not motion, and is ignored.

use camdeck_core::area::DetectionArea;

use super::{Bgra, Class, Detection, NormRect};

/// Cells on the long side of the grey grid.
pub const GRID: usize = 64;
/// Share of changed cells above which the whole change is treated as lighting.
pub const GLOBAL_CHANGE: f32 = 0.6;

/// Brightness difference (0..=255) a cell must exceed to count as changed.
pub fn threshold(sensitivity: f32) -> u8 {
    let s = sensitivity.clamp(0.0, 1.0);
    (40.0 - 32.0 * s).round() as u8
}

/// Smallest region, in cells, that counts as motion.
pub fn min_cells(sensitivity: f32) -> usize {
    let s = sensitivity.clamp(0.0, 1.0);
    (12.0 - 10.0 * s).round() as usize
}

/// A grey picture of `w`×`h` cells.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grey {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// Box-averages `frame` to a grey grid with at most `long` cells on its long side.
pub fn downscale(frame: &Bgra<'_>, long: usize) -> Option<Grey> {
    if !frame.is_valid() || long == 0 {
        return None;
    }
    let scale = (long as f32 / frame.width.max(frame.height) as f32).min(1.0);
    let w = ((frame.width as f32 * scale).round() as usize).max(1);
    let h = ((frame.height as f32 * scale).round() as usize).max(1);
    let mut sum = vec![0u32; w * h];
    let mut count = vec![0u32; w * h];
    let cols: Vec<usize> = (0..frame.width).map(|x| x * w / frame.width).collect();
    for y in 0..frame.height {
        let row = (y * h / frame.height) * w;
        for (x, &cx) in cols.iter().enumerate() {
            let [b, g, r] = frame.bgr(x, y);
            // BT.601 luma in fixed point.
            let l = (u32::from(b) * 29 + u32::from(g) * 150 + u32::from(r) * 77) >> 8;
            sum[row + cx] += l;
            count[row + cx] += 1;
        }
    }
    let px = sum
        .iter()
        .zip(&count)
        .map(|(&s, &c)| (s / c.max(1)) as u8)
        .collect();
    Some(Grey { w, h, px })
}

/// Bounding boxes `(x0, y0, x1, y1, cells)` (cell units, end-exclusive) of the 8-connected
/// regions of `mask` with at least `min` cells.
pub fn regions(
    mask: &[bool],
    w: usize,
    h: usize,
    min: usize,
) -> Vec<(usize, usize, usize, usize, usize)> {
    let mut seen = vec![false; mask.len()];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..mask.len().min(w * h) {
        if !mask[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1, mut n) = (w, h, 0, 0, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
            n += 1;
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = ny * w + nx;
                    if mask[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if n >= min.max(1) {
            out.push((x0, y0, x1, y1, n));
        }
    }
    out
}

/// Remembers the previous grey grid of one camera.
#[derive(Debug, Default)]
pub struct MotionDetector {
    prev: Option<Grey>,
}

impl MotionDetector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets the previous picture, e.g. after a pause in sampling.
    pub fn reset(&mut self) {
        self.prev = None;
    }

    /// Compares `frame` with the previous one and returns the moving regions as
    /// [`Class::Motion`] detections. The first frame, a size change and a global lighting
    /// change return nothing.
    pub fn detect(&mut self, frame: &Bgra<'_>, sensitivity: f32) -> Vec<Detection> {
        self.detect_in(frame, sensitivity, None)
    }

    /// Like [`Self::detect`], but only cells whose centre lies on an active cell of `area`
    /// count. The lighting check still looks at the whole picture.
    pub fn detect_in(
        &mut self,
        frame: &Bgra<'_>,
        sensitivity: f32,
        area: Option<&DetectionArea>,
    ) -> Vec<Detection> {
        self.detect_in_with_scene_jump(frame, sensitivity, area).0
    }

    pub fn detect_in_with_scene_jump(
        &mut self,
        frame: &Bgra<'_>,
        sensitivity: f32,
        area: Option<&DetectionArea>,
    ) -> (Vec<Detection>, bool) {
        let Some(cur) = downscale(frame, GRID) else {
            return (Vec::new(), false);
        };
        let prev = self.prev.replace(cur);
        let (Some(prev), Some(cur)) = (prev, &self.prev) else {
            return (Vec::new(), false);
        };
        if prev.w != cur.w || prev.h != cur.h {
            return (Vec::new(), false);
        }
        let t = threshold(sensitivity);
        let mut mask: Vec<bool> = prev
            .px
            .iter()
            .zip(&cur.px)
            .map(|(&a, &b)| a.abs_diff(b) > t)
            .collect();
        let changed = mask.iter().filter(|&&m| m).count();
        if changed as f32 > GLOBAL_CHANGE * mask.len() as f32 {
            return (Vec::new(), true);
        }
        let (w, h) = (cur.w as f32, cur.h as f32);
        if let Some(area) = area {
            for (i, m) in mask.iter_mut().enumerate() {
                let (x, y) = (i % cur.w, i / cur.w);
                *m &= area.covers((x as f32 + 0.5) / w, (y as f32 + 0.5) / h);
            }
        }
        (
            regions(&mask, cur.w, cur.h, min_cells(sensitivity))
                .into_iter()
                .map(|(x0, y0, x1, y1, n)| Detection {
                    rect: NormRect::new(x0 as f32 / w, y0 as f32 / h, x1 as f32 / w, y1 as f32 / h),
                    class: Class::Motion,
                    score: n as f32 / ((x1 - x0) * (y1 - y0)) as f32,
                })
                .collect(),
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testutil;

    fn frame(v: &[u8], w: usize, h: usize, stride: usize) -> Bgra<'_> {
        Bgra {
            width: w,
            height: h,
            stride,
            data: v,
        }
    }

    #[test]
    fn sensitivity_lowers_the_threshold_and_the_minimum_region() {
        assert_eq!(threshold(0.0), 40);
        assert_eq!(threshold(1.0), 8);
        assert!(threshold(0.5) < threshold(0.2));
        assert_eq!(min_cells(0.0), 12);
        assert_eq!(min_cells(1.0), 2);
        // Out-of-range values are clamped.
        assert_eq!(threshold(7.0), 8);
        assert_eq!(min_cells(-1.0), 12);
    }

    #[test]
    fn downscale_averages_blocks_to_grey_and_keeps_the_aspect() {
        // 128×64 white frame with a black left half → 64×32 grid.
        let (mut v, stride) = testutil::solid(128, 64, [255, 255, 255]);
        testutil::fill(&mut v, stride, (0, 0, 64, 64), [0, 0, 0]);
        let g = downscale(&frame(&v, 128, 64, stride), 64).unwrap();
        assert_eq!((g.w, g.h), (64, 32));
        assert_eq!(g.px[0], 0);
        assert!(g.px[63] >= 254, "{}", g.px[63]);
        // A small frame is not upscaled.
        let (v, stride) = testutil::solid(10, 5, [0, 0, 255]);
        let g = downscale(&frame(&v, 10, 5, stride), 64).unwrap();
        assert_eq!((g.w, g.h), (10, 5));
        // Pure red is about 30 % luma.
        assert!((g.px[0] as i32 - 76).abs() <= 1, "{}", g.px[0]);
    }

    #[test]
    fn regions_are_eight_connected_and_filtered_by_size() {
        #[rustfmt::skip]
        let mask = [
            true,  false, false, false, false,
            false, true,  false, false, false,
            false, false, false, false, true,
            false, false, false, false, false,
        ];
        let r = regions(&mask, 5, 4, 1);
        assert_eq!(r, vec![(0, 0, 2, 2, 2), (4, 2, 5, 3, 1)]);
        assert_eq!(regions(&mask, 5, 4, 2), vec![(0, 0, 2, 2, 2)]);
    }

    #[test]
    fn first_and_unchanged_frames_report_nothing() {
        let (v, stride) = testutil::solid(64, 32, [50, 50, 50]);
        let mut m = MotionDetector::new();
        assert!(m.detect(&frame(&v, 64, 32, stride), 0.5).is_empty());
        assert!(m.detect(&frame(&v, 64, 32, stride), 1.0).is_empty());
    }

    #[test]
    fn global_change_reports_one_scene_jump() {
        let (dark, stride) = testutil::solid(64, 32, [10, 10, 10]);
        let (bright, _) = testutil::solid(64, 32, [240, 240, 240]);
        let mut detector = MotionDetector::new();
        assert!(
            !detector
                .detect_in_with_scene_jump(&frame(&dark, 64, 32, stride), 0.5, None)
                .1
        );
        assert!(
            detector
                .detect_in_with_scene_jump(&frame(&bright, 64, 32, stride), 0.5, None)
                .1
        );
        assert!(
            !detector
                .detect_in_with_scene_jump(&frame(&bright, 64, 32, stride), 0.5, None)
                .1
        );
    }

    #[test]
    fn a_moving_block_is_reported_where_it_changed() {
        let (a, stride) = testutil::solid(64, 32, [40, 40, 40]);
        let mut b = a.clone();
        // A bright 8×8 block in the right half.
        testutil::fill(&mut b, stride, (40, 8, 48, 16), [220, 220, 220]);
        let mut m = MotionDetector::new();
        m.detect(&frame(&a, 64, 32, stride), 0.5);
        let d = m.detect(&frame(&b, 64, 32, stride), 0.5);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].class, Class::Motion);
        assert_eq!(
            d[0].rect,
            NormRect::new(40.0 / 64.0, 8.0 / 32.0, 48.0 / 64.0, 16.0 / 32.0)
        );
        assert!((d[0].score - 1.0).abs() < 1e-6);
    }

    #[test]
    fn motion_outside_the_area_is_ignored() {
        use camdeck_core::area::DetectionZone;
        let (a, stride) = testutil::solid(64, 32, [40, 40, 40]);
        let mut b = a.clone();
        // A block in the right half, rows 8..16.
        testutil::fill(&mut b, stride, (40, 8, 48, 16), [220, 220, 220]);
        let run = |area: &DetectionArea| {
            let mut m = MotionDetector::new();
            m.detect_in(&frame(&a, 64, 32, stride), 0.5, Some(area));
            m.detect_in(&frame(&b, 64, 32, stride), 0.5, Some(area))
        };
        // 1 x 2 grid: left half only, right half only.
        let left = DetectionArea::from_cells(DetectionZone::Motion, 1, 2, "10").unwrap();
        let right = DetectionArea::from_cells(DetectionZone::Motion, 1, 2, "01").unwrap();
        assert!(run(&left).is_empty());
        let d = run(&right);
        assert_eq!(d.len(), 1);
        assert_eq!(
            d[0].rect,
            NormRect::new(40.0 / 64.0, 8.0 / 32.0, 48.0 / 64.0, 16.0 / 32.0)
        );
        // An area edge through the block keeps only the covered part: of 16 columns (4 px
        // each), 0..=10 are active, up to x = 44.
        let mut cut = DetectionArea::new(DetectionZone::Motion, 1, 16).unwrap();
        for c in 0..11 {
            cut.set(0, c, true);
        }
        let d = run(&cut);
        assert_eq!(d.len(), 1);
        assert_eq!(
            d[0].rect,
            NormRect::new(40.0 / 64.0, 8.0 / 32.0, 44.0 / 64.0, 16.0 / 32.0)
        );
        // An empty area sees nothing.
        let none = DetectionArea::new(DetectionZone::Motion, 1, 2).unwrap();
        assert!(run(&none).is_empty());
    }

    #[test]
    fn faint_or_tiny_changes_need_a_high_sensitivity() {
        let (a, stride) = testutil::solid(64, 32, [40, 40, 40]);
        // A faint change (+20) over a 4×4 block.
        let mut b = a.clone();
        testutil::fill(&mut b, stride, (10, 10, 14, 14), [60, 60, 60]);
        let mut low = MotionDetector::new();
        low.detect(&frame(&a, 64, 32, stride), 0.1);
        assert!(low.detect(&frame(&b, 64, 32, stride), 0.1).is_empty());
        let mut high = MotionDetector::new();
        high.detect(&frame(&a, 64, 32, stride), 0.9);
        assert_eq!(high.detect(&frame(&b, 64, 32, stride), 0.9).len(), 1);
    }

    #[test]
    fn a_global_lighting_change_and_a_resize_are_ignored() {
        let (dark, stride) = testutil::solid(64, 32, [20, 20, 20]);
        let (bright, _) = testutil::solid(64, 32, [200, 200, 200]);
        let mut m = MotionDetector::new();
        m.detect(&frame(&dark, 64, 32, stride), 1.0);
        assert!(m.detect(&frame(&bright, 64, 32, stride), 1.0).is_empty());
        // A different size restarts the comparison.
        let (small, s2) = testutil::solid(32, 16, [20, 20, 20]);
        assert!(m.detect(&frame(&small, 32, 16, s2), 1.0).is_empty());
        // After a reset the next frame is a first frame again.
        m.reset();
        assert!(m.detect(&frame(&bright, 64, 32, stride), 1.0).is_empty());
    }
}
