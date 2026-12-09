//! The detection tap: what the worker hands to the story for one analysed frame.
//!
//! Runs on the detection worker thread, on the model's boxes before any class or area filter.

use crate::detect::{Bgra, Detection};

#[cfg(feature = "story-preview")]
pub use on::{Feed, Seen, feed, set_appearance};

#[cfg(not(feature = "story-preview"))]
pub use off::{Feed, feed};

#[cfg(not(feature = "story-preview"))]
mod off {
    use super::{Bgra, Detection};

    /// Nothing: the story is not built in.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Feed {
        _off: (),
    }

    /// Nothing to collect without the `story-preview` feature.
    #[inline]
    pub fn feed(_frame: &Bgra<'_>, _dets: &[Detection]) -> Feed {
        Feed::default()
    }
}

#[cfg(feature = "story-preview")]
mod on {
    use std::sync::atomic::{AtomicBool, Ordering};

    use camdeck_sitemap::{Class, Det, Hist};

    use super::{Bgra, Detection};
    use crate::detect::Class as DetClass;

    /// Whether the worker takes colour histograms of people. Mirrors the `story_appearance`
    /// setting (off by default); the hub sets it on every poll.
    static APPEARANCE: AtomicBool = AtomicBool::new(false);

    /// Follow the `story_appearance` setting.
    pub fn set_appearance(on: bool) {
        APPEARANCE.store(on, Ordering::Relaxed);
    }

    /// One box the tracker should see, with the person's colour histogram when appearance is on.
    #[derive(Clone, PartialEq)]
    pub struct Seen {
        pub det: Det,
        pub hist: Option<Hist>,
    }

    /// Every person, vehicle and animal box of one frame, before the class and area filters.
    #[derive(Clone, Default, PartialEq)]
    pub struct Feed {
        pub seen: Vec<Seen>,
    }

    /// Only the count: the boxes and histograms are not for logs (ADR-0064).
    impl std::fmt::Debug for Feed {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Feed")
                .field("seen", &self.seen.len())
                .finish()
        }
    }

    /// Most boxes one frame may hand on: association is quadratic, and it runs on the worker.
    pub const MAX_DETS: usize = 64;

    /// Collect the object boxes of `frame`; motion regions are not objects and are skipped. At
    /// most [`MAX_DETS`] are kept, the highest scoring, and only those get a histogram.
    pub fn feed(frame: &Bgra<'_>, dets: &[Detection]) -> Feed {
        let appearance = APPEARANCE.load(Ordering::Relaxed);
        let mut objects: Vec<(Class, [f32; 4], f32)> = dets
            .iter()
            .filter_map(|d| {
                let class = match d.class {
                    DetClass::Person => Class::Person,
                    DetClass::Vehicle => Class::Vehicle,
                    DetClass::Animal => Class::Animal,
                    DetClass::Motion => return None,
                };
                let rect = [d.rect.x0, d.rect.y0, d.rect.x1, d.rect.y1];
                Some((class, rect, d.score))
            })
            .collect();
        objects.sort_by(|a, b| rank(b.2).total_cmp(&rank(a.2)));
        objects.truncate(MAX_DETS);
        let seen = objects
            .into_iter()
            .map(|(class, rect, score)| {
                let hist = (appearance && class == Class::Person)
                    .then(|| hist(frame, rect))
                    .flatten();
                Seen {
                    det: Det { rect, class, score },
                    hist,
                }
            })
            .collect();
        Feed { seen }
    }

    /// A score to sort by: one that is not a number ranks below every real one.
    fn rank(score: f32) -> f32 {
        if score.is_nan() {
            f32::NEG_INFINITY
        } else {
            score
        }
    }

    fn hist(frame: &Bgra<'_>, rect: [f32; 4]) -> Option<Hist> {
        let w = u32::try_from(frame.width).ok()?;
        let h = u32::try_from(frame.height).ok()?;
        Hist::from_bgra(frame.data, w, h, frame.stride, rect)
    }
}

#[cfg(all(test, feature = "story-preview"))]
mod tests;
