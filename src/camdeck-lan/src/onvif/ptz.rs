//! ONVIF PTZ: continuous move, stop, presets, and a per-device command queue.

use std::sync::Arc;
use std::time::Duration;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::PresetId;
use camdeck_core::traits::{BoxFuture, Preset, PtzPosition, PtzVelocity};
use tokio::sync::{mpsc, oneshot};
use url::Url;

use super::OnvifClient;
use super::device::is_fatal;
use super::parse::{PtzStatus, parse_presets, parse_set_preset, parse_status, parse_zoom_support};
use super::soap;

const NO_PTZ: Error = Error::NotSupported {
    capability: CapabilityKind::Ptz,
};

/// An "operation not supported" fault from the PTZ service means no PTZ.
fn ptz_error(e: Error) -> Error {
    match e {
        Error::NotSupported { .. } => NO_PTZ,
        e => e,
    }
}

impl OnvifClient {
    async fn ptz_endpoint(&self) -> Result<Url, Error> {
        self.services().await?.ptz.clone().ok_or(NO_PTZ)
    }

    async fn ptz_call(&self, body: &str) -> Result<Vec<u8>, Error> {
        let url = self.ptz_endpoint().await?;
        self.call(&url, body).await.map_err(ptz_error)
    }

    /// Whether the PTZ node advertises a continuous zoom space. Read once with
    /// `GetNodes` and cached; a device that rejects `GetNodes` is treated as having no
    /// zoom. Timeouts, offline and auth errors are not cached, so the next command asks
    /// again.
    pub async fn ptz_zoom_supported(&self) -> bool {
        let read = self
            .ptz_zoom
            .get_or_try_init(|| async {
                match self.ptz_call(&soap::get_nodes()).await {
                    Ok(bytes) => Ok(parse_zoom_support(&bytes)),
                    Err(e) if is_fatal(&e) => Err(e),
                    Err(_) => Ok(false),
                }
            })
            .await;
        read.is_ok_and(|zoom| *zoom)
    }

    /// Velocities are clamped to [-1, 1]; `timeout` is the device-side safety stop.
    /// The zoom velocity is sent only when the node has a zoom space or zoom is asked
    /// for: fixed-lens cameras such as the EZVIZ H8c fault on a `Zoom` element.
    pub async fn continuous_move(
        &self,
        profile: &str,
        v: PtzVelocity,
        timeout: Duration,
    ) -> Result<(), Error> {
        let v = PtzVelocity::clamped(v.pan, v.tilt, v.zoom);
        let zoom = (v.zoom != 0.0 || self.ptz_zoom_supported().await).then_some(v.zoom);
        let body = soap::continuous_move(profile, v.pan, v.tilt, zoom, timeout);
        self.ptz_call(&body).await.map(drop)
    }

    /// Stops pan/tilt, and zoom when the node has a zoom space.
    pub async fn stop(&self, profile: &str) -> Result<(), Error> {
        let zoom = self.ptz_zoom_supported().await;
        self.ptz_call(&soap::stop(profile, zoom)).await.map(drop)
    }

    pub async fn get_presets(&self, profile: &str) -> Result<Vec<Preset>, Error> {
        let bytes = self.ptz_call(&soap::get_presets(profile)).await?;
        Ok(parse_presets(&bytes)
            .into_iter()
            .map(|p| Preset {
                id: p.id,
                name: p.name,
                position: p.position,
            })
            .collect())
    }

    /// One `GetStatus` call, without the session cache. A body without a position is a
    /// protocol error.
    pub async fn get_status(&self, profile: &str) -> Result<PtzStatus, Error> {
        let bytes = self.ptz_call(&soap::get_status(profile)).await?;
        parse_status(&bytes)
            .ok_or_else(|| Error::Protocol("GetStatusResponse has no position".into()))
    }

    /// The current PTZ position. The first call probes `GetStatus` once: a numeric
    /// position that is not a constant 0,0 marks the node as usable, anything else
    /// (fault, empty body, constant 0,0) caches "no position" for the session so an
    /// unsupported camera is never asked again and answers `NotSupported`. Timeouts,
    /// offline and auth errors are not cached.
    pub async fn ptz_position(&self, profile: &str) -> Result<PtzPosition, Error> {
        let mut probed = None;
        let usable = self
            .ptz_position
            .get_or_try_init(|| async {
                match self.get_status(profile).await {
                    Ok(status) if !status.is_constant_zero() => {
                        probed = Some(status.position);
                        Ok(true)
                    }
                    Ok(_) => Ok(false),
                    Err(e) if is_fatal(&e) => Err(e),
                    Err(_) => Ok(false),
                }
            })
            .await?;
        if !*usable {
            return Err(NO_PTZ);
        }
        match probed {
            Some(position) => Ok(position),
            None => self.get_status(profile).await.map(|status| status.position),
        }
    }

    pub async fn goto_preset(&self, profile: &str, preset: &PresetId) -> Result<(), Error> {
        self.ptz_call(&soap::goto_preset(profile, preset))
            .await
            .map(drop)
    }

    pub async fn set_preset(&self, profile: &str, name: Option<&str>) -> Result<PresetId, Error> {
        let bytes = self.ptz_call(&soap::set_preset(profile, name)).await?;
        parse_set_preset(&bytes)
            .ok_or_else(|| Error::Protocol("SetPresetResponse missing PresetToken".into()))
    }

    pub async fn remove_preset(&self, profile: &str, preset: &PresetId) -> Result<(), Error> {
        self.ptz_call(&soap::remove_preset(profile, preset))
            .await
            .map(drop)
    }
}

/// Resolves the client and the PTZ profile token at the time a command runs.
pub type PtzTarget =
    Arc<dyn Fn() -> BoxFuture<'static, Result<(Arc<OnvifClient>, String), Error>> + Send + Sync>;

type Reply = oneshot::Sender<Result<(), Error>>;

enum Cmd {
    Move(PtzVelocity, Duration, Reply),
    Stop(Reply),
}

/// Serialises PTZ commands for one device. Commands that pile up while the device is
/// busy are collapsed: a stop supersedes every move queued before it, and only the
/// newest move is sent. Superseded commands complete with `Ok`.
#[derive(Debug)]
pub struct PtzQueue {
    tx: mpsc::UnboundedSender<Cmd>,
}

impl PtzQueue {
    /// Starts the worker on the current tokio runtime. It ends when the queue is dropped.
    pub fn spawn(target: PtzTarget) -> Result<Self, Error> {
        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| Error::Internal("PTZ queue needs a tokio runtime".into()))?;
        let (tx, rx) = mpsc::unbounded_channel();
        handle.spawn(worker(rx, target));
        Ok(Self { tx })
    }

    pub async fn continuous_move(&self, v: PtzVelocity, timeout: Duration) -> Result<(), Error> {
        self.send(|r| Cmd::Move(v, timeout, r)).await
    }

    pub async fn stop(&self) -> Result<(), Error> {
        self.send(Cmd::Stop).await
    }

    async fn send(&self, cmd: impl FnOnce(Reply) -> Cmd) -> Result<(), Error> {
        let gone = || Error::Internal("PTZ worker stopped".into());
        let (tx, rx) = oneshot::channel();
        self.tx.send(cmd(tx)).map_err(|_| gone())?;
        rx.await.map_err(|_| gone())?
    }
}

async fn worker(mut rx: mpsc::UnboundedReceiver<Cmd>, target: PtzTarget) {
    while let Some(first) = rx.recv().await {
        let mut batch = vec![first];
        while let Ok(c) = rx.try_recv() {
            batch.push(c);
        }
        let last_stop = batch.iter().rposition(|c| matches!(c, Cmd::Stop(_)));
        let last_move = batch.iter().rposition(|c| matches!(c, Cmd::Move(..)));
        let live_move = last_move.filter(|m| last_stop.is_none_or(|s| m > &s));

        let mut stops = Vec::new();
        let mut next_move = None;
        for (i, cmd) in batch.into_iter().enumerate() {
            match cmd {
                Cmd::Move(v, t, reply) if Some(i) == live_move => next_move = Some((v, t, reply)),
                Cmd::Move(.., reply) => {
                    let _ = reply.send(Ok(()));
                }
                Cmd::Stop(reply) => stops.push(reply),
            }
        }
        if !stops.is_empty() {
            let result = run(&target, |c, p| Box::pin(async move { c.stop(&p).await })).await;
            for reply in stops {
                let _ = reply.send(result.clone());
            }
        }
        if let Some((v, t, reply)) = next_move {
            let result = run(&target, move |c, p| {
                Box::pin(async move { c.continuous_move(&p, v, t).await })
            })
            .await;
            let _ = reply.send(result);
        }
    }
}

async fn run(
    target: &PtzTarget,
    op: impl FnOnce(Arc<OnvifClient>, String) -> BoxFuture<'static, Result<(), Error>>,
) -> Result<(), Error> {
    let (client, profile) = target().await?;
    op(client, profile).await
}
