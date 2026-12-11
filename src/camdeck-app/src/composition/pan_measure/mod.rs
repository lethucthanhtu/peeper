//! Runs the turning-range measurement (ADR-0074) on the app's runtime: one camera on one task.
//!
//! [`runner`] decides how each ending treats the camera; this module wires it to the tiles and
//! the state. When an ending needs a stop before anything else moves the camera (a takeover, the
//! app closing), the UI thread waits for it, so the new owner's command is sent only after the
//! stop. The runner bounds that stop (with a bare stop in its place when it runs over), so the
//! wait is short.

mod runner;
#[cfg(test)]
mod tests;

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use camdeck_core::error::Error;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::{BoxFuture, Device};
use camdeck_media::runner::{LiveHold, TileHandle};
use camdeck_pano::geom::Thumb;
use tokio::runtime::Handle;

use self::runner::{Connecting, Job, Runner};
use super::TileDevice;
use super::runtime::{Notifier, Runtime};
use crate::pan_measure::{Frames, Phase, Request};
use crate::state::pan_measure::{Ending, MeasureEffect, MeasureMsg};
use crate::state::scan::{PixelLayout, thumbnail};
use crate::state::{AppState, Msg};

/// Longest wait for the camera's connection before the measurement gives up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

fn runner() -> &'static Runner {
    static RUNNER: OnceLock<Runner> = OnceLock::new();
    RUNNER.get_or_init(Runner::default)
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
    let job = Job {
        seq,
        connect: Box::pin(connect(rt.tiles.ptz_device(&device))),
        device: device.clone(),
        request,
    };
    let frames = Live::new(rt.tiles.handles.get(&device).cloned());
    let progress = {
        let n = n.clone();
        move |phase: Phase| n.send(Msg::PanMeasure(MeasureMsg::Progress { seq, phase }))
    };
    let done = move |result| n.send(Msg::PanMeasure(MeasureMsg::Done { seq, result }));
    runner().start(&rt.handle, job, frames, progress, done);
}

fn cancel(rt: &Runtime, seq: u64, ending: Ending) {
    let reach = |id: &DeviceId| -> Connecting { Box::pin(connect(rt.tiles.ptz_device(id))) };
    let Some(stop) = runner().cancel(seq, ending, &reach) else {
        return;
    };
    wait(&rt.handle, stop, ending);
}

/// How much longer than the runner's own deadline the UI waits. The runner's clock starts only
/// when the runtime first polls the stop, which can be later than the UI starts waiting; giving up
/// first would let the next owner's command out before the bare stop.
const GUARD_MARGIN: Duration = Duration::from_millis(500);

/// Runs the stop `work` of `ending` on `handle` and blocks the UI thread until it ends. The
/// runner bounds `work` itself; the UI gives up only past that bound plus [`GUARD_MARGIN`], as a
/// guard against a stalled runtime.
fn wait(handle: &Handle, work: BoxFuture<'static, ()>, ending: Ending) {
    let longest = runner::longest_wait(ending) + GUARD_MARGIN;
    let (tx, rx) = std::sync::mpsc::channel();
    handle.spawn(async move {
        work.await;
        let _ = tx.send(());
    });
    if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(longest) {
        // The runner should have ended the stop before this; the next owner's command may now go
        // out before the stop (ADR-0074).
        super::ptz_fallback::warn_failed(
            "measurement stop outlasted the UI wait",
            &Error::Timeout,
            "pan-measure",
        );
    }
}

/// The device behind `dev`; a camera that does not answer in time fails it.
async fn connect(dev: Option<Arc<TileDevice>>) -> Result<Arc<dyn Device>, Error> {
    let dev = dev.ok_or(Error::Offline { device: None })?;
    tokio::time::timeout(CONNECT_TIMEOUT, dev.get())
        .await
        .unwrap_or(Err(Error::Timeout))
}

/// The decoded live picture of the measured camera, when it has a tile. While it lives (the whole
/// run) the tile stays awake: the Map hides every tile, and a hidden tile soon closes its stream,
/// which would leave a camera without a position blind (ADR-0074).
struct Live {
    tile: Option<Arc<TileHandle>>,
    _awake: Option<LiveHold>,
}

impl Live {
    fn new(tile: Option<Arc<TileHandle>>) -> Self {
        let _awake = tile.as_ref().map(TileHandle::hold_live);
        Self { tile, _awake }
    }
}

impl Frames for Live {
    fn grab(&self) -> BoxFuture<'_, Option<Thumb>> {
        Box::pin(async move {
            let jpeg = self.tile.as_ref()?.frame_jpeg().await.ok()?;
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
