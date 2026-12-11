//! Lets work on the runtime follow one camera's tile across a restart.
//!
//! A tile is a [`TileHandle`] in [`Tiles`](super::tiles::Tiles); stopping it closes the handle and
//! starting it again makes a new one. Work that outlives a restart (the turning-range measurement,
//! ADR-0074) cannot keep the handle it saw at its start, so it follows the camera instead: the
//! tile code tells the follower each time the camera's handle changes.

use std::sync::Arc;

use camdeck_core::ids::DeviceId;
use camdeck_media::runner::TileHandle;
use tokio::sync::watch;

/// The tile of the followed camera as it is now; `None` while it has no tile.
pub(super) type Current = watch::Receiver<Option<Arc<TileHandle>>>;

/// The camera followed and the way to tell its follower. At most one camera at a time: only one
/// measurement runs.
#[derive(Default)]
pub(super) struct Follow(Option<(DeviceId, watch::Sender<Option<Arc<TileHandle>>>)>);

impl Follow {
    /// Follows `id`, whose tile is `tile` now, in place of any camera followed before.
    pub(super) fn start(&mut self, id: &DeviceId, tile: Option<Arc<TileHandle>>) -> Current {
        let (tx, rx) = watch::channel(tile);
        self.0 = Some((id.clone(), tx));
        rx
    }

    /// The tile of `id` is `tile` now (`None` once it is stopped). Forgets the follow when nobody
    /// watches it any more.
    pub(super) fn publish(&mut self, id: &DeviceId, tile: Option<Arc<TileHandle>>) {
        self.0.take_if(|(_, tx)| tx.is_closed());
        if let Some((on, tx)) = &self.0
            && on == id
        {
            tx.send_replace(tile);
        }
    }
}
