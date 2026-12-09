//! Standing people in a still, found with the shipped YOLOX model (the detection pipeline of
//! `crate::detect`).
//!
//! The site map measures a person from the foot to the head, so only a whole, upright person is
//! useful: a sitting or partly hidden one, one cut off by the picture edge and one too small to
//! measure are dropped.

use std::sync::{Mutex, OnceLock};

use crate::detect::model::{INPUT, Infer as _, TractModel};
use crate::detect::{Bgra, Class, Detection, model, preprocess, yolox};

/// Least model confidence of a person that is kept.
pub const MIN_SCORE: f32 = 0.5;
/// Least box height over box width: below it the person sits or is partly hidden.
pub const MIN_ASPECT: f32 = 1.2;
/// A box whose top or bottom lies this close (share of the picture height) to the edge is cut off.
pub const EDGE_MARGIN: f32 = 0.01;
/// Least box height as a share of the picture height; smaller people are too far to measure.
pub const MIN_HEIGHT_SHARE: f32 = 0.04;

/// A person as `(foot, head)` in pixels of the picture.
pub type FootHead = ([f32; 2], [f32; 2]);

/// Finds people with the YOLOX-nano model, loading it the first time it is needed.
///
/// A missing or broken model file is logged once and then every call finds nobody.
#[derive(Default)]
pub struct PersonFinder {
    model: OnceLock<Option<Mutex<TractModel>>>,
}

impl PersonFinder {
    /// `(foot, head)` pixel pairs of the standing people in `img`, left to right.
    pub fn find(&self, img: &image::RgbImage) -> Vec<FootHead> {
        let Some(model) = self.model.get_or_init(load_model) else {
            return Vec::new();
        };
        let (w, h) = img.dimensions();
        let bgra = bgra_from_rgb(img);
        let frame = Bgra {
            width: w as usize,
            height: h as usize,
            stride: w as usize * 4,
            data: &bgra,
        };
        let mut input = Vec::new();
        let Some(lb) = preprocess::letterbox(&frame, INPUT, &mut input) else {
            return Vec::new();
        };
        let out = model.lock().unwrap_or_else(|e| e.into_inner()).run(&input);
        match out {
            Ok(out) => standing_people(&yolox::postprocess(&out, INPUT, &lb), w, h),
            Err(e) => {
                tracing::warn!("person detection failed on a still: {e:#}");
                Vec::new()
            }
        }
    }
}

/// Loads the model once; `None` (logged) when it is absent or does not load.
fn load_model() -> Option<Mutex<TractModel>> {
    let Some(path) = model::find() else {
        tracing::info!(
            "site map: {} not found, no people are measured",
            model::MODEL_FILE
        );
        return None;
    };
    match TractModel::load(&path) {
        Ok(m) => Some(Mutex::new(m)),
        Err(e) => {
            tracing::warn!("site map: the person model did not load: {e:#}");
            None
        }
    }
}

/// The picture as tightly packed BGRA with an opaque alpha.
pub(super) fn bgra_from_rgb(img: &image::RgbImage) -> Vec<u8> {
    let mut out = Vec::with_capacity(img.as_raw().len() / 3 * 4);
    for p in img.pixels() {
        out.extend_from_slice(&[p[2], p[1], p[0], 255]);
    }
    out
}

/// The whole, upright, measurable people among `dets` as `(foot, head)` in pixels of a `w`×`h`
/// picture, sorted left to right.
fn standing_people(dets: &[Detection], w: u32, h: u32) -> Vec<FootHead> {
    let (w, h) = (w as f32, h as f32);
    let mut people: Vec<FootHead> = dets
        .iter()
        .filter(|d| d.class == Class::Person && d.score >= MIN_SCORE)
        .filter(|d| is_standing(d, w, h))
        .map(|d| {
            let x = (d.rect.x0 + d.rect.x1) / 2.0 * w;
            ([x, d.rect.y1 * h], [x, d.rect.y0 * h])
        })
        .collect();
    people.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    people
}

/// Whether the box looks like a whole standing person in a `w`×`h` picture.
fn is_standing(d: &Detection, w: f32, h: f32) -> bool {
    let (bw, bh) = ((d.rect.x1 - d.rect.x0) * w, (d.rect.y1 - d.rect.y0) * h);
    bw > 0.0
        && bh / bw >= MIN_ASPECT
        && d.rect.y0 > EDGE_MARGIN
        && d.rect.y1 < 1.0 - EDGE_MARGIN
        && d.rect.y1 - d.rect.y0 >= MIN_HEIGHT_SHARE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::NormRect;

    fn det(class: Class, score: f32, [x0, y0, x1, y1]: [f32; 4]) -> Detection {
        Detection {
            rect: NormRect::new(x0, y0, x1, y1),
            class,
            score,
        }
    }

    fn person(rect: [f32; 4]) -> Detection {
        det(Class::Person, 0.9, rect)
    }

    /// On a 1000x1000 picture a box 0.1 wide and 0.3 tall is 100x300 px: aspect 3.
    const STANDING: [f32; 4] = [0.4, 0.5, 0.5, 0.8];

    #[test]
    fn a_standing_person_gives_the_bottom_and_top_centre() {
        let got = standing_people(&[person(STANDING)], 1000, 1000);
        assert_eq!(got.len(), 1);
        let (foot, head) = got[0];
        assert!((foot[0] - 450.0).abs() < 0.01 && (foot[1] - 800.0).abs() < 0.01);
        assert!((head[0] - 450.0).abs() < 0.01 && (head[1] - 500.0).abs() < 0.01);
    }

    #[test]
    fn the_aspect_is_measured_in_pixels_not_in_picture_shares() {
        // The same shares on a 1600x900 picture are 160x270 px: aspect 1.7, still standing.
        assert_eq!(standing_people(&[person(STANDING)], 1600, 900).len(), 1);
        // On a very wide picture they are 400x270 px: aspect 0.7, a sitting shape.
        assert!(standing_people(&[person(STANDING)], 4000, 900).is_empty());
    }

    #[test]
    fn sitting_or_partial_boxes_are_dropped() {
        let sitting = person([0.4, 0.5, 0.6, 0.7]);
        assert!(standing_people(&[sitting], 1000, 1000).is_empty());
    }

    #[test]
    fn boxes_cut_off_by_the_top_or_bottom_edge_are_dropped() {
        let head_cut = person([0.4, 0.005, 0.5, 0.4]);
        let foot_cut = person([0.4, 0.6, 0.5, 0.995]);
        assert!(standing_people(&[head_cut, foot_cut], 1000, 1000).is_empty());
        // Touching the side edge does not hide the foot or the head.
        let at_side = person([0.0, 0.5, 0.1, 0.8]);
        assert_eq!(standing_people(&[at_side], 1000, 1000).len(), 1);
    }

    #[test]
    fn people_under_four_percent_of_the_height_are_dropped() {
        let far = person([0.4, 0.50, 0.41, 0.53]);
        let near_enough = person([0.4, 0.50, 0.41, 0.55]);
        assert!(standing_people(&[far], 1000, 1000).is_empty());
        assert_eq!(standing_people(&[near_enough], 1000, 1000).len(), 1);
    }

    #[test]
    fn only_confident_people_are_kept() {
        let weak = det(Class::Person, MIN_SCORE - 0.01, STANDING);
        let car = det(Class::Vehicle, 0.99, STANDING);
        let motion = det(Class::Motion, 0.99, STANDING);
        assert!(standing_people(&[weak, car, motion], 1000, 1000).is_empty());
        let edge = det(Class::Person, MIN_SCORE, STANDING);
        assert_eq!(standing_people(&[edge], 1000, 1000).len(), 1);
    }

    #[test]
    fn people_come_out_left_to_right() {
        let right = person([0.7, 0.5, 0.8, 0.8]);
        let left = person([0.1, 0.5, 0.2, 0.8]);
        let middle = person([0.4, 0.5, 0.5, 0.8]);
        let got = standing_people(&[right, left, middle], 1000, 1000);
        let xs: Vec<f32> = got.iter().map(|(foot, _)| foot[0]).collect();
        assert_eq!(xs, vec![150.0, 450.0, 750.0]);
    }

    #[test]
    fn rgb_becomes_opaque_bgra() {
        let img = image::RgbImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                image::Rgb([10, 20, 30])
            } else {
                image::Rgb([40, 50, 60])
            }
        });
        assert_eq!(bgra_from_rgb(&img), vec![30, 20, 10, 255, 60, 50, 40, 255]);
    }

    /// Runs the shipped model when present; prints `SKIPPED` otherwise (see `model.rs`).
    #[test]
    fn a_flat_grey_picture_holds_no_person_when_the_model_is_present() {
        if model::find_or_skip().is_none() {
            return;
        }
        let img = image::RgbImage::from_pixel(640, 360, image::Rgb([120, 120, 120]));
        assert!(PersonFinder::default().find(&img).is_empty());
    }
}
