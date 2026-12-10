//! Runs the [`ScanEffect`]s of a PTZ panorama scan (ADR-0046).
//!
//! Every effect runs on its own task and answers with [`ScanEvent::Runner`] carrying the
//! scan number it was given, so the reducer drops answers of an earlier scan. Moves go
//! straight to the camera's PTZ, never through `Msg::Ptz`. Frames come from the tile's own
//! decoder, never from a device or cloud snapshot. Frames are masked before they are written
//! (see [`save`]).

use std::sync::Arc;
use std::time::Instant;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{Device, Ptz};
use camdeck_media::runner::TileHandle;
use image::RgbImage;

use super::TileDevice;
use super::ptz_fallback::warn_failed;
use super::runtime::{Notifier, Runtime};
use crate::detect::privacy::{MaskDetector, ModelDetector, PrivacyError};
use crate::state::scan::{
    AbortReason, FrameMeta, PixelLayout, SaveFailure, ScanBudget, ScanEffect, ScanEvent, ScanInput,
    ScanReport, ScanStep, thumbnail,
};
use crate::state::{AppState, Msg};

mod mask;
mod moves;
mod save;
mod session;
mod stitch;
mod store;
#[cfg(test)]
mod stub;

/// Starts the work of `effect`.
pub(super) fn run(rt: &Runtime, _state: &AppState, effect: ScanEffect, n: Notifier) {
    match effect {
        ScanEffect::Begin {
            seq,
            device,
            mode,
            home_preset,
            hfov_prior_deg,
        } => {
            let start = store::ScanStart {
                device: &device,
                mode,
                home_preset,
                hfov_prior_deg,
            };
            session::begin(seq, begin_work(rt, &start));
        }
        ScanEffect::Move { seq, device, step } => {
            let dev = match step {
                ScanStep::Preset(_) => rt.tiles.preset_device(&device),
                ScanStep::Pulse { .. } | ScanStep::Absolute(_) => rt.tiles.ptz_device(&device),
            };
            rt.handle.spawn(async move {
                let may_stop = move || session::may_stop(seq);
                let input = match send_step(dev, &step, &may_stop).await {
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
            // On the way out a pulse may still be turning the camera: the park stops it first,
            // and the pulse leaves its own stop out so it cannot cut into the park.
            let stopper = fire_and_forget
                .then(|| rt.tiles.ptz_device(&device))
                .flatten();
            if fire_and_forget {
                session::hand_over(seq);
            }
            let (done_tx, done_rx) = std::sync::mpsc::channel();
            rt.handle.spawn(async move {
                let input = match send_park(stopper, dev, &home).await {
                    Ok(()) => ScanInput::ParkDone,
                    Err(e) => {
                        warn_failed("scan park failed", &e, "scan");
                        ScanInput::ParkFailed
                    }
                };
                if fire_and_forget {
                    let _ = done_tx.send(());
                } else {
                    reply(&n, seq, input);
                }
            });
            if fire_and_forget {
                // The app is closing: the park gets a short while before the runtime goes down.
                // This blocks the UI thread, so it runs only on the exit path: the reducer asks
                // for a fire-and-forget park only when it handles `ScanEvent::Shutdown`.
                let _ = done_rx.recv_timeout(ScanBudget::SHUTDOWN_PARK);
            }
        }
        ScanEffect::Capture {
            seq,
            device,
            not_before,
        } => capture(rt, seq, &device, not_before, n),
        ScanEffect::Save { seq, meta } => save_frame(rt, seq, meta, n),
        ScanEffect::Stitch { seq } => start_stitch(rt, seq, n),
        ScanEffect::CancelStitch { seq } => session::cancel_stitch(seq),
        ScanEffect::WakeAt { seq, at } => {
            rt.handle.spawn(async move {
                tokio::time::sleep_until(at.into()).await;
                reply(&n, seq, ScanInput::Tick);
            });
        }
        ScanEffect::Finish { seq, report } => finish(rt, seq, report),
    }
}

fn reply(n: &Notifier, seq: u64, input: ScanInput) {
    n.send(Msg::Scan(ScanEvent::Runner { seq, input }));
}

/// Makes the scan's folder under the data folder. A folder that cannot be made fails the
/// first save, which aborts the scan as a storage failure.
fn begin_work(rt: &Runtime, start: &store::ScanStart<'_>) -> save::Work {
    let now = time::OffsetDateTime::now_utc();
    let mut noise = [0u8; 3];
    if getrandom::fill(&mut noise).is_err() {
        // The noise only keeps two scans of one second apart; the clock will do.
        let [_, a, b, c] = now.nanosecond().to_be_bytes();
        noise = [a, b, c];
    }
    let folder = store::ScanFolder::create(&rt.data_dir().scans(), start, now, noise)
        // Only the kind: the error text can hold the data folder's path.
        .map_err(|e| tracing::warn!(kind = %e.kind(), "scan folder not made"))
        .ok();
    save::Work {
        folder,
        detector: None,
    }
}

/// Masks and writes the frame the last capture kept, off the UI thread.
fn save_frame(rt: &Runtime, seq: u64, meta: FrameMeta, n: Notifier) {
    let (Some(frame), Some(work)) = (session::take_frame(seq), session::work(seq)) else {
        reply(&n, seq, ScanInput::SaveFailed(SaveFailure::Storage));
        return;
    };
    rt.handle.spawn_blocking(move || {
        let res = save::save(&mut session::lock(&work), load_detector, &meta, frame);
        let input = match res {
            Ok(record) => ScanInput::Saved { record },
            Err(e) => ScanInput::SaveFailed(e),
        };
        reply(&n, seq, input);
    });
}

fn load_detector() -> Result<Box<dyn MaskDetector>, PrivacyError> {
    Ok(Box::new(ModelDetector::load()?))
}

/// Stitches the saved frames in the helper; a stop aborts the task, which kills the helper.
fn start_stitch(rt: &Runtime, seq: u64, n: Notifier) {
    let dir = session::work(seq)
        .and_then(|w| {
            session::lock(&w)
                .folder
                .as_ref()
                .map(|f| f.dir().to_owned())
        })
        .ok_or(stitch::StitchError::Result);
    let (dir, exe) = match dir.and_then(|d| Ok((d, stitch::helper_path()?))) {
        Ok(found) => found,
        Err(e) => return reply(&n, seq, ScanInput::StitchFailed(e.to_string())),
    };
    let data_dir = rt.data_dir().root().to_owned();
    let task = rt.handle.spawn(async move {
        let progress = |done, total| reply(&n, seq, ScanInput::StitchProgress { done, total });
        let input = match stitch::stitch(&exe, &data_dir, &dir, progress).await {
            Ok(result) => ScanInput::StitchDone(result),
            Err(e) => {
                tracing::warn!(error = %e, "scan stitch failed");
                ScanInput::StitchFailed(e.to_string())
            }
        };
        reply(&n, seq, input);
    });
    if !session::set_stitch(seq, task.abort_handle()) {
        task.abort();
    }
}

/// Writes the final manifest once any running save is done.
fn finish(rt: &Runtime, seq: u64, report: ScanReport) {
    // After the user's own command took the camera, a running pulse leaves its stop out so it
    // does not cut into the user's move. The takeover check puts this effect before the user's.
    if report.abort_reason.is_some_and(AbortReason::skips_park) {
        session::hand_over(seq);
    }
    let Some(work) = session::end(seq) else {
        return;
    };
    rt.handle.spawn_blocking(move || {
        if let Some(folder) = session::lock(&work).folder.as_mut()
            && let Err(e) = folder.finish(&report)
        {
            tracing::warn!(kind = %e.kind(), "scan manifest not finished");
        }
    });
}

/// The device behind `dev`; a camera that does not answer in time fails it.
async fn device(dev: Option<Arc<TileDevice>>) -> Result<Arc<dyn Device>, Error> {
    let dev = dev.ok_or(Error::Offline { device: None })?;
    moves::bounded(dev.get()).await
}

fn ptz_of(d: &dyn Device) -> Result<&dyn Ptz, Error> {
    d.ptz().ok_or(Error::NotSupported {
        capability: CapabilityKind::Ptz,
    })
}

/// Sends `step` to the camera behind `dev`; see [`moves::run_step`] for when a pulse stops.
async fn send_step(
    dev: Option<Arc<TileDevice>>,
    step: &ScanStep,
    may_stop: &(dyn Fn() -> bool + Send + Sync),
) -> Result<(), Error> {
    let d = device(dev).await?;
    moves::run_step(ptz_of(d.as_ref())?, step, may_stop).await
}

/// Parks the camera behind `dev` at `home`, after a best-effort stop through `stopper` when
/// one is given (the PTZ device can differ from the preset device).
async fn send_park(
    stopper: Option<Arc<TileDevice>>,
    dev: Option<Arc<TileDevice>>,
    home: &PresetId,
) -> Result<(), Error> {
    let stop_dev = match stopper {
        Some(s) => device(Some(s)).await.ok(),
        None => None,
    };
    let stop = stop_dev.as_deref().and_then(|d| d.ptz());
    let d = device(dev).await?;
    moves::park(stop, ptz_of(d.as_ref())?, home).await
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
