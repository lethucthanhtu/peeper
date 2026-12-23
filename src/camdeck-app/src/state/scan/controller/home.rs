//! The end of a scan: the way home, and the check that the camera arrived (ADR-0078 section 4).

use std::time::Instant;

use camdeck_pano::manifest::{Outcome, StitchResult};

use super::ScanController;
use crate::state::scan::budget::ScanBudget;
use crate::state::scan::run::{Phase, Run};
use crate::state::scan::types::{AbortReason, HomeCheck, ScanAction};

impl ScanController {
    /// The park answered; `ok` is false when it returned an error. A failed park still ends
    /// the scan the same way, but the report says the camera may not be back at home. A good
    /// answer is no proof: only [`Self::home_checked`] can report the camera at home.
    pub(super) fn park_done(&mut self, now: Instant, ok: bool, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if !matches!(run.phase, Phase::Parking) {
            return;
        }
        if ok {
            run.home_answered = Some(now);
        } else {
            run.parked = Some(false);
        }
        if run.abort.is_some() {
            self.finish(Outcome::Aborted, None, out);
        } else if run.frames.len() >= 2 {
            run.phase = Phase::Stitching;
            out.push(ScanAction::Stitch);
        } else {
            self.finish(
                Outcome::Failed,
                Some("too few frames to stitch".into()),
                out,
            );
        }
    }

    /// The panorama is ready. The scan counts from here on; what is left is the check, when
    /// the camera answered its way home and nobody moved it since.
    pub(super) fn stitch_done(
        &mut self,
        now: Instant,
        result: StitchResult,
        out: &mut Vec<ScanAction>,
    ) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if !matches!(run.phase, Phase::Stitching) {
            return;
        }
        run.stitch = Some(result);
        match run.home_answered {
            Some(answered) if !run.left_home => {
                let until = now + ScanBudget::HOME_CHECK;
                run.phase = Phase::Checking { until };
                out.push(ScanAction::CheckHome {
                    not_before: answered + ScanBudget::HOME_SETTLE,
                });
                out.push(ScanAction::WakeAt(until));
            }
            _ => self.finish(Outcome::Done, None, out),
        }
    }

    /// The check answered.
    pub(super) fn home_checked(&mut self, check: HomeCheck, out: &mut Vec<ScanAction>) {
        let Some(run) = self.checking() else {
            return;
        };
        run.parked = match check {
            HomeCheck::Home => Some(true),
            HomeCheck::Elsewhere => Some(false),
            HomeCheck::Unknown => None,
        };
        self.finish(Outcome::Done, None, out);
    }

    /// Ends a check that ran past its time, without a verdict.
    pub(super) fn check_overdue(&mut self, now: Instant, out: &mut Vec<ScanAction>) {
        if let Some(run) = &self.run
            && let Phase::Checking { until } = run.phase
            && now >= until
        {
            self.end_check(out);
        }
    }

    /// An abort while the panorama is stitched: the camera is parked, so only the user or the
    /// app closing stops it. A move by hand takes the camera away from home again.
    pub(super) fn abort_stitch(&mut self, reason: AbortReason, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if matches!(reason, AbortReason::Stopped | AbortReason::Shutdown) {
            run.abort = Some(reason);
            out.push(ScanAction::CancelHelper);
            self.finish(Outcome::Aborted, None, out);
        } else if reason.hands_over() {
            run.left_home = true;
        }
    }

    /// An abort during the check. The panorama is ready, so the scan stays done.
    pub(super) fn abort_check(&mut self, reason: AbortReason, out: &mut Vec<ScanAction>) {
        let ends = matches!(
            reason,
            AbortReason::Stopped | AbortReason::Shutdown | AbortReason::DeviceGone
        );
        if ends || reason.hands_over() {
            self.end_check(out);
        }
    }

    fn end_check(&mut self, out: &mut Vec<ScanAction>) {
        out.push(ScanAction::CancelHelper);
        self.finish(Outcome::Done, None, out);
    }

    fn checking(&mut self) -> Option<&mut Run> {
        self.run
            .as_mut()
            .filter(|r| matches!(r.phase, Phase::Checking { .. }))
    }
}
