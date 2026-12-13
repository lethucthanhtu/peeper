//! Frames the UI skipped, for `--perf-report` (ADR-0073, plan P0.7).
//!
//! The decoder numbers each frame it puts in a tile's frame slot (`DecodedFrame::seq`, from 1
//! per pipeline). The UI takes the newest frame when it paints; a gap between two taken
//! numbers is a decoded frame that was replaced before it was ever shown. These counts do not
//! include access units the demuxer dropped before decoding.
//!
//! [`on_present`] (through [`taken`]) is called for every taken frame and costs one relaxed atomic load unless
//! [`enable`] ran (only `--perf-report` calls it).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

use camdeck_core::frame::DecodedFrame;
use camdeck_core::ids::DeviceId;
use camdeck_core::sync::lock;
use serde::Serialize;

static ENABLED: AtomicBool = AtomicBool::new(false);
static TILES: LazyLock<Mutex<HashMap<DeviceId, Counter>>> = LazyLock::new(Mutex::default);

/// Starts counting; called once by `--perf-report`.
pub fn enable() {
    ENABLED.store(true, Relaxed);
}

/// The UI took frame `seq` of tile `id` to paint it.
pub fn on_present(id: &DeviceId, seq: u64) {
    if !ENABLED.load(Relaxed) {
        return;
    }
    lock(&TILES).entry(id.clone()).or_default().present(seq);
}

/// Counts `frame`, which the UI took from tile `id`'s slot, and hands it back.
pub fn taken(id: &DeviceId, frame: Option<DecodedFrame>) -> Option<DecodedFrame> {
    if let Some(f) = &frame {
        on_present(id, f.seq);
    }
    frame
}

/// Frames shown and skipped by every tile so far.
pub fn totals() -> Totals {
    lock(&TILES)
        .values()
        .fold(Totals::default(), |t, c| t.add(c.totals))
}

/// Frames shown and skipped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Totals {
    /// Frames the UI painted.
    pub presented: u64,
    /// Decoded frames replaced before the UI painted them.
    pub skipped: u64,
}

impl Totals {
    fn add(self, other: Totals) -> Totals {
        Totals {
            presented: self.presented + other.presented,
            skipped: self.skipped + other.skipped,
        }
    }

    /// Skipped frames as a percentage of all decoded frames; 0 when there were none.
    pub fn drop_pct(self) -> f64 {
        let all = self.presented + self.skipped;
        if all == 0 {
            0.0
        } else {
            self.skipped as f64 * 100.0 / all as f64
        }
    }
}

/// One tile's counts and the last number it showed.
#[derive(Debug, Default)]
struct Counter {
    last: Option<u64>,
    totals: Totals,
}

impl Counter {
    fn present(&mut self, seq: u64) {
        // A number at or below the last one means a new pipeline (reconnect or stream
        // switch) started counting from 1 again: no gap to count.
        if let Some(last) = self.last.filter(|l| seq > *l) {
            self.totals.skipped += seq - last - 1;
        }
        self.last = Some(seq);
        self.totals.presented += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter(seqs: &[u64]) -> Totals {
        let mut c = Counter::default();
        for s in seqs {
            c.present(*s);
        }
        c.totals
    }

    #[test]
    fn gaps_between_shown_numbers_are_skipped_frames() {
        let t = counter(&[1, 2, 5, 6, 9]);
        assert_eq!(
            t,
            Totals {
                presented: 5,
                skipped: 4
            }
        );
    }

    #[test]
    fn a_restarted_pipeline_is_not_a_gap() {
        let t = counter(&[10, 11, 1, 2, 4]);
        assert_eq!(
            t,
            Totals {
                presented: 5,
                skipped: 1
            }
        );
    }

    #[test]
    fn the_first_frame_of_a_tile_counts_no_gap() {
        assert_eq!(
            counter(&[7]),
            Totals {
                presented: 1,
                skipped: 0
            }
        );
    }

    #[test]
    fn drop_pct_is_skipped_over_all_decoded() {
        assert_eq!(
            Totals {
                presented: 3,
                skipped: 1
            }
            .drop_pct(),
            25.0
        );
        assert_eq!(Totals::default().drop_pct(), 0.0);
    }

    #[test]
    fn totals_add_every_tile() {
        let a = Totals {
            presented: 2,
            skipped: 1,
        };
        let b = Totals {
            presented: 5,
            skipped: 0,
        };
        assert_eq!(
            a.add(b),
            Totals {
                presented: 7,
                skipped: 1
            }
        );
    }
}
