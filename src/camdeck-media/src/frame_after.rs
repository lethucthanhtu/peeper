//! A local frame taken no earlier than a given moment (PTZ panorama scan, ADR-0046).

use std::time::{Duration, Instant};

use camdeck_core::error::Error;

use crate::runner::TileHandle;

/// How long [`TileHandle::frame_jpeg_after`] waits for the frame once its moment has come.
pub const FRAME_AFTER_TIMEOUT: Duration = Duration::from_secs(3);

impl TileHandle {
    /// Waits until `not_before`, then encodes the latest locally decoded frame as JPEG.
    /// Fails with [`Error::Timeout`] when the frame takes longer than
    /// [`FRAME_AFTER_TIMEOUT`]. Like [`TileHandle::frame_jpeg`] it never calls a device or
    /// cloud snapshot API; a frozen stream still returns its last picture, which the scan's
    /// stability check catches.
    pub async fn frame_jpeg_after(&self, not_before: Instant) -> Result<Vec<u8>, Error> {
        tokio::time::sleep_until(not_before.into()).await;
        tokio::time::timeout(FRAME_AFTER_TIMEOUT, self.frame_jpeg())
            .await
            .map_err(|_| Error::Timeout)?
    }
}
