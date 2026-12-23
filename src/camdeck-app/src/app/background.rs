//! The background work that follows the app state: the tickers started once the window is
//! up, and the runtime switches re-read after every dispatch.

use super::CamDeckApp;
use crate::state::Msg;

#[cfg(test)]
mod tests;

impl CamDeckApp {
    /// Starts the update, preset and record-sync tickers and the sleep watch, then syncs once.
    pub(super) fn start_tickers(&mut self) {
        self.rt.start_update_ticker();
        self.rt.start_preset_scheduler();
        self.rt.start_sync_ticker();
        self.rt.start_wake_watch();
        // Sync on start: a signed-in account syncs without a click (ADR-0061).
        self.dispatch(vec![Msg::SyncStart]);
    }

    /// Hands what the state now plans to the runtime: preset schedules, the next record
    /// sync, PTZ observers and Eco.
    pub(super) fn follow_state(&mut self) {
        self.rt
            .set_schedules_active(self.state.has_enabled_preset_schedule());
        self.rt.set_sync_planned(self.state.sync_auto.planned());
        crate::wiring::sync_ptz_observers(&self.state, &mut self.rt);
        self.rt.eco.store(
            self.state.settings.eco,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}
