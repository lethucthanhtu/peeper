//! Runs the [`ScanEffect`]s of a PTZ panorama scan (ADR-0046).
//!
//! Every effect runs on its own task and answers with [`ScanEvent::Runner`] carrying the
//! scan number it was given, so the reducer drops answers of an earlier scan. Moves go
//! straight to the camera's PTZ, never through `Msg::Ptz`. Frames come from the tile's own
//! decoder, never from a device or cloud snapshot.

use std::sync::Arc;
use std::time::Instant;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::DeviceId;
use camdeck_media::runner::TileHandle;
use image::RgbImage;

use super::TileDevice;
use super::ptz_fallback::warn_failed;
use super::runtime::{Notifier, Runtime};
use crate::state::scan::{
    PixelLayout, SaveFailure, ScanEffect, ScanEvent, ScanInput, ScanStep, thumbnail,
};
use crate::state::{AppState, Msg};

mod moves;
mod session;

/// Starts the work of `effect`.
pub(super) fn run(rt: &Runtime, _state: &AppState, effect: ScanEffect, n: Notifier) {
    match effect {
        ScanEffect::Begin { seq, .. } => session::begin(seq),
        ScanEffect::Move { seq, device, step } => {
            let dev = match step {
                ScanStep::Preset(_) => rt.tiles.preset_device(&device),
                ScanStep::Pulse { .. } | ScanStep::Absolute(_) => rt.tiles.ptz_device(&device),
            };
            rt.handle.spawn(async move {
                let input = match send_step(dev, &step).await {
                    Ok(()) => ScanInput::MoveDone,
                    Err(e) => {
                        warn_failed("scan move failed", &e, "scan");
                        ScanInput::MoveFailed
                    }
                };
                reply(&n, seq, input);
            });
        }
        ScanEffect::Park {
            seq,
            device,
            home,
            fire_and_forget,
        } => {
            let dev = rt.tiles.preset_device(&device);
            rt.handle.spawn(async move {
                let input = match send_step(dev, &ScanStep::Preset(home)).await {
                    Ok(()) => ScanInput::ParkDone,
                    Err(e) => {
                        warn_failed("scan park failed", &e, "scan");
                        ScanInput::ParkFailed
                    }
                };
                if !fire_and_forget {
                    reply(&n, seq, input);
                }
            });
        }
        ScanEffect::Capture {
            seq,
            device,
            not_before,
        } => capture(rt, seq, &device, not_before, n),
        ScanEffect::Save { seq, .. } => {
            // Privacy masking is not wired yet: fail closed, nothing reaches the disk.
            session::take_frame(seq);
            reply(&n, seq, ScanInput::SaveFailed(SaveFailure::Privacy));
        }
        ScanEffect::Stitch { seq } => {
            reply(
                &n,
                seq,
                ScanInput::StitchFailed("stitching is not available".into()),
            );
        }
        ScanEffect::CancelStitch { .. } => {}
        ScanEffect::WakeAt { seq, at } => {
            rt.handle.spawn(async move {
                tokio::time::sleep_until(at.into()).await;
                reply(&n, seq, ScanInput::Tick);
            });
        }
        ScanEffect::Finish { seq, .. } => session::end(seq),
    }
}

fn reply(n: &Notifier, seq: u64, input: ScanInput) {
    n.send(Msg::Scan(ScanEvent::Runner { seq, input }));
}

/// Sends `step` to the camera behind `dev`.
async fn send_step(dev: Option<Arc<TileDevice>>, step: &ScanStep) -> Result<(), Error> {
    let dev = dev.ok_or(Error::Offline { device: None })?;
    let d = dev.get().await?;
    let ptz = d.ptz().ok_or(Error::NotSupported {
        capability: CapabilityKind::Ptz,
    })?;
    moves::run_step(ptz, step).await
}

/// Takes a frame decoded no earlier than `not_before`, keeps it for the save and answers
/// with its thumbnail.
fn capture(rt: &Runtime, seq: u64, device: &DeviceId, not_before: Instant, n: Notifier) {
    let Some(h) = rt.tiles.handles.get(device).cloned() else {
        reply(&n, seq, ScanInput::CaptureFailed);
        return;
    };
    rt.handle.spawn(async move {
        let input = match grab(&h, not_before).await {
            Some((frame, thumb)) => {
                if !session::put_frame(seq, frame) {
                    return;
                }
                ScanInput::FrameReady { thumb }
            }
            None => ScanInput::CaptureFailed,
        };
        reply(&n, seq, input);
    });
}

async fn grab(
    h: &TileHandle,
    not_before: Instant,
) -> Option<(RgbImage, camdeck_pano::geom::Thumb)> {
    let jpeg = h.frame_jpeg_after(not_before).await.ok()?;
    tokio::task::spawn_blocking(move || decode(&jpeg))
        .await
        .ok()
        .flatten()
}

/// Decodes a tile JPEG and makes its stability thumbnail.
fn decode(jpeg: &[u8]) -> Option<(RgbImage, camdeck_pano::geom::Thumb)> {
    let frame = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgb8();
    let thumb = thumbnail(
        frame.width() as usize,
        frame.height() as usize,
        frame.as_raw(),
        PixelLayout::RGB,
    )?;
    Some((frame, thumb))
}
