//! The measurement tasks and how each one ends, apart from the runtime so fakes can drive them.
//!
//! A task owns its camera from the start until the stop after the way back. Cancel and removal
//! only ask it to come back: the task itself stops the camera and returns it, and nothing cuts
//! that short except a takeover or the app closing. Those two end the task, then send a stop of
//! their own (and, when closing, the home preset) that the caller waits for, so the next command
//! for the camera goes out after the stop.

use std::sync::{Arc, Mutex, MutexGuard};

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{BoxFuture, Device, Ptz};
use camdeck_sitemap::model::PanRange;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use super::super::ptz_fallback::warn_failed;
use crate::pan_measure::{Failure, Frames, Phase, Request, measure};
use crate::state::pan_measure::Ending;

/// A camera on its way to being connected.
pub(super) type Connecting = BoxFuture<'static, Result<Arc<dyn Device>, Error>>;

/// One measurement to run.
pub(super) struct Job {
    /// The measurement's number, as the state gave it.
    pub seq: u64,
    /// The camera measured.
    pub device: DeviceId,
    /// What to measure with.
    pub request: Request,
    /// The camera, once it answers.
    pub connect: Connecting,
}

/// One measurement task still holding its camera.
struct Session {
    seq: u64,
    device: DeviceId,
    home: Option<PresetId>,
    token: CancellationToken,
    task: AbortHandle,
}

/// The measurement tasks still holding a camera: the running one, and any still bringing its
/// camera back after the camera was removed.
#[derive(Clone, Default)]
pub(super) struct Runner(Arc<Mutex<Vec<Session>>>);

impl Runner {
    fn sessions(&self) -> MutexGuard<'_, Vec<Session>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `job` on `handle`. `progress` hears each phase and `done` the result, once the camera
    /// is stopped and back; a task ended by [`Runner::cancel`] with a takeover or a quit never
    /// calls `done`.
    pub(super) fn start<F, P, D>(&self, handle: &Handle, job: Job, frames: F, progress: P, done: D)
    where
        F: Frames + 'static,
        P: Fn(Phase) + Send + Sync + 'static,
        D: FnOnce(Result<PanRange, Failure>) + Send + 'static,
    {
        let Job {
            seq,
            device,
            request,
            connect,
        } = job;
        let token = CancellationToken::new();
        let cancel = token.clone();
        let home = request.home.clone();
        let me = self.clone();
        // Held across the spawn, so the task cannot forget itself before it is listed.
        let mut sessions = self.sessions();
        let task = handle.spawn(async move {
            let result = measure_on(connect, &frames, &request, &cancel, &progress).await;
            me.sessions().retain(|s| s.seq != seq);
            done(result);
        });
        sessions.push(Session {
            seq,
            device,
            home,
            token,
            task: task.abort_handle(),
        });
    }

    /// Cuts measurement `seq` short the way `ending` says. Returns the stop the caller waits for
    /// before anything else moves the camera, when the ending needs one; `connect` reaches a
    /// camera for it. A quit ends every task still holding a camera, whatever `seq`.
    pub(super) fn cancel(
        &self,
        seq: u64,
        ending: Ending,
        connect: &dyn Fn(&DeviceId) -> Connecting,
    ) -> Option<BoxFuture<'static, ()>> {
        let mut sessions = self.sessions();
        match ending {
            Ending::Return | Ending::Removed => {
                // The task stops the camera and brings it back; a second cancel changes nothing.
                if let Some(s) = sessions.iter().find(|s| s.seq == seq) {
                    s.token.cancel();
                }
                None
            }
            Ending::TakeOver => {
                let at = sessions.iter().position(|s| s.seq == seq)?;
                let s = sessions.remove(at);
                drop(sessions);
                s.task.abort();
                Some(Box::pin(park(connect(&s.device), None)))
            }
            Ending::Quit => {
                let ended: Vec<Session> = sessions.drain(..).collect();
                drop(sessions);
                if ended.is_empty() {
                    return None;
                }
                let parks: Vec<_> = ended
                    .into_iter()
                    .map(|s| {
                        s.task.abort();
                        park(connect(&s.device), s.home)
                    })
                    .collect();
                Some(Box::pin(async move {
                    for p in parks {
                        p.await;
                    }
                }))
            }
        }
    }
}

/// Connects, then measures. A cancel before the camera answers ends it without a command.
async fn measure_on(
    connect: Connecting,
    frames: &dyn Frames,
    request: &Request,
    cancel: &CancellationToken,
    progress: &(dyn Fn(Phase) + Send + Sync),
) -> Result<PanRange, Failure> {
    let device = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(Failure::Cancelled),
        d = connect => d.map_err(|e| failed(&e))?,
    };
    let ptz = ptz_of(device.as_ref()).map_err(|e| failed(&e))?;
    measure(ptz, frames, request, cancel, progress).await
}

/// Stops the camera, then recalls `home` when there is one. Errors are logged, never raised.
async fn park(connect: Connecting, home: Option<PresetId>) {
    let work = async {
        let d = connect.await?;
        let ptz = ptz_of(d.as_ref())?;
        ptz.stop().await?;
        if let Some(home) = home {
            ptz.goto_preset(&home).await?;
        }
        Ok::<(), Error>(())
    };
    if let Err(e) = work.await {
        warn_failed("measurement stop failed", &e, "pan-measure");
    }
}

/// The PTZ side of `d`.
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
