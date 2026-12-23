//! Tests of the live locate job: the held picture, the stop, the newest scan and the runner entry.

use std::future::Future;

use camdeck_core::caps::DecodeMode;
use camdeck_core::error::Error;
use camdeck_core::frame::FrameSlot;
use camdeck_core::ids::SessionId;
use camdeck_core::secret::InMemorySecretStore;
use camdeck_core::traits::{BoxFuture, ProviderEvent, ProviderHealth, SourceOpener, StreamSession};
use camdeck_media::runner::TileRunner;
use tokio::sync::{broadcast, watch};

use super::*;

#[path = "locate_tests/ends.rs"]
mod ends;
#[path = "locate_tests/found.rs"]
mod found_answer;
#[path = "locate_tests/held.rs"]
mod held;
#[path = "locate_tests/matched.rs"]
mod matched;
#[path = "locate_tests/newest.rs"]
mod newest;
#[path = "locate_tests/start.rs"]
mod start_job;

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

/// The senders keep the health and events channels of a tile open.
type Rig = (
    watch::Sender<ProviderHealth>,
    broadcast::Sender<ProviderEvent>,
);

fn tile() -> (Arc<TileHandle>, Rig) {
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
    (Arc::new(handle), (health_tx, events_tx))
}

fn camera() -> DeviceId {
    DeviceId::new("cam-1")
}

/// A small picture; two numbers give two different pictures.
fn pic(n: u8) -> RgbImage {
    RgbImage::from_pixel(2, 2, image::Rgb([n, n, n]))
}
