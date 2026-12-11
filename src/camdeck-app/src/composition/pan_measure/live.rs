//! The live picture of the measured camera, for the turning-range measurement (ADR-0074).

use std::sync::{Arc, Mutex};

use camdeck_core::traits::BoxFuture;
use camdeck_media::runner::{LiveHold, TileHandle};
use camdeck_pano::geom::Thumb;

use super::super::tile_follow::Current;
use crate::pan_measure::Frames;
use crate::state::scan::{PixelLayout, thumbnail};

/// The decoded live picture of the measured camera, when it has a tile. While it lives (the whole
/// run) the camera's tile stays awake: the Map hides every tile, and a hidden tile soon closes its
/// stream, which would leave a camera without a position blind. It follows the camera, not one
/// handle: a restarted tile is a new handle, and the hold moves to it at the next picture.
pub(super) struct Live {
    now: Current,
    /// The tile the hold is on; the hold ends when the tile is left or this is dropped.
    held: Mutex<Option<(Arc<TileHandle>, LiveHold)>>,
}

impl Live {
    pub(super) fn new(now: Current) -> Self {
        let live = Self {
            now,
            held: Mutex::new(None),
        };
        live.tile();
        live
    }

    /// The tile the camera has now, held awake; the hold leaves the tile it was on when that is
    /// another one.
    fn tile(&self) -> Option<Arc<TileHandle>> {
        let current = self.now.borrow().clone();
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let same = match (&*held, &current) {
            (Some((on, _)), Some(now)) => Arc::ptr_eq(on, now),
            (None, None) => true,
            _ => false,
        };
        if !same {
            *held = current.as_ref().map(|t| (Arc::clone(t), t.hold_live()));
        }
        current
    }
}

impl Frames for Live {
    fn grab(&self) -> BoxFuture<'_, Option<Thumb>> {
        Box::pin(async move {
            let jpeg = self.tile()?.frame_jpeg().await.ok()?;
            tokio::task::spawn_blocking(move || decode(&jpeg))
                .await
                .ok()
                .flatten()
        })
    }
}

fn decode(jpeg: &[u8]) -> Option<Thumb> {
    let frame = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgb8();
    thumbnail(
        frame.width() as usize,
        frame.height() as usize,
        frame.as_raw(),
        PixelLayout::RGB,
    )
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::DecodeMode;
    use camdeck_core::error::Error;
    use camdeck_core::frame::FrameSlot;
    use camdeck_core::ids::{DeviceId, SessionId};
    use camdeck_core::secret::InMemorySecretStore;
    use camdeck_core::traits::{ProviderHealth, SourceOpener, StreamSession};
    use camdeck_media::runner::TileRunner;
    use tokio::sync::{broadcast, watch};

    use super::*;
    use crate::composition::tiles::Tiles;

    /// A provider that never answers: the tile stays opening, which is all a hold needs.
    struct Silent;

    impl SourceOpener for Silent {
        fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
            Box::pin(std::future::pending())
        }

        fn close<'a>(&'a self, _session: &'a SessionId) -> BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    /// A tile on the silent provider; the senders keep its health and events channels open.
    fn tile() -> (
        TileHandle,
        (
            watch::Sender<ProviderHealth>,
            broadcast::Sender<camdeck_core::traits::ProviderEvent>,
        ),
    ) {
        let (health_tx, health) = watch::channel(ProviderHealth::Running);
        let (events_tx, events) = broadcast::channel(8);
        let handle = TileRunner::spawn(
            Arc::new(Silent),
            Arc::new(InMemorySecretStore::new()),
            health,
            None,
            DecodeMode::Cpu,
            true,
            events,
            None,
            Arc::new(FrameSlot::default()),
            Arc::new(|| {}),
        );
        (handle, (health_tx, events_tx))
    }

    fn id() -> DeviceId {
        DeviceId::new("cam-1")
    }

    #[tokio::test]
    async fn the_run_holds_the_tile_awake_until_it_ends() {
        let (handle, _rig) = tile();
        let mut tiles = Tiles::default();
        tiles.insert_handle(id(), handle);
        let tile = tiles.handles[&id()].clone();
        assert_eq!(tile.holds(), 0);

        let live = Live::new(tiles.follow(&id()));
        assert_eq!(tile.holds(), 1, "a run takes one hold");

        drop(live);
        assert_eq!(tile.holds(), 0, "the hold ends with the run");
    }

    #[tokio::test]
    async fn a_restarted_tile_is_held_in_place_of_the_stopped_one() {
        let (first, _rig1) = tile();
        let mut tiles = Tiles::default();
        tiles.insert_handle(id(), first);
        let old = tiles.handles[&id()].clone();
        let live = Live::new(tiles.follow(&id()));
        assert_eq!(old.holds(), 1);

        tiles.stop(&id());
        let (second, _rig2) = tile();
        tiles.insert_handle(id(), second);
        let new = tiles.handles[&id()].clone();

        let now = live.tile().expect("the camera has its new tile");
        assert!(Arc::ptr_eq(&now, &new), "the run follows the restart");
        assert_eq!(old.holds(), 0, "the dead tile is let go");
        assert_eq!(new.holds(), 1, "the new tile is held awake");

        drop(live);
        assert_eq!(new.holds(), 0);
    }

    /// The production path: the sweep only ever calls `grab`, which moves the hold to a restarted
    /// tile on its own.
    #[tokio::test(start_paused = true)]
    async fn a_grab_after_a_restart_holds_the_new_tile_and_lets_the_old_one_go() {
        let (first, _rig1) = tile();
        let mut tiles = Tiles::default();
        tiles.insert_handle(id(), first);
        let old = tiles.handles[&id()].clone();
        let live = Live::new(tiles.follow(&id()));
        assert!(live.grab().await.is_none());
        assert_eq!(old.holds(), 1);

        tiles.stop(&id());
        let (second, _rig2) = tile();
        tiles.insert_handle(id(), second);
        let new = tiles.handles[&id()].clone();
        assert_eq!(new.holds(), 0, "nothing holds the new tile until a grab");

        // The silent tile has no picture; the grab still takes the hold on it.
        assert!(live.grab().await.is_none());
        assert_eq!(old.holds(), 0, "the dead tile is let go");
        assert_eq!(new.holds(), 1, "the new tile is held awake");

        drop(live);
        assert_eq!(new.holds(), 0, "the hold ends with the run");
    }

    #[tokio::test]
    async fn a_stopped_tile_is_let_go_and_a_later_one_is_held() {
        let (first, _rig1) = tile();
        let mut tiles = Tiles::default();
        tiles.insert_handle(id(), first);
        let old = tiles.handles[&id()].clone();
        let live = Live::new(tiles.follow(&id()));

        tiles.stop(&id());
        assert!(live.tile().is_none(), "no tile, no picture");
        assert_eq!(old.holds(), 0);

        let (second, _rig2) = tile();
        tiles.insert_handle(id(), second);
        assert!(live.tile().is_some());
        assert_eq!(tiles.handles[&id()].holds(), 1);
    }

    #[tokio::test]
    async fn a_camera_without_a_tile_gives_no_picture() {
        let mut tiles = Tiles::default();
        let live = Live::new(tiles.follow(&id()));
        assert!(live.grab().await.is_none());
    }
}
