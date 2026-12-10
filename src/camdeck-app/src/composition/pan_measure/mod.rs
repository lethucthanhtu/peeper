//! Runs the turning-range measurement (ADR-0074): one camera on one task, cut short on request.
//!
//! The task owns the camera from the start to the stop after the way back. A cancel asks it to
//! come back; a takeover or a removal ends it without another command; the app closing ends it
//! and sends a stop and the home preset within a short budget.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{BoxFuture, Device, Ptz};
use camdeck_media::runner::TileHandle;
use camdeck_pano::geom::Thumb;
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use super::TileDevice;
use super::ptz_fallback::warn_failed;
use super::runtime::{Notifier, Runtime};
use crate::pan_measure::{Failure, Frames, Phase, Request, measure};
use crate::state::pan_measure::{Ending, MeasureEffect, MeasureMsg};
use crate::state::scan::{PixelLayout, ScanBudget, thumbnail};
use crate::state::{AppState, Msg};

/// Longest wait for the camera's connection before the measurement gives up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The measurement running now.
struct Session {
    seq: u64,
    token: CancellationToken,
    task: AbortHandle,
    device: DeviceId,
    home: Option<PresetId>,
}

fn session() -> MutexGuard<'static, Option<Session>> {
    static SESSION: OnceLock<Mutex<Option<Session>>> = OnceLock::new();
    SESSION
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Runs one effect of the measurement.
pub(super) fn run(rt: &Runtime, _state: &AppState, effect: MeasureEffect, n: Notifier) {
    match effect {
        MeasureEffect::Start {
            seq,
            device,
            request,
        } => start(rt, seq, device, request, n),
        MeasureEffect::Cancel { seq, ending } => cancel(rt, seq, ending),
    }
}

fn start(rt: &Runtime, seq: u64, device: DeviceId, request: Request, n: Notifier) {
    let dev = rt.tiles.ptz_device(&device);
    let frames = Live(rt.tiles.handles.get(&device).cloned());
    let token = CancellationToken::new();
    let cancel = token.clone();
    let home = request.home.clone();
    let task = rt.handle.spawn(async move {
        let progress = {
            let n = n.clone();
            move |phase: Phase| n.send(Msg::PanMeasure(MeasureMsg::Progress { seq, phase }))
        };
        let result = match connect(dev).await {
            Ok(d) => match ptz_of(d.as_ref()) {
                Ok(ptz) => measure(ptz, &frames, &request, &cancel, &progress).await,
                Err(e) => Err(failed(&e)),
            },
            Err(e) => Err(failed(&e)),
        };
        let mut s = session();
        if s.as_ref().is_some_and(|s| s.seq == seq) {
            *s = None;
        }
        drop(s);
        n.send(Msg::PanMeasure(MeasureMsg::Done { seq, result }));
    });
    *session() = Some(Session {
        seq,
        token,
        task: task.abort_handle(),
        device,
        home,
    });
}

fn cancel(rt: &Runtime, seq: u64, ending: Ending) {
    let mut s = session();
    if !s.as_ref().is_some_and(|s| s.seq == seq) {
        return;
    }
    if ending == Ending::Return {
        // The task stops the camera, brings it back and answers `Done`.
        if let Some(s) = s.as_ref() {
            s.token.cancel();
        }
        return;
    }
    let Some(run) = s.take() else {
        return;
    };
    drop(s);
    run.task.abort();
    if ending == Ending::Quit {
        stop_on_exit(rt, &run.device, run.home);
    }
}

/// The app is closing: stops the camera and recalls its home preset, within
/// [`ScanBudget::SHUTDOWN_PARK`]. Without a home preset the camera only stops.
fn stop_on_exit(rt: &Runtime, device: &DeviceId, home: Option<PresetId>) {
    let dev = rt.tiles.ptz_device(device);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    rt.handle.spawn(async move {
        let work = async {
            let d = connect(dev).await?;
            let ptz = ptz_of(d.as_ref())?;
            ptz.stop().await?;
            if let Some(home) = home {
                ptz.goto_preset(&home).await?;
            }
            Ok::<(), Error>(())
        };
        match tokio::time::timeout(ScanBudget::SHUTDOWN_PARK, work).await {
            Ok(Err(e)) => warn_failed("measurement stop failed", &e, "pan-measure"),
            Err(_) => warn_failed("measurement stop failed", &Error::Timeout, "pan-measure"),
            Ok(Ok(())) => {}
        }
        let _ = done_tx.send(());
    });
    // This blocks the UI thread, so it runs only on the exit path; the work above ends within
    // the same budget.
    let _ = done_rx.recv_timeout(ScanBudget::SHUTDOWN_PARK);
}

/// The device behind `dev`; a camera that does not answer in time fails it.
async fn connect(dev: Option<Arc<TileDevice>>) -> Result<Arc<dyn Device>, Error> {
    let dev = dev.ok_or(Error::Offline { device: None })?;
    tokio::time::timeout(CONNECT_TIMEOUT, dev.get())
        .await
        .unwrap_or(Err(Error::Timeout))
}

fn ptz_of(d: &dyn Device) -> Result<&dyn Ptz, Error> {
    d.ptz().ok_or(Error::NotSupported {
        capability: CapabilityKind::Ptz,
    })
}

/// A camera error, logged without its details and kept short for the panel.
fn failed(e: &Error) -> Failure {
    warn_failed("measurement could not reach the camera", e, "pan-measure");
    Failure::Camera(e.to_string())
}

/// The decoded live picture of the measured camera, when it has a tile.
struct Live(Option<Arc<TileHandle>>);

impl Frames for Live {
    fn grab(&self) -> BoxFuture<'_, Option<Thumb>> {
        Box::pin(async move {
            let jpeg = self.0.as_ref()?.frame_jpeg().await.ok()?;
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
