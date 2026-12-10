//! The frame half of the scan state machine: settling, the still-picture check, and writing.

use std::time::Instant;

use camdeck_pano::geom::Thumb;
use camdeck_pano::manifest::Outcome;

use super::super::budget::ScanBudget;
use super::super::run::{Phase, Then};
use super::super::thumb::is_still;
use super::super::types::{AbortReason, FrameMeta, SaveFailure, ScanAction};
use super::ScanController;

impl ScanController {
    pub(super) fn frame_ready(&mut self, now: Instant, thumb: Thumb, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        let Phase::Settling { done_at, last } = &mut run.phase else {
            return;
        };
        let done_at = *done_at;
        run.capture_errors = 0;
        let stable = last.as_ref().is_some_and(|l| is_still(l, &thumb));
        let timed_out = now >= done_at + ScanBudget::SETTLE + ScanBudget::STABILITY_EXTRA;
        if !stable && !timed_out {
            *last = Some(thumb);
            out.push(ScanAction::Capture {
                not_before: now + ScanBudget::STABILITY_PROBE,
            });
            return;
        }
        let verdict = run.route.on_frame(&thumb);
        let Some(stop) = run.current.as_ref() else {
            return;
        };
        if verdict.keep && stop.save {
            let meta = FrameMeta {
                index: u32::try_from(run.frames.len()).unwrap_or(u32::MAX),
                anchor: stop.anchor.clone(),
                settle_ms: u32::try_from(now.saturating_duration_since(done_at).as_millis())
                    .unwrap_or(u32::MAX),
                unstable: !stable,
                pulse: stop.pulse,
                measured_shift: verdict.measured_shift,
            };
            run.phase = Phase::Saving;
            out.push(ScanAction::Save(meta));
            return;
        }
        if !stop.save {
            run.skipped.push(stop.step_no);
        }
        self.cool_down(now, Then::Next, out);
    }

    pub(super) fn capture_failed(&mut self, now: Instant, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if !matches!(run.phase, Phase::Settling { .. }) {
            return;
        }
        run.capture_errors += 1;
        if run.capture_errors >= 2 {
            self.abort(now, AbortReason::StreamLost, out);
        } else {
            out.push(ScanAction::Capture { not_before: now });
        }
    }

    pub(super) fn saved(
        &mut self,
        now: Instant,
        record: camdeck_pano::manifest::FrameRecord,
        out: &mut Vec<ScanAction>,
    ) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        // A frame written after an abort is on disk, so it still goes in the manifest.
        run.frames.push(record);
        if !matches!(run.phase, Phase::Saving) {
            return;
        }
        if run.park_skipped {
            self.finish(Outcome::Aborted, None, out);
        } else {
            // After an abort the cooldown leads to the park instead of the next stop.
            self.cool_down(now, Then::Next, out);
        }
    }

    /// The frame could not be written: the scan stops, keeping a reason given before.
    pub(super) fn save_failed(
        &mut self,
        now: Instant,
        why: SaveFailure,
        out: &mut Vec<ScanAction>,
    ) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if !matches!(run.phase, Phase::Saving) {
            return;
        }
        run.abort.get_or_insert(match why {
            SaveFailure::Privacy => AbortReason::PrivacyUnavailable,
            SaveFailure::Storage => AbortReason::StorageFailed,
        });
        if run.park_skipped {
            self.finish(Outcome::Aborted, None, out);
        } else {
            self.cool_down(now, Then::Park, out);
        }
    }
}
