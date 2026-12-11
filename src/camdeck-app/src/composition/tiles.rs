//! The running tiles: their devices, openers and what the UI sees of them.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use camdeck_core::caps::{Capabilities, CapabilityKind, StreamId};
use camdeck_core::error::Error;
use camdeck_core::frame::{DecodedFrame, FrameSlot, TileSize};
use camdeck_core::ids::{DeviceId, SessionId};
use camdeck_core::secret::{AuthSecret, RtspAuth, SecretString};
use camdeck_core::source::SourceDescriptor;
use camdeck_core::sync::lock;
use camdeck_core::traits::{
    BoxFuture, Device, Image, PlaybackSource, Provider, Snapshot, SourceOpener, StreamSession,
};
use camdeck_lan::device::LanDevice;
use camdeck_media::path::TileView;
use camdeck_media::recorder::RecordState;
use camdeck_media::runner::TileHandle;
use camdeck_media::session::{Hint, StateKind};
use tokio::sync::watch;

use super::preset_names::NameSource;
use super::ptz_fallback::PtzFallback;
use super::ptz_routing::{
    PtzPins, match_cloud_preset_names_by_serial, match_cloud_tap_to_point_by_serial, pin_ptz,
};
use super::runtime::Notifier;
use super::tile_follow::{Current, Follow};
use super::{CloudDevices, PtzRoute, match_cloud_playback_by_serial, ptz_route};
use crate::state::{Msg, PtzCmd, RecordEvent};
use crate::ui::TileSource;
use crate::ui::audio::TileAudio;
use crate::ui::bridges::{CloudDeviceView, CloudSnapshot, LanCamera};

/// Where the PTZ of LAN tile `dev` goes now: the cloud device that stands in for a LAN
/// camera without working ONVIF PTZ (none found, the probe could not tell, or the camera
/// rejected a PTZ command this session), else the tile's own device.
pub(super) fn ptz_device_of(
    lan: &LanDevice,
    dev: &Arc<TileDevice>,
    cloud: &CloudDevices,
) -> Arc<TileDevice> {
    let route = ptz_route(
        &lan.capabilities(),
        lan.ptz_probe_failed() || lan.ptz_runtime_failed(),
        lan.info().serial.as_deref(),
        &cloud.candidates(),
    );
    match route {
        PtzRoute::Cloud(id) => cloud
            .find(&id)
            .map_or_else(|| dev.clone(), TileDevice::ready),
        PtzRoute::Lan => dev.clone(),
    }
}

/// Where the presets of LAN tile `dev` are read from and sent to: the PTZ device, unless
/// that is a cloud twin without presets (the real EZVIZ cloud API has none) while the camera
/// has its own, whose ids only the camera knows.
pub(super) fn preset_device_of(
    lan: &LanDevice,
    dev: &Arc<TileDevice>,
    cloud: &CloudDevices,
) -> Arc<TileDevice> {
    let ptz = ptz_device_of(lan, dev, cloud);
    let twin_has = ptz
        .cached()
        .and_then(|d| d.capabilities().ptz)
        .is_some_and(|p| p.presets);
    let own_has = lan.capabilities().ptz.is_some_and(|p| p.presets);
    if !Arc::ptr_eq(&ptz, dev) && !twin_has && own_has {
        dev.clone()
    } else {
        ptz
    }
}

/// Where LAN tile `dev` borrows blank preset names from: the serial-matched cloud twin that
/// lists preset names, but only while the presets come from the camera itself. Presets read
/// from the twin already carry its names.
pub(super) fn preset_names_of(
    lan: &LanDevice,
    dev: &Arc<TileDevice>,
    cloud: &CloudDevices,
) -> Option<NameSource> {
    if !Arc::ptr_eq(&preset_device_of(lan, dev, cloud), dev) {
        return None;
    }
    let serial = lan.info().serial?;
    let id = match_cloud_preset_names_by_serial(&serial, &cloud.candidates())?;
    Some(NameSource {
        twin: cloud.find(&id)?,
        cache: cloud.preset_names(),
    })
}

/// Where tap-to-point PTZ of a LAN tile goes: the tile's own device if it advertises
/// `tap_to_point`, else a serial-matched cloud twin that advertises `tap_to_point`.
pub(super) fn point_device_of(
    lan: &LanDevice,
    dev: &Arc<TileDevice>,
    cloud: &CloudDevices,
) -> Option<Arc<TileDevice>> {
    if lan.capabilities().ptz.is_some_and(|p| p.tap_to_point) {
        return Some(dev.clone());
    }
    let serial = lan.info().serial?;
    let id = match_cloud_tap_to_point_by_serial(&serial, &cloud.candidates())?;
    cloud.find(&id).map(TileDevice::ready)
}

fn not_live() -> Error {
    Error::NotSupported {
        capability: CapabilityKind::Live,
    }
}

pub(super) fn not_playback() -> Error {
    Error::NotSupported {
        capability: CapabilityKind::Playback,
    }
}

pub(super) struct PlaybackOpener {
    pub(super) dev: Arc<TileDevice>,
    pub(super) from: SystemTime,
    pub(super) to: SystemTime,
    pub(super) source: PlaybackSource,
}

impl SourceOpener for PlaybackOpener {
    fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(async move {
            let dev = self.dev.get().await?;
            match dev.playback() {
                Some(pb) => pb.open(self.from, self.to, self.source).await,
                None => Err(not_playback()),
            }
        })
    }

    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(dev) = self.dev.cached()
                && let Some(pb) = dev.playback()
                && pb.close(session).await.is_err()
            {
                tracing::debug!("closing a playback session failed");
            }
        })
    }
}

struct DeviceOpener {
    device: Arc<dyn Device>,
    stream: StreamId,
}

impl SourceOpener for DeviceOpener {
    fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(async move {
            match self.device.live() {
                Some(live) => live.open(self.stream.clone()).await,
                None => Err(not_live()),
            }
        })
    }

    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(live) = self.device.live()
                && live.close(session).await.is_err()
            {
                tracing::debug!("closing a stream session failed");
            }
        })
    }
}

/// Opens `stream` of `device` for a tile runner.
pub fn opener_for(device: Arc<dyn Device>, stream: StreamId) -> Arc<dyn SourceOpener> {
    Arc::new(DeviceOpener { device, stream })
}

/// A tile's device: known up front (LAN) or looked up from its provider on first use
/// (bridge devices only exist once the bridge lists them).
pub struct TileDevice {
    id: DeviceId,
    provider: Option<Arc<dyn Provider>>,
    cell: Mutex<Option<Arc<dyn Device>>>,
}

impl TileDevice {
    pub fn ready(device: Arc<dyn Device>) -> Arc<Self> {
        Arc::new(TileDevice {
            id: device.id().clone(),
            provider: None,
            cell: Mutex::new(Some(device)),
        })
    }

    pub fn lazy(id: DeviceId, provider: Arc<dyn Provider>) -> Arc<Self> {
        Arc::new(TileDevice {
            id,
            provider: Some(provider),
            cell: Mutex::new(None),
        })
    }

    pub fn cached(&self) -> Option<Arc<dyn Device>> {
        lock(&self.cell).clone()
    }

    pub async fn get(&self) -> Result<Arc<dyn Device>, Error> {
        if let Some(d) = self.cached() {
            return Ok(d);
        }
        let offline = || Error::Offline {
            device: Some(self.id.clone()),
        };
        let provider = self.provider.as_ref().ok_or_else(offline)?;
        let dev = provider
            .devices()
            .await?
            .into_iter()
            .find(|d| d.id() == &self.id)
            .ok_or_else(offline)?;
        *lock(&self.cell) = Some(dev.clone());
        Ok(dev)
    }

    /// Whether the provider lists the camera as online right now. The cached device keeps the
    /// status it had when it was first looked up, so this asks the provider again. `None` for a
    /// device without a provider (LAN) and for one the provider does not list or cannot reach.
    pub async fn online(&self) -> Option<bool> {
        let provider = self.provider.as_ref()?;
        let listed = provider.devices().await.ok()?;
        listed
            .iter()
            .find(|d| d.id() == &self.id)
            .map(|d| d.info().online)
    }
}

struct LazyOpener {
    dev: Arc<TileDevice>,
    stream: StreamId,
}

impl SourceOpener for LazyOpener {
    fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(async move {
            let dev = self.dev.get().await?;
            match dev.live() {
                Some(live) => live.open(self.stream.clone()).await,
                None => Err(not_live()),
            }
        })
    }

    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(dev) = self.dev.cached()
                && let Some(live) = dev.live()
                && live.close(session).await.is_err()
            {
                tracing::debug!("closing a stream session failed");
            }
        })
    }

    fn device_online(&self) -> BoxFuture<'_, Option<bool>> {
        Box::pin(self.dev.online())
    }
}

/// Uses a secret the user typed for this session only instead of the stored one.
struct EphemeralOpener {
    inner: Arc<dyn SourceOpener>,
    secret: SecretString,
}

impl SourceOpener for EphemeralOpener {
    fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(async move {
            let mut s = self.inner.open().await?;
            if let SourceDescriptor::Rtsp { auth, .. } = &mut s.source {
                let secret = AuthSecret::Ephemeral(self.secret.clone());
                match auth {
                    Some(a) => a.secret = secret,
                    None => {
                        *auth = Some(RtspAuth {
                            username: None,
                            secret,
                        })
                    }
                }
            }
            Ok(s)
        })
    }

    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()> {
        self.inner.close(session)
    }

    fn device_online(&self) -> BoxFuture<'_, Option<bool>> {
        self.inner.device_online()
    }
}

/// The device snapshot, when the device has one.
pub(super) struct DeviceSnapshot(pub(super) Arc<TileDevice>);

impl Snapshot for DeviceSnapshot {
    fn snapshot(&self, max_width: Option<u32>) -> BoxFuture<'_, Result<Image, Error>> {
        Box::pin(async move {
            let dev = self.0.get().await?;
            match dev.snapshot() {
                Some(s) => s.snapshot(max_width).await,
                None => Err(Error::NotSupported {
                    capability: CapabilityKind::Snapshot,
                }),
            }
        })
    }
}

/// Active recorded-video playback runner.
pub(super) struct PlaybackTile {
    pub(super) device: DeviceId,
    pub(super) handle: Arc<TileHandle>,
    pub(super) slot: Arc<FrameSlot>,
}

/// What the UI sees of every running tile.
#[derive(Default)]
pub struct Tiles {
    /// `Arc` so a snapshot can run on the runtime while the UI keeps the handle.
    pub handles: HashMap<DeviceId, Arc<TileHandle>>,
    /// Hears when the handle of the one camera it follows changes (ADR-0074).
    follow: Follow,
    pub slots: HashMap<DeviceId, Arc<FrameSlot>>,
    pub(super) watches: HashMap<DeviceId, watch::Receiver<TileView>>,
    pub(super) devices: HashMap<DeviceId, Arc<TileDevice>>,
    /// LAN devices of running tiles, for their PTZ probe state.
    pub(super) lan: HashMap<DeviceId, Arc<LanDevice>>,
    /// Devices of the running bridges: the PTZ fallback of LAN tiles and the bridges dialog.
    pub(super) cloud: CloudDevices,
    /// The PTZ device a moving tile uses, kept until its stop (see [`pin_ptz`]).
    ptz_pinned: PtzPins<DeviceId, Arc<TileDevice>>,
    /// Serials of LAN tiles that ran before, so a stopped tile still hides its cloud twin.
    lan_serials: HashMap<DeviceId, String>,
    pub(super) ephemeral: HashMap<DeviceId, SecretString>,
    /// Tiles that cannot start because FFmpeg is missing; reported once.
    ffmpeg_missing: HashSet<DeviceId>,
    ffmpeg_unreported: HashSet<DeviceId>,
    pub(super) playback: Option<PlaybackTile>,
    /// Backchannel probe results of LAN tiles (ADR-0017).
    pub(super) talk_probes: super::talk::TalkProbes,
    /// Talk sessions alive now; keeps the probe away from a talking camera.
    pub(super) talk_live: super::talk::TalkLive,
    /// The running talk task, at most one.
    pub(super) talk: Option<(DeviceId, tokio::task::AbortHandle)>,
    pub(super) playback_ffmpeg_missing: bool,
    /// The clip export running on the playback tile, at most one.
    pub(super) clip: Option<super::clip::ClipRun>,
    /// Tiles whose recording outcome is not reported yet; kept past the tile's stop.
    recorders: Vec<(DeviceId, Arc<TileHandle>)>,
    /// Display names of the started bridges (manifest `display_name`), by bridge id.
    pub(super) bridge_names: HashMap<String, String>,
    /// The last [`crate::names::NameBook`] sent and when it was built.
    names: (crate::names::NameBook, Option<Instant>),
    /// When each device's card state was last re-read for the playback view.
    pub(super) card_refreshes: super::maintenance::CardRefreshes,
}

/// The view of a tile that cannot play because FFmpeg is missing.
pub fn ffmpeg_missing_view() -> TileView {
    TileView {
        state: StateKind::Closed,
        path: None,
        decoder: None,
        hint: Some(Hint::FfmpegMissing),
        stream: StreamId::Main,
        retry: None,
    }
}

impl Tiles {
    /// The cloud device whose serial matches the LAN camera `id` and that lists playback.
    fn matched_cloud_playback(&self, id: &DeviceId) -> Option<Arc<dyn Device>> {
        self.serial(id)
            .and_then(|serial| {
                match_cloud_playback_by_serial(&serial, &self.cloud.playback_candidates())
            })
            .and_then(|cloud_id| self.cloud.find(&cloud_id))
    }

    /// What every running device reports about itself, for the display names.
    pub fn name_book(&self) -> crate::names::NameBook {
        use crate::names::VendorInfo;
        let mut book = crate::names::NameBook::default();
        for (id, serial) in &self.lan_serials {
            let info = VendorInfo {
                serial: Some(serial.clone()),
                ..VendorInfo::default()
            };
            book.insert(id.clone(), info);
        }
        let devices = self.lan.values().map(|d| (d.id().clone(), d.info()));
        let cloud = self
            .cloud
            .all()
            .into_iter()
            .map(|(_, d)| (d.id().clone(), d.info()));
        for (id, info) in devices.chain(cloud) {
            let serial = info.serial.or_else(|| self.lan_serials.get(&id).cloned());
            let info = VendorInfo {
                name: Some(info.name),
                model: info.model,
                serial,
            };
            book.insert(id, info);
        }
        book
    }

    /// The name book, at most once a second and only when it changed.
    pub fn drain_names(&mut self) -> Option<Msg> {
        let now = Instant::now();
        if self
            .names
            .1
            .is_some_and(|at| now.duration_since(at) < Duration::from_secs(1))
        {
            return None;
        }
        self.names.1 = Some(now);
        let book = self.name_book();
        if book == self.names.0 {
            return None;
        }
        self.names.0 = book.clone();
        Some(Msg::NamesUpdated(book))
    }

    /// Every tile view that changed since the last call.
    pub fn drain_updates(&mut self) -> Vec<Msg> {
        let mut out = Vec::new();
        self.watches.retain(|id, rx| match rx.has_changed() {
            Ok(true) => {
                out.push(Msg::TileUpdate(id.clone(), rx.borrow_and_update().clone()));
                true
            }
            Ok(false) => true,
            // The runner ended: report its last view once, then forget the receiver.
            Err(_) => {
                out.push(Msg::TileUpdate(id.clone(), rx.borrow().clone()));
                false
            }
        });
        for id in self.ffmpeg_unreported.drain() {
            out.push(Msg::TileUpdate(id, ffmpeg_missing_view()));
        }
        self.recorders.retain(|(id, h)| {
            let event = match h.recording() {
                Some((_, RecordState::Recording)) => return true,
                Some((_, RecordState::Done(path))) => RecordEvent::Saved(path),
                Some((_, RecordState::Failed(e))) => RecordEvent::Failed(e),
                // Replaced or already reported: only clear the tile's indicator.
                None => RecordEvent::Saved(None),
            };
            out.push(Msg::Recording(id.clone(), event));
            false
        });
        if let Some(run) = &mut self.clip {
            out.extend(run.poll(Instant::now()));
            if run.finished() {
                self.clip = None;
            }
        }
        out
    }

    /// Reports `h`'s recording outcome from [`Self::drain_updates`] once it ends.
    pub(super) fn watch_recording(&mut self, id: DeviceId, h: Arc<TileHandle>) {
        if !self.recorders.iter().any(|(i, _)| *i == id) {
            self.recorders.push((id, h));
        }
    }

    /// Stops every recording and waits up to `timeout` in total for the files to close.
    pub fn finish_recordings(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let recorders = std::mem::take(&mut self.recorders);
        for (_, h) in &recorders {
            h.stop_recording();
        }
        for (_, h) in &recorders {
            if !h.finish_recording(deadline.saturating_duration_since(Instant::now())) {
                tracing::warn!("recording did not close in time");
            }
        }
    }

    /// Adds the tile of `id` (a restart makes a new handle) and tells the one that follows it.
    pub(super) fn insert_handle(&mut self, id: DeviceId, handle: TileHandle) {
        let handle = Arc::new(handle);
        self.follow.publish(&id, Some(handle.clone()));
        self.handles.insert(id, handle);
    }

    /// The tile of `id`, kept right across a stop and a restart, for work on the runtime. Replaces
    /// the camera followed before.
    pub(super) fn follow(&mut self, id: &DeviceId) -> Current {
        self.follow.start(id, self.handles.get(id).cloned())
    }

    pub fn stop(&mut self, id: &DeviceId) {
        if let Some(h) = self.handles.remove(id) {
            // The outcome is still reported: `recorders` keeps the handle.
            h.stop_recording();
            h.close();
        }
        self.follow.publish(id, None);
        self.slots.remove(id);
        self.watches.remove(id);
        self.devices.remove(id);
        if let Some(lan) = self.lan.remove(id)
            && let Some(serial) = lan.info().serial
        {
            self.lan_serials.insert(id.clone(), serial);
        }
        self.ptz_pinned.remove(id);
        self.ephemeral.remove(id);
        self.ffmpeg_missing.remove(id);
        self.ffmpeg_unreported.remove(id);
        self.stop_talk(id);
    }

    /// Aborts the talk of `id`, if it is the one running.
    pub(super) fn stop_talk(&mut self, id: &DeviceId) {
        if let Some((_, h)) = self.talk.take_if(|(on, _)| on == id) {
            h.abort();
        }
    }

    pub fn stop_playback(&mut self) {
        // The export plays on the playback tile; it cannot outlive it.
        if let Some(mut run) = self.clip.take() {
            run.cancel();
        }
        if let Some(pb) = self.playback.take() {
            pb.handle.close();
        }
        self.playback_ffmpeg_missing = false;
    }

    pub fn ids(&self) -> Vec<DeviceId> {
        self.handles.keys().cloned().collect()
    }

    pub(super) fn mark_ffmpeg_missing(&mut self, id: DeviceId) {
        self.ffmpeg_missing.insert(id.clone());
        self.ffmpeg_unreported.insert(id);
    }

    /// The LAN tiles whose PTZ goes to a cloud device now.
    pub(super) fn cloud_ptz_tiles(&self) -> Vec<DeviceId> {
        self.lan
            .keys()
            .filter(|id| self.ptz_via_cloud(id))
            .cloned()
            .collect()
    }

    /// The device a PTZ command of tile `id` goes to, pinned for the length of a move.
    /// A move pinned to the camera itself follows the route to the cloud twin once the
    /// camera rejected a PTZ command: the twin got the retried move, so later moves and
    /// the stop must go there too.
    pub(super) fn ptz_target(&mut self, id: &DeviceId, cmd: &PtzCmd) -> Option<Arc<TileDevice>> {
        if matches!(cmd, PtzCmd::Point { .. }) {
            return self.point_device(id);
        }
        if matches!(
            cmd,
            PtzCmd::Goto(_)
                | PtzCmd::SavePreset(_)
                | PtzCmd::RenamePreset { .. }
                | PtzCmd::DeletePreset(_)
        ) {
            return self.preset_device(id);
        }
        let fresh = self.ptz_device(id);
        let rejected = self.lan.get(id).is_some_and(|l| l.ptz_runtime_failed());
        if let (true, Some(own), Some(fresh), Some((pinned, _))) = (
            rejected,
            self.devices.get(id),
            fresh.as_ref(),
            self.ptz_pinned.get_mut(id),
        ) && Arc::ptr_eq(pinned, own)
        {
            *pinned = fresh.clone();
        }
        pin_ptz(&mut self.ptz_pinned, id, cmd, fresh, Instant::now())
    }

    /// The cloud fallback of a PTZ command that goes to LAN tile `id`'s own camera.
    pub(super) fn ptz_fallback(
        &self,
        id: &DeviceId,
        target: &Arc<TileDevice>,
        n: Notifier,
    ) -> Option<PtzFallback> {
        let tile = self.devices.get(id)?;
        if !Arc::ptr_eq(tile, target) {
            return None;
        }
        Some(PtzFallback {
            id: id.clone(),
            lan: self.lan.get(id)?.clone(),
            tile: tile.clone(),
            cloud: self.cloud.clone(),
            n,
        })
    }

    pub(super) fn ptz_device(&self, id: &DeviceId) -> Option<Arc<TileDevice>> {
        let dev = self.devices.get(id)?;
        Some(match self.lan.get(id) {
            Some(lan) => ptz_device_of(lan, dev, &self.cloud),
            None => dev.clone(),
        })
    }

    /// The device tile `id`'s presets are read from and sent to.
    pub(super) fn preset_device(&self, id: &DeviceId) -> Option<Arc<TileDevice>> {
        let dev = self.devices.get(id)?;
        Some(match self.lan.get(id) {
            Some(lan) => preset_device_of(lan, dev, &self.cloud),
            None => dev.clone(),
        })
    }

    /// The cloud twin tile `id` borrows blank preset names from, if any.
    pub(super) fn preset_names(&self, id: &DeviceId) -> Option<NameSource> {
        preset_names_of(self.lan.get(id)?, self.devices.get(id)?, &self.cloud)
    }

    /// The device tile `id`'s tap-to-point PTZ goes to, if supported directly or via a cloud twin.
    pub(super) fn point_device(&self, id: &DeviceId) -> Option<Arc<TileDevice>> {
        let dev = self.devices.get(id)?;
        match self.lan.get(id) {
            Some(lan) => point_device_of(lan, dev, &self.cloud),
            None => dev
                .cached()
                .and_then(|d| d.capabilities().ptz)
                .is_some_and(|p| p.tap_to_point)
                .then(|| dev.clone()),
        }
    }

    /// The opener for `stream` of tile `id`, with its ephemeral secret if one was entered.
    pub(super) fn opener(&self, id: &DeviceId, stream: StreamId) -> Option<Arc<dyn SourceOpener>> {
        let dev = self.devices.get(id)?.clone();
        let base: Arc<dyn SourceOpener> = match dev.cached() {
            Some(d) if dev.provider.is_none() => opener_for(d, stream),
            _ => Arc::new(LazyOpener { dev, stream }),
        };
        Some(match self.ephemeral.get(id) {
            Some(secret) => Arc::new(EphemeralOpener {
                inner: base,
                secret: secret.clone(),
            }),
            None => base,
        })
    }
}

/// A live quality can be picked only when the camera lists a sub stream next to the main one.
fn offers_live_quality(caps: Option<&Capabilities>) -> bool {
    caps.and_then(|c| c.live.as_ref()).is_some_and(|l| {
        l.streams.iter().any(|s| s.id == StreamId::Sub)
            && l.streams.iter().any(|s| s.id == StreamId::Main)
    })
}

impl TileSource for Tiles {
    fn quick_controls(&self, id: &DeviceId) -> Vec<camdeck_core::caps::QuickControl> {
        self.controls_device(id)
            .map(|d| super::quick::offered(d.as_ref()))
            .unwrap_or_default()
    }

    fn camera_settings(&self, id: &DeviceId) -> crate::ui::audio::OfferedSettings {
        self.controls_device(id)
            .map(|d| super::quick::offered_settings(d.as_ref()))
            .unwrap_or_default()
    }

    fn detection_area(&self, id: &DeviceId) -> Option<crate::ui::detection_area::AreaOffer> {
        self.area_device(id).map(|(_, offer)| offer)
    }

    fn device_sheet(&self, id: &DeviceId) -> Option<crate::ui::device_sheet::DeviceSheetInfo> {
        self.sheet_info(id)
    }

    fn live_quality_offered(&self, id: &DeviceId) -> bool {
        offers_live_quality(self.capabilities(id).as_ref())
    }
    fn view(&self, id: &DeviceId) -> Option<TileView> {
        if self.ffmpeg_missing.contains(id) {
            return Some(ffmpeg_missing_view());
        }
        self.handles.get(id).map(|h| h.state().borrow().clone())
    }

    fn take_frame(&self, id: &DeviceId) -> Option<DecodedFrame> {
        self.slots.get(id)?.take()
    }

    fn set_visible(&self, id: &DeviceId, visible: bool) {
        if let Some(h) = self.handles.get(id) {
            h.set_visible(visible);
        }
    }

    fn set_target(&self, id: &DeviceId, size: TileSize) {
        if let Some(h) = self.handles.get(id) {
            h.set_target(size);
        }
    }

    fn set_zoom_crop(&self, id: &DeviceId, crop: camdeck_core::frame::CropRect, sharp: bool) {
        if let Some(h) = self.handles.get(id) {
            h.set_crop(crop, sharp);
        }
    }

    /// The PTZ part is the cloud device's when the cloud stands in for the camera's PTZ,
    /// with the camera's presets when the cloud has none.
    fn capabilities(&self, id: &DeviceId) -> Option<Capabilities> {
        let dev = self.devices.get(id)?;
        let mut caps = dev.cached()?.capabilities();
        let own_presets = caps.ptz.is_some_and(|p| p.presets);
        if let Some(ptz) = self.ptz_device(id).filter(|p| !Arc::ptr_eq(p, dev)) {
            caps.ptz = ptz.cached().and_then(|d| d.capabilities().ptz);
            let presets_own = self.preset_device(id).is_some_and(|p| Arc::ptr_eq(&p, dev));
            if let Some(p) = caps.ptz.as_mut().filter(|_| own_presets && presets_own) {
                p.presets = true;
            }
        }
        if self.point_device(id).is_some() {
            caps.ptz.get_or_insert_default().tap_to_point = true;
        }
        if lock(&self.talk_probes).get(id).copied().unwrap_or(false) {
            caps.audio.get_or_insert_default().talk = true;
        }
        let cloud_card = (!id.is_bridge())
            .then(|| self.matched_cloud_playback(id))
            .flatten()
            .and_then(|cloud| cloud.capabilities().playback)
            .and_then(|cloud| cloud.sd_card);
        if cloud_card.is_some() {
            let playback = caps.playback.get_or_insert_default();
            playback.sd_card = playback.sd_card.or(cloud_card);
        }
        Some(caps)
    }

    fn ptz_probe_failed(&self, id: &DeviceId) -> bool {
        self.lan.get(id).is_some_and(|d| d.ptz_probe_failed())
    }

    fn ptz_via_cloud(&self, id: &DeviceId) -> bool {
        self.ptz_device(id)
            .zip(self.devices.get(id))
            .is_some_and(|(p, d)| !Arc::ptr_eq(&p, d))
    }

    fn ptz_cloud_name(&self, id: &DeviceId) -> Option<String> {
        let ptz = self.ptz_device(id)?;
        if Arc::ptr_eq(&ptz, self.devices.get(id)?) {
            return None;
        }
        let (bridge, _) = ptz.id.bridge_parts()?;
        Some(
            self.bridge_names
                .get(bridge)
                .cloned()
                .unwrap_or_else(|| bridge.to_owned()),
        )
    }

    fn serial(&self, id: &DeviceId) -> Option<String> {
        match self.lan.get(id) {
            Some(lan) => lan
                .info()
                .serial
                .or_else(|| self.lan_serials.get(id).cloned()),
            None => self
                .lan_serials
                .get(id)
                .cloned()
                .or_else(|| self.cloud.find(id)?.info().serial),
        }
    }

    fn cloud(&self) -> CloudSnapshot {
        let devices = self
            .cloud
            .all()
            .into_iter()
            .map(|(bridge_id, d)| {
                let info = d.info();
                CloudDeviceView {
                    bridge_id,
                    id: d.id().clone(),
                    name: info.name,
                    model: info.model,
                    serial: info.serial,
                    online: info.online,
                    ptz: d.capabilities().ptz.is_some(),
                }
            })
            .collect();
        let lan = self
            .lan
            .values()
            .map(|d| {
                let info = d.info();
                LanCamera {
                    id: d.id().clone(),
                    name: info.name,
                    serial: info.serial,
                }
            })
            .collect();
        CloudSnapshot { devices, lan }
    }

    fn playback_view(&self) -> Option<TileView> {
        if self.playback_ffmpeg_missing {
            return Some(ffmpeg_missing_view());
        }
        self.playback
            .as_ref()
            .map(|pb| pb.handle.state().borrow().clone())
    }

    fn take_playback_frame(&self) -> Option<DecodedFrame> {
        self.playback.as_ref()?.slot.take()
    }

    fn set_playback_target(&self, size: TileSize) {
        if let Some(pb) = &self.playback {
            pb.handle.set_target(size);
        }
    }

    fn playback_via_cloud(&self, id: &DeviceId) -> bool {
        !id.is_bridge()
            && self
                .matched_cloud_playback(id)
                .is_some_and(|dev| cloud_plays_back(&dev.capabilities()))
    }

    /// Asks the device that plays back: the camera itself, or its matching cloud device.
    fn clip_export(&self, id: &DeviceId) -> bool {
        let own = || {
            self.devices
                .get(id)
                .and_then(|d| d.cached())
                .map(|d| d.capabilities())
        };
        if id.is_bridge() {
            let caps = self.cloud.find(id).map(|d| d.capabilities()).or_else(own);
            return caps.is_some_and(|c| crate::clip::export_allowed(&c, true));
        }
        if let Some(cloud) = self.matched_cloud_playback(id) {
            let caps = cloud.capabilities();
            return cloud_plays_back(&caps) && crate::clip::export_allowed(&caps, true);
        }
        own().is_some_and(|c| crate::clip::export_allowed(&c, false))
    }

    fn audio(&self, id: &DeviceId) -> TileAudio {
        let Some(tap) = self.handles.get(id).map(|h| h.audio()) else {
            return TileAudio::None;
        };
        if tap.codec().is_none() {
            TileAudio::None
        } else if tap.enabled() && tap.failed() {
            TileAudio::Failed
        } else {
            TileAudio::Ready
        }
    }

    /// Cheap per frame: atomics, and the player starts or stops only on a change.
    fn set_audio(&self, id: &DeviceId, on: bool, volume: f32) {
        if let Some(h) = self.handles.get(id) {
            let tap = h.audio();
            tap.set_volume(volume);
            if tap.enabled() != on {
                tap.set_enabled(on);
            }
        }
    }
}

/// Whether a cloud device has something to play: cloud recordings, or an SD card that is
/// not known to be absent.
fn cloud_plays_back(caps: &Capabilities) -> bool {
    caps.playback
        .is_some_and(|p| p.cloud || (p.sd && p.sd_card != Some(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps_with(streams: &[StreamId]) -> Capabilities {
        Capabilities {
            live: Some(camdeck_core::caps::LiveCaps {
                streams: streams
                    .iter()
                    .map(|id| camdeck_core::caps::StreamInfo {
                        id: id.clone(),
                        codec: None,
                        width: None,
                        height: None,
                    })
                    .collect(),
            }),
            ..Capabilities::default()
        }
    }

    #[test]
    fn live_quality_is_offered_only_with_a_main_and_a_sub_stream() {
        assert!(offers_live_quality(Some(&caps_with(&[
            StreamId::Main,
            StreamId::Sub
        ]))));
        assert!(!offers_live_quality(Some(&caps_with(&[StreamId::Main]))));
        assert!(!offers_live_quality(Some(&Capabilities::default())));
        assert!(!offers_live_quality(None));
    }

    struct ListedDevice {
        id: DeviceId,
        online: bool,
    }

    impl Device for ListedDevice {
        fn id(&self) -> &DeviceId {
            &self.id
        }
        fn info(&self) -> camdeck_core::caps::DeviceInfo {
            camdeck_core::caps::DeviceInfo {
                name: "Door".into(),
                manufacturer: None,
                model: None,
                firmware: None,
                serial: None,
                online: self.online,
                wifi_signal: None,
            }
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }
        fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
            Box::pin(async { Ok(Capabilities::default()) })
        }
    }

    struct CloudDevice {
        id: DeviceId,
        caps: Capabilities,
    }

    impl Device for CloudDevice {
        fn id(&self) -> &DeviceId {
            &self.id
        }
        fn info(&self) -> camdeck_core::caps::DeviceInfo {
            camdeck_core::caps::DeviceInfo {
                name: "Door".into(),
                manufacturer: None,
                model: None,
                firmware: None,
                serial: Some("FAKE0001".into()),
                online: true,
                wifi_signal: None,
            }
        }
        fn capabilities(&self) -> Capabilities {
            self.caps.clone()
        }
        fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
            let caps = self.caps.clone();
            Box::pin(async move { Ok(caps) })
        }
    }

    fn tiles_with_cloud_card(sd_card: Option<bool>, cloud: bool) -> (Tiles, DeviceId) {
        let mut caps = Capabilities {
            playback: Some(camdeck_core::caps::PlaybackCaps {
                sd: true,
                cloud,
                sd_card,
            }),
            ..Capabilities::default()
        };
        caps.controls.clip_export = true;
        let mut tiles = Tiles::default();
        tiles.cloud.set(
            "ezviz",
            vec![Arc::new(CloudDevice {
                id: DeviceId::bridge("ezviz", "FAKE0001"),
                caps,
            }) as Arc<dyn Device>],
        );
        let lan = DeviceId::lan("door");
        tiles.lan_serials.insert(lan.clone(), "FAKE0001".into());
        (tiles, lan)
    }

    #[test]
    fn a_cloud_device_without_a_card_or_cloud_does_not_play_back_or_export() {
        let (tiles, lan) = tiles_with_cloud_card(Some(false), false);
        assert!(!tiles.playback_via_cloud(&lan));
        assert!(!tiles.clip_export(&lan));
    }

    #[test]
    fn a_cloud_device_without_a_card_still_plays_its_cloud_recordings() {
        let (tiles, lan) = tiles_with_cloud_card(Some(false), true);
        assert!(tiles.playback_via_cloud(&lan));
        assert!(tiles.clip_export(&lan));
    }

    #[test]
    fn a_lan_tile_reports_the_card_state_of_its_matched_cloud_device() {
        let (mut tiles, lan) = tiles_with_cloud_card(Some(false), true);
        tiles.devices.insert(
            lan.clone(),
            TileDevice::ready(Arc::new(ListedDevice {
                id: lan.clone(),
                online: true,
            })),
        );
        let caps = tiles.capabilities(&lan).expect("capabilities");
        assert_eq!(caps.playback.expect("playback").sd_card, Some(false));
    }

    #[test]
    fn a_cloud_device_with_a_card_or_an_unknown_one_plays_back_and_exports() {
        for sd_card in [Some(true), None] {
            let (tiles, lan) = tiles_with_cloud_card(sd_card, false);
            assert!(tiles.playback_via_cloud(&lan), "{sd_card:?}");
            assert!(tiles.clip_export(&lan), "{sd_card:?}");
        }
    }

    /// A provider whose list is rebuilt on every call, like the bridge provider's.
    struct ListedProvider {
        id: camdeck_core::ids::ProviderId,
        tx: tokio::sync::broadcast::Sender<camdeck_core::traits::ProviderEvent>,
        listed: Mutex<Vec<(DeviceId, bool)>>,
    }

    impl ListedProvider {
        fn new(listed: Vec<(DeviceId, bool)>) -> Arc<Self> {
            Arc::new(Self {
                id: camdeck_core::ids::ProviderId::bridge("ezviz"),
                tx: tokio::sync::broadcast::channel(4).0,
                listed: Mutex::new(listed),
            })
        }
    }

    impl Provider for ListedProvider {
        fn id(&self) -> &camdeck_core::ids::ProviderId {
            &self.id
        }
        fn capabilities(&self) -> camdeck_core::traits::ProviderCapabilities {
            camdeck_core::traits::ProviderCapabilities::default()
        }
        fn devices(&self) -> BoxFuture<'_, Result<Vec<Arc<dyn Device>>, Error>> {
            Box::pin(async move {
                let listed = lock(&self.listed).clone();
                Ok(listed
                    .into_iter()
                    .map(|(id, online)| Arc::new(ListedDevice { id, online }) as Arc<dyn Device>)
                    .collect())
            })
        }
        fn add_device(
            &self,
            _spec: camdeck_core::traits::DeviceSpec,
        ) -> BoxFuture<'_, Result<Arc<dyn Device>, Error>> {
            Box::pin(async {
                Err(Error::NotSupported {
                    capability: CapabilityKind::Other,
                })
            })
        }
        fn update_device<'a>(
            &'a self,
            _id: &'a DeviceId,
            _spec: camdeck_core::traits::DeviceSpec,
        ) -> BoxFuture<'a, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn remove_device<'a>(&'a self, _id: &'a DeviceId) -> BoxFuture<'a, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn subscribe(
            &self,
        ) -> tokio::sync::broadcast::Receiver<camdeck_core::traits::ProviderEvent> {
            self.tx.subscribe()
        }
    }

    /// The lazy tile device must ask the provider again: its cached device keeps the status it
    /// had when the tile first looked it up.
    #[tokio::test]
    async fn a_lazy_tile_device_reads_the_online_status_fresh_from_the_provider() {
        let id = DeviceId::bridge("ezviz", "FAKE-0001");
        let other = DeviceId::bridge("ezviz", "FAKE-0002");
        let provider = ListedProvider::new(vec![(id.clone(), true), (other.clone(), false)]);
        let dev = TileDevice::lazy(id.clone(), provider.clone());
        assert_eq!(dev.online().await, Some(true));
        // Cache the device, then let the cloud say it went offline.
        dev.get().await.unwrap();
        *lock(&provider.listed) = vec![(id.clone(), false)];
        assert!(dev.cached().unwrap().info().online, "the cache is stale");
        assert_eq!(dev.online().await, Some(false));
        // A device the provider does not list says nothing either way.
        *lock(&provider.listed) = vec![(other, true)];
        assert_eq!(dev.online().await, None);
        // The opener hands the answer to the tile, also behind the ephemeral secret wrapper.
        let opener = LazyOpener {
            dev: dev.clone(),
            stream: StreamId::Main,
        };
        assert_eq!(opener.device_online().await, None);
        *lock(&provider.listed) = vec![(id, false)];
        let wrapped = EphemeralOpener {
            inner: Arc::new(opener),
            secret: SecretString::from("FAKE-SECRET"),
        };
        assert_eq!(wrapped.device_online().await, Some(false));
    }

    #[tokio::test]
    async fn a_ready_tile_device_has_no_online_status() {
        let id = DeviceId::bridge("ezviz", "FAKE-0003");
        let dev = TileDevice::ready(Arc::new(ListedDevice { id, online: false }));
        assert_eq!(dev.online().await, None);
    }

    /// Regression: the runner dropping its sender must not swallow the final view.
    #[test]
    fn drain_updates_keeps_the_final_view_of_a_closed_runner() {
        let id = DeviceId::lan("6f1c");
        let (tx, rx) = watch::channel(TileView {
            state: StateKind::Opening,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        });
        let mut tiles = Tiles::default();
        tiles.watches.insert(id.clone(), rx);
        tx.send_modify(|v| v.state = StateKind::Closed);
        drop(tx);
        let msgs = tiles.drain_updates();
        assert!(
            matches!(&msgs[..], [Msg::TileUpdate(i, v)] if *i == id && v.state == StateKind::Closed),
            "final view lost"
        );
        assert!(tiles.drain_updates().is_empty(), "reported only once");
        assert!(tiles.watches.is_empty(), "closed receiver dropped");
    }

    /// Composition-level test: pausing and unpausing a tile view while recording keeps the
    /// recording entry and its original start timestamp intact, so the red dot / timer and Stop
    /// button stay correct when the tile returns.
    #[test]
    fn paused_tile_update_preserves_recording_indicator_and_stop_button() {
        use camdeck_config::model::{CameraConfig, Config, Layout};
        use camdeck_config::paths::DataDir;
        use camdeck_core::ids::{PresetKey, ProviderId};

        use crate::state::{AppState, Msg, RecordEvent, update};
        use crate::ui::record::{RecordButton, record_button};

        let id = DeviceId::lan("rec-cam");
        let dir = DataDir::resolve(
            Some(r"E:\unused".into()),
            std::path::Path::new(r"E:\unused"),
        );
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Gate",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let mut state = AppState::new(&dir, &cfg, Layout::default());

        let (tx, rx) = watch::channel(TileView {
            state: StateKind::Live,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        });
        let mut tiles = Tiles::default();
        tiles.watches.insert(id.clone(), rx);
        tx.send_modify(|v| v.state = StateKind::Live);
        for m in tiles.drain_updates() {
            update(&mut state, m);
        }

        let started_at = Instant::now() - Duration::from_secs(12);
        update(
            &mut state,
            Msg::Recording(id.clone(), RecordEvent::Started(started_at)),
        );
        assert_eq!(record_button(&state, &id), RecordButton::Stop);

        // Tile hides and pauses: view updates to Paused, recording stays alive with original start.
        tx.send_modify(|v| v.state = StateKind::Paused);
        for m in tiles.drain_updates() {
            update(&mut state, m);
        }
        assert_eq!(state.tiles[&id].state, StateKind::Paused);
        assert_eq!(state.recordings.get(&id), Some(&started_at));
        assert_eq!(record_button(&state, &id), RecordButton::Stop);

        // Tile shown again: view returns to Live, timer keeps the original start Instant.
        tx.send_modify(|v| v.state = StateKind::Live);
        for m in tiles.drain_updates() {
            update(&mut state, m);
        }
        assert_eq!(state.tiles[&id].state, StateKind::Live);
        assert_eq!(state.recordings.get(&id), Some(&started_at));
        assert_eq!(record_button(&state, &id), RecordButton::Stop);
    }
}
