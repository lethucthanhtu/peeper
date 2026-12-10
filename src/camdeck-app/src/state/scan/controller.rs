//! The scan state machine (ADR-0046 section 2).
//!
//! [`ScanController::step`] is pure: it takes the time and one event and answers with actions
//! for the runner. It never sleeps, so tests drive it with a fake clock.

use std::time::Instant;

use camdeck_core::ids::DeviceId;
use camdeck_pano::manifest::Outcome;

use super::budget::{MoveLedger, ScanBudget};
use super::plan::ScanPlan;
use super::run::{Phase, Run, Then};
use super::types::{AbortReason, ScanAction, ScanInput, ScanPhase, ScanStatus, StartError};

mod frames;

/// Runs at most one scan at a time and keeps the session's move ledger.
#[derive(Clone, Debug, Default)]
pub struct ScanController {
    ledger: MoveLedger,
    run: Option<Run>,
}

impl ScanController {
    /// A scan is running.
    pub fn is_active(&self) -> bool {
        self.run.is_some()
    }

    /// The camera being scanned.
    pub fn device(&self) -> Option<&DeviceId> {
        self.run.as_ref().map(|r| &r.device)
    }

    /// `id` is the camera being scanned.
    pub fn is_scanning(&self, id: &DeviceId) -> bool {
        self.device() == Some(id)
    }

    /// Scan moves the session ledger still allows.
    pub fn ledger_room(&mut self, now: Instant) -> usize {
        self.ledger.room(now)
    }

    /// A snapshot for the progress line.
    pub fn status(&self) -> Option<ScanStatus> {
        let run = self.run.as_ref()?;
        let phase = match run.phase {
            Phase::Moving => ScanPhase::Moving,
            Phase::Settling { .. } => ScanPhase::Capturing,
            Phase::Saving => ScanPhase::Saving,
            Phase::Cooldown { .. } => ScanPhase::CoolingDown,
            Phase::Parking => ScanPhase::Parking,
            Phase::Stitching => ScanPhase::Stitching,
        };
        Some(ScanStatus {
            device: run.device.clone(),
            phase,
            moves: run.moves,
            frames: u32::try_from(run.frames.len()).unwrap_or(u32::MAX),
            stitch: run.stitch_progress,
        })
    }

    /// Feeds one event at time `now` and returns what the runner must do.
    pub fn step(&mut self, now: Instant, input: ScanInput) -> Vec<ScanAction> {
        let mut out = Vec::new();
        if let ScanInput::Start { device, plan } = input {
            self.start(now, device, plan, &mut out);
            return out;
        }
        if self.run.is_none() {
            return out;
        }
        self.handle(now, input, &mut out);
        self.check_timers(now, &mut out);
        out
    }

    fn start(&mut self, now: Instant, device: DeviceId, plan: ScanPlan, out: &mut Vec<ScanAction>) {
        if self.run.is_some() {
            out.push(ScanAction::Rejected(StartError::Busy));
            return;
        }
        if self.ledger.room(now) < ScanBudget::START_ROOM {
            out.push(ScanAction::Rejected(StartError::BudgetExhausted));
            return;
        }
        self.run = Some(Run::new(device, plan, now));
        out.push(ScanAction::Started);
        out.push(ScanAction::WakeAt(now + ScanBudget::DEADLINE));
        self.next_move(now, out);
    }

    fn handle(&mut self, now: Instant, input: ScanInput, out: &mut Vec<ScanAction>) {
        match input {
            ScanInput::Start { .. } => {}
            ScanInput::MoveDone => self.move_done(now, out),
            ScanInput::MoveFailed => self.move_failed(now, out),
            ScanInput::FrameReady { thumb } => self.frame_ready(now, thumb, out),
            ScanInput::CaptureFailed => self.capture_failed(now, out),
            ScanInput::Saved { record } => self.saved(now, record, out),
            ScanInput::SaveFailed(why) => self.save_failed(now, why, out),
            ScanInput::ParkDone => self.park_done(true, out),
            ScanInput::ParkFailed => self.park_done(false, out),
            ScanInput::StitchProgress { done, total } => {
                if let Some(run) = self.run.as_mut() {
                    run.stitch_progress = Some((done, total));
                }
            }
            ScanInput::StitchDone(result) => {
                if self.phase_is(|p| matches!(p, Phase::Stitching)) {
                    if let Some(run) = self.run.as_mut() {
                        run.stitch = Some(result);
                    }
                    self.finish(Outcome::Done, None, out);
                }
            }
            ScanInput::StitchFailed(why) => {
                if self.phase_is(|p| matches!(p, Phase::Stitching)) {
                    self.finish(Outcome::Failed, Some(why), out);
                }
            }
            ScanInput::StreamDown => {
                if let Some(run) = self.run.as_mut() {
                    let since = *run.stream_down.get_or_insert(now);
                    out.push(ScanAction::WakeAt(since + ScanBudget::STREAM_LOSS));
                }
            }
            ScanInput::StreamUp => {
                if let Some(run) = self.run.as_mut() {
                    run.stream_down = None;
                }
            }
            ScanInput::Tick => self.tick(now, out),
            ScanInput::Abort(reason) => self.abort(now, reason, out),
        }
    }

    fn phase_is(&self, f: impl Fn(&Phase) -> bool) -> bool {
        self.run.as_ref().is_some_and(|r| f(&r.phase))
    }

    /// Deadline and stream loss, checked after every event while frames are being taken.
    fn check_timers(&mut self, now: Instant, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_ref() else {
            return;
        };
        if run.abort.is_some() || matches!(run.phase, Phase::Parking | Phase::Stitching) {
            return;
        }
        if now >= run.started + ScanBudget::DEADLINE {
            self.abort(now, AbortReason::Deadline, out);
        } else if run
            .stream_down
            .is_some_and(|since| now >= since + ScanBudget::STREAM_LOSS)
        {
            self.abort(now, AbortReason::StreamLost, out);
        }
    }

    fn tick(&mut self, now: Instant, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_ref() else {
            return;
        };
        if let Phase::Cooldown { until, then } = run.phase
            && now >= until
        {
            self.after_cooldown(now, then, out);
        }
    }

    fn after_cooldown(&mut self, now: Instant, then: Then, out: &mut Vec<ScanAction>) {
        let aborted = self.run.as_ref().is_some_and(|r| r.abort.is_some());
        match then {
            _ if aborted => self.park(now, out),
            Then::Park => self.park(now, out),
            Then::Next => self.next_move(now, out),
            Then::Retry => {
                if let Some(stop) = self.run.as_ref().and_then(|r| r.current.clone()) {
                    self.send(now, stop, out);
                }
            }
        }
    }

    /// Waits out the cooldown since the last move, then does `then`.
    fn cool_down(&mut self, now: Instant, then: Then, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        let until = run
            .last_done
            .map_or(now, |t| t + ScanBudget::COOLDOWN)
            .max(now);
        if until <= now {
            self.after_cooldown(now, then, out);
        } else {
            run.phase = Phase::Cooldown { until, then };
            out.push(ScanAction::WakeAt(until));
        }
    }

    fn next_move(&mut self, now: Instant, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        match run.route.next() {
            Some(stop) => self.send(now, stop, out),
            None => self.park(now, out),
        }
    }

    /// Sends a positioning move unless the budget needs the rest for the park.
    fn send(&mut self, now: Instant, stop: super::route::Stop, out: &mut Vec<ScanAction>) {
        let room = self.ledger.room(now);
        let Some(run) = self.run.as_mut() else {
            return;
        };
        // Keep one move of the scan and one of the ledger for the park.
        if run.moves + 1 >= ScanBudget::MOVES_PER_SCAN || room < 2 {
            run.budget_cut = true;
            self.park(now, out);
            return;
        }
        self.ledger.record(now);
        run.moves += 1;
        run.phase = Phase::Moving;
        out.push(ScanAction::Move(stop.step.clone()));
        run.current = Some(stop);
    }

    fn park(&mut self, now: Instant, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        self.ledger.record(now);
        run.moves += 1;
        run.phase = Phase::Parking;
        out.push(ScanAction::Park {
            home: run.plan.home.id.clone(),
            fire_and_forget: false,
        });
    }

    fn move_done(&mut self, now: Instant, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if !matches!(run.phase, Phase::Moving) {
            return;
        }
        run.errors = 0;
        run.last_done = Some(now);
        let capture = run.current.as_ref().is_some_and(|s| s.capture);
        if run.abort.is_some() || !capture {
            self.cool_down(now, Then::Next, out);
            return;
        }
        run.phase = Phase::Settling {
            done_at: now,
            last: None,
        };
        out.push(ScanAction::Capture {
            not_before: now + ScanBudget::SETTLE,
        });
    }

    fn move_failed(&mut self, now: Instant, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if !matches!(run.phase, Phase::Moving) {
            return;
        }
        run.errors += 1;
        run.last_done = Some(now);
        if run.abort.is_some() {
            self.cool_down(now, Then::Park, out);
            return;
        }
        if run.errors >= ScanBudget::MAX_MOVE_ERRORS {
            // The failed move has replied, so the park can follow the cooldown.
            run.abort = Some(AbortReason::MoveErrors);
            self.cool_down(now, Then::Park, out);
            return;
        }
        let Some(stop) = run.current.as_ref() else {
            return;
        };
        if stop.retry_on_error {
            self.cool_down(now, Then::Retry, out);
        } else {
            run.skipped.push(stop.step_no);
            self.cool_down(now, Then::Next, out);
        }
    }

    /// The park answered; `ok` is false when it returned an error. A failed park still ends
    /// the scan the same way, but the report says the camera may not be back at home.
    fn park_done(&mut self, ok: bool, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if !matches!(run.phase, Phase::Parking) {
            return;
        }
        run.parked = Some(ok);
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

    fn abort(&mut self, now: Instant, reason: AbortReason, out: &mut Vec<ScanAction>) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        match run.phase {
            Phase::Stitching => {
                // The camera is parked; only the user or the app closing stops the stitch.
                if matches!(reason, AbortReason::Stopped | AbortReason::Shutdown) {
                    run.abort = Some(reason);
                    out.push(ScanAction::CancelStitch);
                    self.finish(Outcome::Aborted, None, out);
                }
                return;
            }
            Phase::Parking => {
                run.abort.get_or_insert(reason);
                if reason.skips_park() || reason == AbortReason::Shutdown {
                    self.finish(Outcome::Aborted, None, out);
                }
                return;
            }
            _ => {}
        }
        if run.abort.is_some() && reason != AbortReason::Shutdown && !reason.skips_park() {
            return;
        }
        run.abort = Some(reason);
        if reason != AbortReason::Shutdown && matches!(run.phase, Phase::Saving) {
            // The frame being written answers first, so it lands in the manifest; that answer
            // parks the camera or, after a user move, ends the scan.
            run.park_skipped |= reason.skips_park();
        } else if reason.skips_park() {
            run.park_skipped = true;
            self.finish(Outcome::Aborted, None, out);
        } else if reason == AbortReason::Shutdown {
            self.ledger.record(now);
            run.moves += 1;
            out.push(ScanAction::Park {
                home: run.plan.home.id.clone(),
                fire_and_forget: true,
            });
            self.finish(Outcome::Aborted, None, out);
        } else if !matches!(run.phase, Phase::Moving) {
            // A running move ends first; its done or failed reply parks.
            self.cool_down(now, Then::Park, out);
        }
    }

    fn finish(&mut self, outcome: Outcome, failure: Option<String>, out: &mut Vec<ScanAction>) {
        if let Some(run) = self.run.take() {
            out.push(ScanAction::Finished(run.into_report(outcome, failure)));
        }
    }
}
