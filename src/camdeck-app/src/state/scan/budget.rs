//! The hard limits of a scan (ADR-0046 section 2) and the session's move ledger.
//!
//! The limits are constants on purpose: they protect a camera's motors and the owner's trust,
//! and no setting, agent or dialog can raise them.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The fixed limits every scan runs under.
#[derive(Clone, Copy, Debug)]
pub struct ScanBudget;

impl ScanBudget {
    /// Moves one scan may send, the closing park included.
    pub const MOVES_PER_SCAN: u32 = 15;
    /// Moves all scans together may send in [`Self::LEDGER_WINDOW`].
    pub const MOVES_PER_WINDOW: usize = 40;
    /// The rolling window of the session ledger.
    pub const LEDGER_WINDOW: Duration = Duration::from_secs(60 * 60);
    /// A scan that is not parking by then is aborted; the park itself may run past it.
    pub const DEADLINE: Duration = Duration::from_secs(5 * 60);
    /// Least time between two moves sent to the camera.
    pub const COOLDOWN: Duration = Duration::from_secs(3);
    /// Wait after a move reports done before the first capture.
    pub const SETTLE: Duration = Duration::from_secs(2);
    /// Extra wait for a still picture after [`Self::SETTLE`]; then the frame is taken anyway
    /// and flagged unstable.
    pub const STABILITY_EXTRA: Duration = Duration::from_secs(2);
    /// Gap between two captures while waiting for a still picture.
    pub const STABILITY_PROBE: Duration = Duration::from_millis(500);
    /// A live stream that stays down this long aborts the scan.
    pub const STREAM_LOSS: Duration = Duration::from_secs(10);
    /// Everything the scan sends at app shutdown, the stop and then the park, must finish
    /// within this; the app waits no longer.
    pub const SHUTDOWN_PARK: Duration = Duration::from_secs(2);
    /// The part of [`Self::SHUTDOWN_PARK`] the stop gets at shutdown. It goes first; the park
    /// has whatever time is left.
    pub const SHUTDOWN_STOP: Duration = Duration::from_secs(1);
    /// Wait after the camera answered the park before a picture may show where it is.
    pub const HOME_SETTLE: Duration = Duration::from_secs(4);
    /// The whole check that the camera is back at home; past it the check has no verdict. It
    /// has room for two looks that each take their longest.
    pub const HOME_CHECK: Duration = Duration::from_secs(90);
    /// Moves the ledger must have room for before a scan starts (three steps and the park).
    pub const START_ROOM: usize = 4;
    /// Consecutive move errors that abort the scan.
    pub const MAX_MOVE_ERRORS: u32 = 2;
}

/// Every scan move of this session, so all scans together stay under
/// [`ScanBudget::MOVES_PER_WINDOW`] per [`ScanBudget::LEDGER_WINDOW`].
#[derive(Clone, Debug, Default)]
pub struct MoveLedger {
    sent: VecDeque<Instant>,
}

impl MoveLedger {
    fn prune(&mut self, now: Instant) {
        while self
            .sent
            .front()
            .is_some_and(|&t| now.saturating_duration_since(t) >= ScanBudget::LEDGER_WINDOW)
        {
            self.sent.pop_front();
        }
    }

    /// Moves still allowed in the window ending at `now`.
    pub fn room(&mut self, now: Instant) -> usize {
        self.prune(now);
        ScanBudget::MOVES_PER_WINDOW.saturating_sub(self.sent.len())
    }

    /// Records a move sent at `now`. `false` (and nothing recorded) when the window is full.
    pub fn record(&mut self, now: Instant) -> bool {
        if self.room(now) == 0 {
            return false;
        }
        self.sent.push_back(now);
        true
    }
}
