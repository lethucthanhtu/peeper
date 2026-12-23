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
use camdeck_pano::manifest::{ScanManifest, StartOrigin};
use image::RgbImage;

use super::TileDevice;
use super::ptz_fallback::warn_failed;
use super::runtime::{Notifier, Runtime};
use crate::detect::privacy::{MaskDetector, ModelDetector, PrivacyError};
use crate::sitemap::CancelFlag;
use crate::state::scan::{
    FrameMeta, PixelLayout, SaveFailure, ScanBudget, ScanEffect, ScanEvent, ScanInput, ScanOrigin,
    ScanReport, ScanStep, thumbnail,
};
use crate::state::{AppState, Msg};

mod check;
mod cleanup;
mod home;
mod judge;
mod locate;
mod mask;
mod moves;
#[cfg(test)]
mod park_tests;
mod save;
mod session;
mod stitch;
mod store;
#[cfg(test)]
mod stub;

pub(in crate::composition) use check::{
    Helper, Outcome as LiveOutcome, locate_in_turn, manifest_of,
};
pub(in crate::composition) use judge::{HomePose, fresh, home_pose, judge, turned_deg};
#[cfg(test)]
pub(in crate::composition) use {check::Reason, locate::Located};

/// Starts the work of `effect`.
pub(super) fn run(rt: &Runtime, _state: &AppState, effect: ScanEffect, n: Notifier) {
    match effect {
        ScanEffect::Begin {
            seq,
            device,
            mode,
            home_preset,
            hfov_prior_deg,
            origin,
        } => {
            let start = store::ScanStart {
                device: &device,
                mode,
                home_preset,
                hfov_prior_deg,
                origin: match origin {
                    ScanOrigin::Dialog => StartOrigin::Dialog,
                    ScanOrigin::Map => StartOrigin::Map,
                },
            };
            session::begin(seq, begin_work(rt, &start));
        }
        ScanEffect::Move { seq, device, step } => {
            let dev = match step {
                ScanStep::Preset(_) => rt.tiles.preset_device(&device),
                ScanStep::Pulse { .. } | ScanStep::Absolute(_) => rt.tiles.ptz_device(&device),
            };
            let task = rt.handle.spawn(async move {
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
            session::set_step(seq, task);
        }
        ScanEffect::Park {
            seq,
            device,
            home,
            fire_and_forget,
        } => {
            if fire_and_forget {
                park_on_exit(rt, seq, &device, home);
            } else {
                park(rt, seq, &device, home, n);
            }
        }
        ScanEffect::Capture {
            seq,
            device,
            not_before,
        } => capture(rt, seq, &device, not_before, n),
        ScanEffect::Save { seq, meta } => save_frame(rt, seq, meta, n),
        ScanEffect::Stitch { seq } => start_stitch(rt, seq, n),
        ScanEffect::CheckHome {
            seq,
            device,
            not_before,
        } => home::start_check(rt, seq, &device, not_before, n),
        ScanEffect::CancelHelper { seq } => session::cancel_helper_task(seq),
        ScanEffect::WakeAt { seq, at } => {
            rt.handle.spawn(async move {
                tokio::time::sleep_until(at.into()).await;
                reply(&n, seq, ScanInput::Tick);
            });
        }
        ScanEffect::Finish { seq, report } => finish(rt, seq, report),
    }
}

/// Sends the camera of scan `seq` home and answers whether it got there.
fn park(rt: &Runtime, seq: u64, device: &DeviceId, home: PresetId, n: Notifier) {
    // A scan recalls its own moves; nothing cancels its park.
    send_home(rt, device, home, CancelFlag::default(), move |ok| {
        let input = if ok {
            ScanInput::ParkDone
        } else {
            ScanInput::ParkFailed
        };
        reply(&n, seq, input);
    });
}

/// Sends camera `device` to its preset `home` and tells `done` whether the camera confirmed it.
/// Nothing is sent once `cancelled` is set, but `done` still hears about it. Also used after a
/// crash, without a scan (`composition::sitemap`).
pub(in crate::composition) fn send_home(
    rt: &Runtime,
    device: &DeviceId,
    home: PresetId,
    cancelled: CancelFlag,
    done: impl FnOnce(bool) + Send + 'static,
) {
    let dev = rt.tiles.preset_device(device);
    let park = async move { send_park(dev, &home, &cancelled).await };
    rt.handle.spawn(async move { done(confirmed(park).await) });
}

/// Whether `park` sent the camera home. It runs in a task of its own, so there is an answer even when it
/// panics: whoever waits for the camera is never left waiting.
async fn confirmed(park: impl Future<Output = Result<bool, Error>> + Send + 'static) -> bool {
    match tokio::spawn(park).await {
        Ok(Ok(sent)) => sent,
        Ok(Err(e)) => {
            warn_failed("scan park failed", &e, "scan");
            false
        }
        Err(_) => {
            tracing::warn!("scan park ended without an answer");
            false
        }
    }
}

/// The app is closing: recalls a move still on its way, stops the camera of scan `seq`, then
/// tries to send it home, all within [`ScanBudget::SHUTDOWN_PARK`]. The stop has priority and the park is best effort in
/// the time left (see [`moves::on_exit`]).
fn park_on_exit(rt: &Runtime, seq: u64, device: &DeviceId, home: PresetId) {
    // A pulse still running leaves its stop out from here on, so it cannot cut into the stop
    // and the park sent below; a move it has not sent yet is recalled before the stop.
    session::hand_over(seq);
    let pulse = session::take_step(seq);
    let stopper = rt.tiles.ptz_device(device);
    let dev = rt.tiles.preset_device(device);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    rt.handle.spawn(async move {
        let stop = async {
            let d = self::device(stopper).await?;
            ptz_of(d.as_ref())?.stop().await
        };
        let recall = moves::recall(pulse);
        let cancelled = CancelFlag::default();
        let park = async { send_park(dev, &home, &cancelled).await.map(|_| ()) };
        let res = moves::on_exit(recall, stop, park, ScanBudget::SHUTDOWN_PARK).await;
        if let Err(e) = res {
            warn_failed("scan park failed", &e, "scan");
        }
        let _ = done_tx.send(());
    });
    // This blocks the UI thread, so it runs only on the exit path: the reducer asks for a
    // fire-and-forget park only when it handles `ScanEvent::Shutdown`. The work above ends
    // within the same budget, so this wait is no longer than that.
    let _ = done_rx.recv_timeout(ScanBudget::SHUTDOWN_PARK);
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

pub(in crate::composition) fn load_detector() -> Result<Box<dyn MaskDetector>, PrivacyError> {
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
    if !session::set_helper_task(seq, task.abort_handle()) {
        task.abort();
    }
}

/// Writes the final manifest once any running save is done.
fn finish(rt: &Runtime, seq: u64, report: ScanReport) {
    // After the user's own command took the controls, a running pulse leaves its stop out so it
    // does not cut into the user's move. The takeover check puts this effect before the user's.
    session::hand_over_for(seq, report.abort_reason);
    let Some(work) = session::end(seq) else {
        return;
    };
    let root = rt.data_dir().scans();
    rt.handle.spawn_blocking(move || {
        if let Some(manifest) = write_end(&work, &report) {
            cleanup::remove_older(&root, &manifest);
        }
    });
}

/// Writes the last manifest of a scan and returns it. `None` when there is no folder or the
/// write failed: the folder then does not say that the scan completed.
fn write_end(work: &session::SharedWork, report: &ScanReport) -> Option<ScanManifest> {
    let mut work = session::lock(work);
    let folder = work.folder.as_mut()?;
    if let Err(e) = folder.finish(report) {
        tracing::warn!(kind = %e.kind(), "scan manifest not finished");
        return None;
    }
    Some(folder.manifest().clone())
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

/// Parks the camera behind `dev` at `home`. `false` when `cancelled` was set before the command
/// went out; one that is on the wire cannot be called back.
async fn send_park(
    dev: Option<Arc<TileDevice>>,
    home: &PresetId,
    cancelled: &CancelFlag,
) -> Result<bool, Error> {
    let d = device(dev).await?;
    let ptz = ptz_of(d.as_ref())?;
    if cancelled.is_set() {
        return Ok(false);
    }
    moves::park(ptz, home).await.map(|()| true)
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

pub(in crate::composition) async fn grab(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sending_home_always_has_an_answer() {
        assert!(confirmed(async { Ok(true) }).await);
        assert!(!confirmed(async { Ok(false) }).await);
        assert!(!confirmed(async { Err(Error::Timeout) }).await);
        assert!(!confirmed(async { panic!("a driver bug") }).await);
    }
}
