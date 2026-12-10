//! Local motion and object detection (ADR-0025).
//!
//! Everything here is pure logic or runs on the detection worker thread; nothing touches egui.
//! The grid offers decoded frames to [`worker::Detector`], which samples them at a few frames per
//! second, analyses them off the UI thread and publishes [`Detection`]s that
//! [`track::Tracks`] turns into fading boxes for `ui::detect_overlay`.

pub mod backend;
pub mod model;
pub mod motion;
pub mod preprocess;
pub mod privacy;
pub mod sentinel;
pub mod track;
pub mod winml;
pub mod worker;
pub mod yolox;

use camdeck_config::model::CameraDetection;
use camdeck_core::area::DetectionArea;

/// What a box marks. Each class has its own colour in the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    Person,
    Vehicle,
    Animal,
    Motion,
}

impl Class {
    /// Whether the camera's class filter keeps this class. Motion is always kept.
    pub fn wanted(self, cam: &CameraDetection) -> bool {
        match self {
            Class::Person => cam.person,
            Class::Vehicle => cam.vehicle,
            Class::Animal => cam.animal,
            Class::Motion => true,
        }
    }
}

/// A rectangle in normalized frame coordinates: `0.0..=1.0` on both axes, origin top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl NormRect {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        NormRect {
            x0: x0.clamp(0.0, 1.0),
            y0: y0.clamp(0.0, 1.0),
            x1: x1.clamp(0.0, 1.0),
            y1: y1.clamp(0.0, 1.0),
        }
    }

    pub fn area(&self) -> f32 {
        (self.x1 - self.x0).max(0.0) * (self.y1 - self.y0).max(0.0)
    }

    /// Intersection over union; 0 for disjoint or empty rectangles.
    pub fn iou(&self, other: &NormRect) -> f32 {
        let w = (self.x1.min(other.x1) - self.x0.max(other.x0)).max(0.0);
        let h = (self.y1.min(other.y1) - self.y0.max(other.y0)).max(0.0);
        let inter = w * h;
        let union = self.area() + other.area() - inter;
        if union <= 0.0 { 0.0 } else { inter / union }
    }

    /// Whether a box counts as inside `area`: its centre or its bottom centre (where a person
    /// or vehicle stands) is on an active cell.
    pub fn in_area(&self, area: &DetectionArea) -> bool {
        let cx = (self.x0 + self.x1) / 2.0;
        area.covers(cx, (self.y0 + self.y1) / 2.0) || area.covers(cx, self.y1)
    }
}

/// One thing found in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detection {
    pub rect: NormRect,
    pub class: Class,
    /// Confidence `0.0..=1.0`; motion regions report the share of changed cells.
    pub score: f32,
}

/// A borrowed BGRA picture: `stride` bytes per row, 4 bytes per pixel.
#[derive(Clone, Copy, Debug)]
pub struct Bgra<'a> {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub data: &'a [u8],
}

impl Bgra<'_> {
    /// Whether the buffer really holds `height` rows of `width` pixels.
    pub fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.stride >= self.width * 4
            && self.data.len() >= self.stride * (self.height - 1) + self.width * 4
    }

    /// The pixel at `(x, y)` as `[b, g, r]`. The caller keeps `x < width`, `y < height`.
    #[inline]
    pub fn bgr(&self, x: usize, y: usize) -> [u8; 3] {
        let i = y * self.stride + x * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    /// A `w`×`h` BGRA frame filled with `bgr`, with 8 bytes of row padding.
    pub fn solid(w: usize, h: usize, bgr: [u8; 3]) -> (Vec<u8>, usize) {
        let stride = w * 4 + 8;
        let mut v = vec![0u8; stride * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * stride + x * 4;
                v[i..i + 4].copy_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
            }
        }
        (v, stride)
    }

    /// Paints a filled rectangle `[x0, x1) × [y0, y1)` in `bgr`.
    pub fn fill(
        v: &mut [u8],
        stride: usize,
        (x0, y0, x1, y1): (usize, usize, usize, usize),
        bgr: [u8; 3],
    ) {
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * stride + x * 4;
                v[i..i + 3].copy_from_slice(&bgr);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use camdeck_core::area::DetectionZone;

    use super::*;

    #[test]
    fn a_box_is_in_the_area_by_its_centre_or_its_bottom_centre() {
        // 2 x 2 grid, only the bottom-left cell is active.
        let area = DetectionArea::from_cells(DetectionZone::Motion, 2, 2, "0010").unwrap();
        // Centre in the active cell.
        assert!(NormRect::new(0.1, 0.6, 0.3, 0.8).in_area(&area));
        // Centre above it (top-left), feet inside: a person walking in.
        assert!(NormRect::new(0.1, 0.1, 0.3, 0.7).in_area(&area));
        // Feet on the picture's bottom edge still hit the last row.
        assert!(NormRect::new(0.0, 0.5, 0.4, 1.0).in_area(&area));
        // Wholly in inactive cells.
        assert!(!NormRect::new(0.6, 0.6, 0.9, 0.9).in_area(&area));
        assert!(!NormRect::new(0.1, 0.1, 0.3, 0.4).in_area(&area));
        // Centre column on the boundary goes to the right cell (inactive).
        assert!(!NormRect::new(0.4, 0.6, 0.6, 0.9).in_area(&area));
    }

    #[test]
    fn iou_of_identical_disjoint_and_half_overlapping_rects() {
        let a = NormRect::new(0.0, 0.0, 0.5, 0.5);
        assert!((a.iou(&a) - 1.0).abs() < 1e-6);
        assert_eq!(a.iou(&NormRect::new(0.6, 0.6, 0.9, 0.9)), 0.0);
        let b = NormRect::new(0.25, 0.0, 0.75, 0.5);
        assert!((a.iou(&b) - 1.0 / 3.0).abs() < 1e-5);
        assert_eq!(NormRect::new(0.2, 0.2, 0.2, 0.2).iou(&a), 0.0);
    }

    #[test]
    fn rect_is_clamped_to_the_frame() {
        let r = NormRect::new(-0.2, 0.1, 1.4, 2.0);
        assert_eq!(r, NormRect::new(0.0, 0.1, 1.0, 1.0));
    }

    #[test]
    fn class_filter_follows_the_camera_switches() {
        let cam = CameraDetection {
            vehicle: false,
            ..CameraDetection::default()
        };
        assert!(Class::Person.wanted(&cam));
        assert!(!Class::Vehicle.wanted(&cam));
        assert!(Class::Animal.wanted(&cam));
        assert!(Class::Motion.wanted(&cam));
    }

    #[test]
    fn bgra_validity_checks_stride_and_length() {
        let (v, stride) = testutil::solid(4, 3, [1, 2, 3]);
        let f = Bgra {
            width: 4,
            height: 3,
            stride,
            data: &v,
        };
        assert!(f.is_valid());
        assert_eq!(f.bgr(3, 2), [1, 2, 3]);
        assert!(!Bgra { stride: 8, ..f }.is_valid());
        assert!(
            !Bgra {
                data: &v[..10],
                ..f
            }
            .is_valid()
        );
        assert!(!Bgra { width: 0, ..f }.is_valid());
    }
}
