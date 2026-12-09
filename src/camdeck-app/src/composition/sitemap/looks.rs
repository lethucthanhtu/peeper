//! The colour look of each person in a still, for pairing the same person across cameras
//! (ADR-0067).
//!
//! A look is a coarse colour histogram of the person's box, taken from the still while it is in
//! memory and only when the owner left appearance on. It is never written anywhere: it lives in
//! the analysis (see `crate::sitemap::Look`) until the first draft is ready.

use camdeck_sitemap::Hist;

use super::people::{FootHead, bgra_from_rgb};
use crate::sitemap::Look;

/// Half the width of a person's box as a share of its height; a standing person is about this
/// slim, and the detector's own box width is not kept.
const HALF_WIDTH_OF_HEIGHT: f32 = 0.2;

/// The look of each of `people` in `img`, in order; `None` where the box gives no usable colours.
pub fn looks_of(img: &image::RgbImage, people: &[FootHead]) -> Vec<Option<Look>> {
    if people.is_empty() {
        return Vec::new();
    }
    let (w, h) = img.dimensions();
    let bgra = bgra_from_rgb(img);
    people
        .iter()
        .map(|&(foot, head)| {
            let half = (foot[1] - head[1]).abs() * HALF_WIDTH_OF_HEIGHT;
            let (fw, fh) = (w as f32, h as f32);
            let rect = [
                (foot[0] - half) / fw,
                head[1].min(foot[1]) / fh,
                (foot[0] + half) / fw,
                head[1].max(foot[1]) / fh,
            ];
            Hist::from_bgra(&bgra, w, h, w as usize * 4, rect).map(Look::new)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use camdeck_sitemap::pairing::same_person;

    use super::*;

    /// A 100x100 picture, left half red and right half blue.
    fn picture() -> image::RgbImage {
        image::RgbImage::from_fn(100, 100, |x, _| {
            if x < 50 {
                image::Rgb([200, 20, 20])
            } else {
                image::Rgb([20, 20, 200])
            }
        })
    }

    fn look(l: &Option<Look>) -> Option<&Hist> {
        l.as_ref().map(Look::hist)
    }

    #[test]
    fn each_person_gets_the_colours_of_their_own_box() {
        let people = [([25.0, 90.0], [25.0, 30.0]), ([75.0, 90.0], [75.0, 30.0])];
        let looks = looks_of(&picture(), &people);
        assert_eq!(looks.len(), 2);
        assert!(same_person(look(&looks[0]), look(&looks[0]), true));
        assert!(!same_person(look(&looks[0]), look(&looks[1]), true));
    }

    #[test]
    fn a_box_with_no_area_has_no_look() {
        let looks = looks_of(&picture(), &[([25.0, 50.0], [25.0, 50.0])]);
        assert_eq!(looks, vec![None]);
    }

    #[test]
    fn no_people_give_no_looks() {
        assert!(looks_of(&picture(), &[]).is_empty());
    }
}
