//! YOLOX output decoding: grid offsets, objectness × class score, COCO → [`Class`] mapping and
//! class-wise non-maximum suppression.
//!
//! The ONNX export has no decode head: output `[1, N, 85]` holds, per anchor-free grid cell,
//! `(x, y, log w, log h, objectness, 80 class scores)` with sigmoids already applied to the last
//! 81. Cells run over strides 8, 16 and 32, row-major within each stride.

use super::preprocess::Letterbox;
use super::{Class, Detection};

pub const STRIDES: [usize; 3] = [8, 16, 32];
pub const NUM_COCO: usize = 80;
/// Values per cell: 4 box + objectness + classes.
pub const CELL: usize = 5 + NUM_COCO;

/// Scores below this are dropped.
pub const SCORE_THRESHOLD: f32 = 0.35;
/// Boxes of one class overlapping more than this are merged by NMS.
pub const NMS_IOU: f32 = 0.45;
/// At most this many boxes per frame are kept.
pub const MAX_DETECTIONS: usize = 50;

/// Number of grid cells for a square input of `size` pixels.
pub fn cells(size: usize) -> usize {
    STRIDES.iter().map(|s| (size / s) * (size / s)).sum()
}

/// The Peeper class for a COCO class index, or `None` for classes that are not shown.
pub fn map_coco(index: usize) -> Option<Class> {
    match index {
        0 => Some(Class::Person),
        // bicycle, car, motorcycle, bus, truck.
        1 | 2 | 3 | 5 | 7 => Some(Class::Vehicle),
        // bird, cat, dog, horse, sheep, cow, elephant, bear, zebra, giraffe.
        14..=23 => Some(Class::Animal),
        _ => None,
    }
}

/// A box in model-input pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawBox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub class: Class,
    pub score: f32,
}

impl RawBox {
    fn area(&self) -> f32 {
        (self.x1 - self.x0).max(0.0) * (self.y1 - self.y0).max(0.0)
    }

    fn iou(&self, o: &RawBox) -> f32 {
        let w = (self.x1.min(o.x1) - self.x0.max(o.x0)).max(0.0);
        let h = (self.y1.min(o.y1) - self.y0.max(o.y0)).max(0.0);
        let inter = w * h;
        let union = self.area() + o.area() - inter;
        if union <= 0.0 { 0.0 } else { inter / union }
    }
}

/// Decodes the raw output for a `size`×`size` input into boxes of the shown classes whose score
/// is at least `threshold`. Returns nothing when `out` has the wrong length.
pub fn decode(out: &[f32], size: usize, threshold: f32) -> Vec<RawBox> {
    let mut boxes = Vec::new();
    if out.len() != cells(size) * CELL {
        return boxes;
    }
    let mut cells = out.as_chunks::<CELL>().0.iter();
    for stride in STRIDES {
        let n = size / stride;
        let s = stride as f32;
        for gy in 0..n {
            for gx in 0..n {
                let Some(v) = cells.next() else { return boxes };
                let obj = v[4];
                if obj < threshold {
                    continue;
                }
                // Best shown class for this cell.
                let mut best: Option<(Class, f32)> = None;
                for (i, &p) in v[5..].iter().enumerate() {
                    if let Some(c) = map_coco(i)
                        && best.is_none_or(|(_, b)| p * obj > b)
                    {
                        best = Some((c, p * obj));
                    }
                }
                let Some((class, score)) = best else { continue };
                if score < threshold {
                    continue;
                }
                let cx = (v[0] + gx as f32) * s;
                let cy = (v[1] + gy as f32) * s;
                let w = v[2].clamp(-10.0, 10.0).exp() * s;
                let h = v[3].clamp(-10.0, 10.0).exp() * s;
                boxes.push(RawBox {
                    x0: cx - w / 2.0,
                    y0: cy - h / 2.0,
                    x1: cx + w / 2.0,
                    y1: cy + h / 2.0,
                    class,
                    score,
                });
            }
        }
    }
    boxes
}

/// Class-wise non-maximum suppression: keeps the best box of each overlapping group, best first,
/// at most `max` boxes.
pub fn nms(mut boxes: Vec<RawBox>, iou: f32, max: usize) -> Vec<RawBox> {
    boxes.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<RawBox> = Vec::new();
    for b in boxes {
        if kept.len() >= max {
            break;
        }
        if kept.iter().all(|k| k.class != b.class || k.iou(&b) <= iou) {
            kept.push(b);
        }
    }
    kept
}

/// Decodes, suppresses and maps the boxes back to normalized frame coordinates.
pub fn postprocess(out: &[f32], size: usize, lb: &Letterbox) -> Vec<Detection> {
    postprocess_at(out, size, lb, SCORE_THRESHOLD)
}

/// [`postprocess`] keeping boxes scored `threshold` or more.
pub fn postprocess_at(out: &[f32], size: usize, lb: &Letterbox, threshold: f32) -> Vec<Detection> {
    nms(decode(out, size, threshold), NMS_IOU, MAX_DETECTIONS)
        .into_iter()
        .map(|b| Detection {
            rect: lb.to_frame(b.x0, b.y0, b.x1, b.y1),
            class: b.class,
            score: b.score,
        })
        .filter(|d| d.rect.area() > 0.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::NormRect;

    /// An all-zero output for a `size` input with one cell set.
    fn output(size: usize, cell: usize, vals: &[(usize, f32)]) -> Vec<f32> {
        let mut out = vec![0.0; cells(size) * CELL];
        for &(i, v) in vals {
            out[cell * CELL + i] = v;
        }
        out
    }

    #[test]
    fn grid_for_416_has_3549_cells() {
        assert_eq!(cells(416), 52 * 52 + 26 * 26 + 13 * 13);
        assert_eq!(cells(416), 3549);
    }

    #[test]
    fn coco_classes_map_to_person_vehicle_and_animal() {
        assert_eq!(map_coco(0), Some(Class::Person));
        for i in [1, 2, 3, 5, 7] {
            assert_eq!(map_coco(i), Some(Class::Vehicle), "{i}");
        }
        assert_eq!(map_coco(4), None, "airplane");
        assert_eq!(map_coco(6), None, "train");
        for i in 14..=23 {
            assert_eq!(map_coco(i), Some(Class::Animal), "{i}");
        }
        assert_eq!(map_coco(24), None, "backpack");
        assert_eq!(map_coco(79), None);
    }

    #[test]
    fn a_cell_decodes_with_its_grid_offset_and_stride() {
        // The stride-8 grid is 4×4 for a 32 input; cell 5 is (gx 1, gy 1).
        let h = 2.0f32.ln();
        let out = output(32, 5, &[(0, 0.5), (1, 0.5), (3, h), (4, 0.9), (5, 0.8)]);
        let b = decode(&out, 32, 0.3);
        assert_eq!(b.len(), 1);
        let b = b[0];
        assert_eq!(b.class, Class::Person);
        assert!((b.score - 0.72).abs() < 1e-6);
        // Centre (1.5 * 8, 1.5 * 8) = (12, 12); size (8, 16).
        assert!(
            (b.x0 - 8.0).abs() < 1e-4 && (b.x1 - 16.0).abs() < 1e-4,
            "{b:?}"
        );
        assert!(
            (b.y0 - 4.0).abs() < 1e-4 && (b.y1 - 20.0).abs() < 1e-4,
            "{b:?}"
        );
    }

    #[test]
    fn later_strides_follow_the_first_grid() {
        // 32 input: 16 cells at stride 8, 4 at stride 16, 1 at stride 32. Cell 20 is the last.
        let out = output(32, 20, &[(0, 0.5), (1, 0.5), (4, 1.0), (5 + 2, 0.9)]);
        let b = decode(&out, 32, 0.3);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].class, Class::Vehicle);
        // Centre 16, size 32 at stride 32.
        assert!(
            b[0].x0.abs() < 1e-4 && (b[0].x1 - 32.0).abs() < 1e-4,
            "{:?}",
            b[0]
        );
    }

    #[test]
    fn low_scores_unshown_classes_and_bad_lengths_are_dropped() {
        // High objectness but only an unshown class (airplane).
        let out = output(32, 0, &[(4, 0.99), (5 + 4, 0.99)]);
        assert!(decode(&out, 32, 0.3).is_empty());
        // Objectness × class below the threshold.
        let out = output(32, 0, &[(4, 0.5), (5, 0.5)]);
        assert!(decode(&out, 32, 0.3).is_empty());
        assert!(decode(&[0.0; 10], 32, 0.3).is_empty());
    }

    #[test]
    fn the_best_shown_class_wins() {
        // Person 0.4, dog 0.7, airplane 0.99 (not shown).
        let out = output(32, 0, &[(4, 1.0), (5, 0.4), (5 + 16, 0.7), (5 + 4, 0.99)]);
        let b = decode(&out, 32, 0.3);
        assert_eq!(b[0].class, Class::Animal);
        assert!((b[0].score - 0.7).abs() < 1e-6);
    }

    fn raw(x0: f32, class: Class, score: f32) -> RawBox {
        RawBox {
            x0,
            y0: 0.0,
            x1: x0 + 10.0,
            y1: 10.0,
            class,
            score,
        }
    }

    #[test]
    fn nms_keeps_the_best_of_overlapping_boxes_per_class() {
        let boxes = vec![
            raw(0.0, Class::Person, 0.6),
            raw(1.0, Class::Person, 0.9),
            raw(1.0, Class::Vehicle, 0.5),
            raw(50.0, Class::Person, 0.4),
        ];
        let kept = nms(boxes, 0.45, 10);
        assert_eq!(
            kept,
            vec![
                raw(1.0, Class::Person, 0.9),
                raw(1.0, Class::Vehicle, 0.5),
                raw(50.0, Class::Person, 0.4),
            ]
        );
        let two = vec![raw(0.0, Class::Person, 0.5), raw(50.0, Class::Person, 0.4)];
        assert_eq!(nms(two, 0.45, 1).len(), 1);
    }

    #[test]
    fn postprocess_maps_boxes_to_the_frame() {
        // A 64×32 frame letterboxed into 32: scale 0.5, picture in the top 16 rows.
        let lb = Letterbox {
            scale: 0.5,
            frame_w: 64,
            frame_h: 32,
        };
        let out = output(32, 5, &[(0, 0.5), (1, 0.5), (4, 1.0), (5, 1.0)]);
        let d = postprocess(&out, 32, &lb);
        assert_eq!(d.len(), 1);
        // Box (8..16, 8..16) in a 32×16 picture.
        assert_eq!(d[0].rect, NormRect::new(0.25, 0.5, 0.5, 1.0));
        assert_eq!(d[0].class, Class::Person);
    }
}
