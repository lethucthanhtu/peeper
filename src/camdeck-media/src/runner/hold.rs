//! Keeping a tile awake from outside the UI: [`TileHandle::hold_live`] and its [`LiveHold`].
//!
//! A hold counts in `Ui::holds`; the runner reads the count next to the UI's own `visible` (see
//! `Runner::apply_ui`), so a held tile stays live while the Map hides it (ADR-0074).

use std::sync::Arc;

use super::TileHandle;

impl TileHandle {
    /// Keeps the tile awake (decoding and handing off frames, or reopening if it had paused)
    /// while the returned [`LiveHold`] lives, even when the UI hides the tile. The UI's own
    /// visibility is kept and applies again once the last hold is released.
    pub fn hold_live(self: &Arc<Self>) -> LiveHold {
        self.ui.send_modify(|ui| ui.holds += 1);
        LiveHold(Arc::clone(self))
    }

    /// How many [`LiveHold`]s keep the tile awake now.
    pub fn holds(&self) -> u32 {
        self.ui.borrow().holds
    }
}

/// Keeps a tile awake while it lives; see [`TileHandle::hold_live`].
pub struct LiveHold(Arc<TileHandle>);

impl Drop for LiveHold {
    fn drop(&mut self) {
        self.0
            .ui
            .send_modify(|ui| ui.holds = ui.holds.saturating_sub(1));
    }
}
