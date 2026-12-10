//! A one-shot people and vehicle search for frames that are about to be saved (ADR-0046
//! section 6).
//!
//! The live detection worker samples frames and may drop them; a saved scan frame must never
//! skip the search. So the scan runs its own CPU copy of the model on demand: the whole frame,
//! then a 2×2 grid of overlapping tiles so small people far away are still found. Any failure
//! is an error, never an empty answer: the caller must not save the frame then.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use super::model::{self, INPUT, Infer, TractModel};
use super::{Bgra, Class, Detection, NormRect, preprocess, yolox};

/// Lowest score that still masks: lower than live alerts, because a missed face is worse than
/// a grey box on a bush.
pub const SCORE: f32 = 0.25;
/// Share of a tile's size that overlaps its neighbour.
pub const OVERLAP: f32 = 0.10;
/// The whole search for one frame must finish within this time.
pub const DEADLINE: Duration = Duration::from_secs(3);

/// Why a frame could not be searched.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PrivacyError {
    /// The model file is not installed.
    #[error("privacy masking unavailable: the detection model is missing")]
    Missing,
    /// The model failed to load or to run.
    #[error("privacy masking unavailable: {0}")]
    Model(String),
    /// The search ran past its deadline.
    #[error("privacy masking unavailable: the search took too long")]
    Deadline,
    /// The frame buffer is malformed.
    #[error("privacy masking unavailable: the frame is not readable")]
    BadFrame,
}

/// Finds the people and vehicles in a frame before it is saved. A trait so the save path can
/// be tested without the model.
pub trait MaskDetector: Send {
    /// Every person and vehicle in `frame` scored [`SCORE`] or more, in frame coordinates.
    /// Fails when the search cannot finish by `deadline`.
    fn detect_now(
        &mut self,
        frame: &Bgra<'_>,
        deadline: Instant,
    ) -> Result<Vec<Detection>, PrivacyError>;
}

/// [`MaskDetector`] backed by the shipped YOLOX model.
pub struct ModelDetector {
    infer: Box<dyn Infer>,
    input: Vec<f32>,
}

impl ModelDetector {
    /// Wraps a loaded model.
    pub fn new(infer: Box<dyn Infer>) -> Self {
        Self {
            infer,
            input: Vec::new(),
        }
    }

    /// Loads the shipped model on the CPU.
    pub fn load() -> Result<Self, PrivacyError> {
        let path = model::find().ok_or(PrivacyError::Missing)?;
        let m = TractModel::load(&path).map_err(|e| PrivacyError::Model(format!("{e:#}")))?;
        Ok(Self::new(Box::new(m)))
    }

    /// The boxes in one view, mapped from view to frame coordinates by `place`.
    fn run(&mut self, view: &Bgra<'_>, place: Rect) -> Result<Vec<Detection>, PrivacyError> {
        let lb =
            preprocess::letterbox(view, INPUT, &mut self.input).ok_or(PrivacyError::BadFrame)?;
        let infer = &mut self.infer;
        let input = &self.input;
        let out = catch_unwind(AssertUnwindSafe(|| infer.run(input)))
            .map_err(|_| PrivacyError::Model("the model panicked".into()))?
            .map_err(|e| PrivacyError::Model(format!("{e:#}")))?;
        Ok(yolox::postprocess_at(&out, INPUT, &lb, SCORE)
            .into_iter()
            .filter(|d| masked_class(d.class))
            .map(|d| Detection {
                rect: place.to_frame(d.rect),
                ..d
            })
            .collect())
    }
}

impl MaskDetector for ModelDetector {
    fn detect_now(
        &mut self,
        frame: &Bgra<'_>,
        deadline: Instant,
    ) -> Result<Vec<Detection>, PrivacyError> {
        if !frame.is_valid() {
            return Err(PrivacyError::BadFrame);
        }
        let mut found = Vec::new();
        for place in views(frame.width, frame.height) {
            if Instant::now() >= deadline {
                return Err(PrivacyError::Deadline);
            }
            let view = place.crop(frame).ok_or(PrivacyError::BadFrame)?;
            found.extend(self.run(&view, place)?);
        }
        // A slow last view still counts: its answer came after the deadline.
        if Instant::now() > deadline {
            return Err(PrivacyError::Deadline);
        }
        Ok(found)
    }
}

/// Whether boxes of `class` are hidden in saved frames.
pub fn masked_class(class: Class) -> bool {
    matches!(class, Class::Person | Class::Vehicle)
}

/// A pixel rectangle of the frame that the model looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    frame_w: usize,
    frame_h: usize,
}

impl Rect {
    /// The pixels of `frame` inside the rectangle.
    fn crop<'a>(&self, frame: &Bgra<'a>) -> Option<Bgra<'a>> {
        let start = self.y * frame.stride + self.x * 4;
        let view = Bgra {
            width: self.w,
            height: self.h,
            stride: frame.stride,
            data: frame.data.get(start..)?,
        };
        view.is_valid().then_some(view)
    }

    /// Maps a rectangle normalised to this view onto the whole frame.
    fn to_frame(self, r: NormRect) -> NormRect {
        let (fw, fh) = (self.frame_w as f32, self.frame_h as f32);
        let x = |v: f32| (self.x as f32 + v * self.w as f32) / fw;
        let y = |v: f32| (self.y as f32 + v * self.h as f32) / fh;
        NormRect::new(x(r.x0), y(r.y0), x(r.x1), y(r.y1))
    }
}

/// The whole frame, then the four tiles of a 2×2 grid. Each tile reaches [`OVERLAP`] of its
/// size past the middle line, so something cut by the line is whole in one tile.
pub fn views(width: usize, height: usize) -> Vec<Rect> {
    let rect = |x, y, w, h| Rect {
        x,
        y,
        w,
        h,
        frame_w: width,
        frame_h: height,
    };
    let mut out = vec![rect(0, 0, width, height)];
    let tile = |len: usize| {
        let half = len.div_ceil(2);
        (half + (half as f32 * OVERLAP).round() as usize).min(len)
    };
    let (tw, th) = (tile(width), tile(height));
    if tw == 0 || th == 0 {
        return out;
    }
    for (x, y) in [
        (0, 0),
        (width - tw, 0),
        (0, height - th),
        (width - tw, height - th),
    ] {
        out.push(rect(x, y, tw, th));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testutil::solid;

    #[test]
    fn the_frame_is_searched_whole_and_in_four_overlapping_tiles() {
        let v = views(1000, 600);
        assert_eq!(v.len(), 5);
        assert_eq!((v[0].w, v[0].h), (1000, 600));
        for t in &v[1..] {
            assert_eq!((t.w, t.h), (550, 330));
            assert!(t.x + t.w <= 1000 && t.y + t.h <= 600);
        }
        // The left and right tiles share a band around the middle line.
        assert!(v[1].x + v[1].w > v[2].x);
        assert!(v[1].y + v[1].h > v[3].y);
    }

    #[test]
    fn a_box_in_a_tile_maps_back_to_the_frame() {
        let br = views(1000, 600)[4];
        let r = br.to_frame(NormRect::new(0.0, 0.0, 1.0, 1.0));
        assert!(
            (r.x0 - 0.45).abs() < 1e-3 && (r.y0 - 0.45).abs() < 1e-3,
            "{r:?}"
        );
        assert!(
            (r.x1 - 1.0).abs() < 1e-6 && (r.y1 - 1.0).abs() < 1e-6,
            "{r:?}"
        );
    }

    #[test]
    fn a_tile_crop_starts_at_its_corner() {
        let (data, stride) = solid(40, 20, [1, 2, 3]);
        let frame = Bgra {
            width: 40,
            height: 20,
            stride,
            data: &data,
        };
        for t in views(40, 20) {
            let c = t.crop(&frame).expect("crop");
            assert_eq!((c.width, c.height), (t.w, t.h));
            assert_eq!(c.bgr(t.w - 1, t.h - 1), [1, 2, 3]);
        }
    }

    /// Answers one person scored 0.3 in every view, after `delay`.
    struct Fake {
        delay: Duration,
        fail: bool,
    }

    impl Infer for Fake {
        fn run(&mut self, _input: &[f32]) -> anyhow::Result<Vec<f32>> {
            std::thread::sleep(self.delay);
            if self.fail {
                anyhow::bail!("broken");
            }
            let mut out = vec![0.0; yolox::cells(INPUT) * yolox::CELL];
            let four = 4f32.ln();
            out[..6].copy_from_slice(&[2.0, 2.0, four, four, 1.0, 0.3]);
            Ok(out)
        }
    }

    fn detect(
        delay_ms: u64,
        fail: bool,
        deadline: Duration,
    ) -> Result<Vec<Detection>, PrivacyError> {
        let (data, stride) = solid(64, 48, [9, 9, 9]);
        let frame = Bgra {
            width: 64,
            height: 48,
            stride,
            data: &data,
        };
        let fake = Fake {
            delay: Duration::from_millis(delay_ms),
            fail,
        };
        ModelDetector::new(Box::new(fake)).detect_now(&frame, Instant::now() + deadline)
    }

    #[test]
    fn a_low_scored_person_is_still_masked_in_every_view() {
        let found = detect(0, false, DEADLINE).expect("found");
        assert_eq!(found.len(), 5);
        assert!(found.iter().all(|d| d.class == Class::Person));
    }

    #[test]
    fn a_model_error_fails_the_search() {
        let res = detect(0, true, DEADLINE);
        assert!(matches!(res, Err(PrivacyError::Model(_))), "{res:?}");
    }

    #[test]
    fn a_search_past_the_deadline_fails() {
        let res = detect(20, false, Duration::from_millis(30));
        assert_eq!(res, Err(PrivacyError::Deadline));
    }
}
