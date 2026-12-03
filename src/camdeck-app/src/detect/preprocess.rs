//! Letterboxing a BGRA frame into the model input, the way YOLOX was trained: keep the aspect
//! ratio, put the picture in the top-left corner, fill the rest with grey 114, and hand the model
//! planar BGR floats with raw `0..=255` values (no normalisation).

use super::{Bgra, NormRect};

/// Grey used for the padding, as in the YOLOX reference preprocessing.
pub const PAD: f32 = 114.0;

/// How a frame was placed in the square model input, so boxes can be mapped back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letterbox {
    /// Model input pixels per frame pixel.
    pub scale: f32,
    pub frame_w: usize,
    pub frame_h: usize,
}

impl Letterbox {
    /// Maps a box in model-input pixels to normalized frame coordinates (clamped).
    pub fn to_frame(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> NormRect {
        let w = self.frame_w as f32 * self.scale;
        let h = self.frame_h as f32 * self.scale;
        NormRect::new(x0 / w, y0 / h, x1 / w, y1 / h)
    }
}

/// Fills `out` with a `3 × size × size` CHW tensor (B, G, R planes) from `frame`, using
/// nearest-neighbour sampling. Returns `None` when the frame buffer is malformed.
pub fn letterbox(frame: &Bgra<'_>, size: usize, out: &mut Vec<f32>) -> Option<Letterbox> {
    if !frame.is_valid() || size == 0 {
        return None;
    }
    let scale = (size as f32 / frame.width as f32).min(size as f32 / frame.height as f32);
    let new_w = ((frame.width as f32 * scale) as usize).clamp(1, size);
    let new_h = ((frame.height as f32 * scale) as usize).clamp(1, size);
    let plane = size * size;
    out.clear();
    out.resize(3 * plane, PAD);
    // Source column for each destination column, computed once per frame.
    let cols: Vec<usize> = (0..new_w)
        .map(|x| (((x as f32 + 0.5) / scale) as usize).min(frame.width - 1))
        .collect();
    for y in 0..new_h {
        let sy = (((y as f32 + 0.5) / scale) as usize).min(frame.height - 1);
        let row = y * size;
        for (x, &sx) in cols.iter().enumerate() {
            let [b, g, r] = frame.bgr(sx, sy);
            out[row + x] = f32::from(b);
            out[plane + row + x] = f32::from(g);
            out[2 * plane + row + x] = f32::from(r);
        }
    }
    Some(Letterbox {
        scale,
        frame_w: frame.width,
        frame_h: frame.height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testutil;

    #[test]
    fn wide_frame_fills_the_top_and_pads_the_bottom_with_grey() {
        // 8×4 frame into a 4×4 input: scale 0.5, picture in rows 0..2, padding in rows 2..4.
        let (mut v, stride) = testutil::solid(8, 4, [10, 20, 30]);
        testutil::fill(&mut v, stride, (4, 0, 8, 4), [200, 100, 50]);
        let f = Bgra {
            width: 8,
            height: 4,
            stride,
            data: &v,
        };
        let mut out = Vec::new();
        let lb = letterbox(&f, 4, &mut out).unwrap();
        assert_eq!(lb.scale, 0.5);
        assert_eq!(out.len(), 3 * 16);
        // B plane row 0: left half from the first colour, right half from the second.
        assert_eq!(&out[0..4], &[10.0, 10.0, 200.0, 200.0]);
        // G and R planes keep BGR order.
        assert_eq!(out[16], 20.0);
        assert_eq!(out[32], 30.0);
        assert_eq!(out[32 + 3], 50.0);
        // Rows 2 and 3 are padding in every plane.
        for p in 0..3 {
            assert!(out[p * 16 + 8..p * 16 + 16].iter().all(|&v| v == PAD));
        }
    }

    #[test]
    fn tall_frame_pads_the_right_side() {
        let (v, stride) = testutil::solid(2, 4, [1, 1, 1]);
        let f = Bgra {
            width: 2,
            height: 4,
            stride,
            data: &v,
        };
        let mut out = Vec::new();
        letterbox(&f, 4, &mut out).unwrap();
        for y in 0..4 {
            assert_eq!(&out[y * 4..y * 4 + 4], &[1.0, 1.0, PAD, PAD]);
        }
    }

    #[test]
    fn boxes_map_back_to_normalized_frame_coordinates() {
        let lb = Letterbox {
            scale: 0.5,
            frame_w: 832,
            frame_h: 416,
        };
        // The picture spans 416×208 input pixels.
        let r = lb.to_frame(104.0, 52.0, 416.0, 300.0);
        assert_eq!(r, NormRect::new(0.25, 0.25, 1.0, 1.0));
    }

    #[test]
    fn malformed_frames_are_rejected() {
        let f = Bgra {
            width: 4,
            height: 4,
            stride: 16,
            data: &[0; 10],
        };
        assert!(letterbox(&f, 4, &mut Vec::new()).is_none());
    }
}
