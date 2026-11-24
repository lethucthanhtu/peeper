//! Owner: T20b. Composition: config to providers to media.
//!
//! [`apply`] executes the reducer's [`Effect`]s against a [`Runtime`]: it saves config and
//! layout, starts and stops tile runners, forwards PTZ, snapshot and bridge operations, and
//! reports asynchronous outcomes back to the UI as [`Msg`]s.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use camdeck_bridge::host::job::JobSpawner;
use camdeck_bridge::host::manifest::{Manifest, discover};
use camdeck_bridge::host::provider::{
    BridgeAccountMeta, BridgeAccountStore, BridgeAccounts, BridgeProvider, device_key_ref,
};
use camdeck_bridge::host::supervisor::{
    BridgeState, Supervisor, SupervisorHandle, SupervisorTuning,
};
use camdeck_bridge::proto::methods::{
    FieldKind, LoginStartParams, LoginStep, LoginSubmitParams, LoginValue, SecretValue,
};
use camdeck_config::import_done::write_import_done;
use camdeck_config::model::{AccountMeta, CameraConfig, Config};
use camdeck_config::paths::DataDir;
use camdeck_config::store::{ConfigStore, SaveError};
use camdeck_core::caps::{Capabilities, CapabilityKind, DecodeMode, StreamId};
use camdeck_core::error::Error;
use camdeck_core::frame::{DecodedFrame, FrameSlot, RepaintFn, TileSize};
use camdeck_core::ids::{DeviceId, SessionId};
use camdeck_core::secret::{AuthSecret, RtspAuth, SecretError, SecretStore, SecretString};
use camdeck_core::source::SourceDescriptor;
use camdeck_core::traits::{
    BoxFuture, Device, DeviceSpec, Image, PlaybackSource, Preset, Provider, ProviderEvent,
    ProviderHealth, Snapshot, SourceOpener, StreamSession,
};
use camdeck_lan::device::LanDevice;
use camdeck_lan::provider::{LanDeviceConfig, LanProvider};
use camdeck_media::d3d::D3d11Factory;
use camdeck_media::device_manager::DeviceManager;
use camdeck_media::path::TileView;
use camdeck_media::runner::{TileHandle, TileRunner};
use camdeck_media::session::{Hint, StateKind};
use secrecy::ExposeSecret;
use tokio::sync::{broadcast, watch};

use crate::i18n;
use crate::state::{
    AccountOp, AppState, Banner, BannerKind, Effect, Msg, PlaybackListError, PtzCmd,
};
use crate::ui::TileSource;
use crate::ui::bridges::{CloudDeviceView, CloudSnapshot, LanCamera};

/// Device-side safety net of a continuous PTZ move; the UI always follows with a stop.
pub const PTZ_TIMEOUT: Duration = Duration::from_secs(1);
/// Longest wait for all bridges together when the app closes: their grace period plus
/// time to flush logs.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
/// Login flow v1 offers.
const LOGIN_FLOW: &str = "user_input";

/// Serialises read-modify-write cycles of `config.toml` between the UI thread
/// ([`Effect::SaveConfig`]) and bridge account updates ([`ConfigAccounts`]).
static CONFIG_WRITE: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---- Config to providers ----------------------------------------------------------------

/// The LAN cameras of `cams` as [`LanProvider`] input. The secret is always `None`: it lives
/// in the secret store under the device's credential ref.
pub fn lan_configs(cams: &[CameraConfig]) -> Vec<LanDeviceConfig> {
    cams.iter()
        .filter(|c| c.provider.as_str() == "lan")
        .map(|c| LanDeviceConfig {
            id: c.id.clone(),
            spec: DeviceSpec {
                name: c.name.clone(),
                host: c.host.clone(),
                rtsp_port: c.rtsp_port,
                onvif_port: c.onvif_port,
                username: c.username.clone(),
                preset: c.preset.clone(),
                main_path: c.main_path.clone(),
                sub_path: c.sub_path.clone(),
                secret: None,
            },
            needs_secret: c.needs_secret,
        })
        .collect()
}

// ---- Cloud devices and the LAN merge ----------------------------------------------------

/// A cloud device as the LAN merge and the PTZ fallback see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudCandidate {
    pub id: DeviceId,
    pub serial: Option<String>,
    pub ptz: bool,
}

/// Shortest serial that may match as the tail of a longer one.
const MIN_SERIAL_TAIL: usize = 8;

/// Serials are equal ignoring case and surrounding space; an empty serial matches nothing.
/// Hikvision-family ONVIF reports `model + date + short serial` while the cloud knows only
/// the short serial, so a long serial ending in a short one of at least
/// [`MIN_SERIAL_TAIL`] characters also matches.
pub fn serials_match(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_ascii_uppercase(), b.trim().to_ascii_uppercase());
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (long, short) = if a.len() >= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    long == short || (short.len() >= MIN_SERIAL_TAIL && long.ends_with(short.as_str()))
}

/// The first cloud device with PTZ whose serial equals `serial`.
pub fn match_cloud_by_serial(serial: &str, cloud: &[CloudCandidate]) -> Option<DeviceId> {
    cloud
        .iter()
        .find(|c| {
            c.ptz
                && c.serial
                    .as_deref()
                    .is_some_and(|s| serials_match(s, serial))
        })
        .map(|c| c.id.clone())
}

/// Where the PTZ of a LAN tile goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtzRoute {
    /// The camera itself, over ONVIF.
    Lan,
    /// The cloud device with the same serial.
    Cloud(DeviceId),
}

/// ONVIF PTZ wins whenever the probe found it. The cloud is used only for a probed camera
/// without working ONVIF PTZ (none found, or the probe could not tell) whose serial matches a
/// cloud device with PTZ. An unprobed camera stays on `Lan`: its probe will decide.
pub fn ptz_route(
    lan_caps: &Capabilities,
    lan_probe_failed: bool,
    lan_serial: Option<&str>,
    cloud: &[CloudCandidate],
) -> PtzRoute {
    let lan_works = lan_caps.ptz.is_some() && !lan_probe_failed;
    if lan_caps.probed_at.is_none() || lan_works {
        return PtzRoute::Lan;
    }
    lan_serial
        .and_then(|s| match_cloud_by_serial(s, cloud))
        .map_or(PtzRoute::Lan, PtzRoute::Cloud)
}

/// A cloud device as the playback route sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackCandidate {
    pub id: DeviceId,
    pub serial: Option<String>,
    pub playback: bool,
}

/// Where playback for a camera goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackRoute {
    /// The device itself supports playback.
    Own,
    /// A matching cloud twin provides playback for this LAN camera.
    Cloud(DeviceId),
}

/// The first cloud device with playback whose serial matches `serial`.
pub fn match_cloud_playback_by_serial(
    serial: &str,
    cloud: &[PlaybackCandidate],
) -> Option<DeviceId> {
    cloud
        .iter()
        .find(|c| {
            c.playback
                && c.serial
                    .as_deref()
                    .is_some_and(|s| serials_match(s, serial))
        })
        .map(|c| c.id.clone())
}

/// Chooses the playback provider for a camera: its own device when it supports playback, else
/// the matching cloud twin by serial, else `None` (unsupported).
pub fn playback_route(
    own_playback: bool,
    lan_serial: Option<&str>,
    cloud: &[PlaybackCandidate],
) -> Option<PlaybackRoute> {
    if own_playback {
        return Some(PlaybackRoute::Own);
    }
    lan_serial
        .and_then(|s| match_cloud_playback_by_serial(s, cloud))
        .map(PlaybackRoute::Cloud)
}

/// Device lists keyed by bridge name.
type DevicesByBridge = BTreeMap<String, Vec<Arc<dyn Device>>>;

/// The devices of every running bridge, refreshed whenever a bridge reports a change.
/// Cloning shares the list.
#[derive(Clone, Default)]
pub struct CloudDevices {
    by_bridge: Arc<Mutex<DevicesByBridge>>,
    version: Arc<AtomicU64>,
}

impl CloudDevices {
    fn set(&self, bridge: &str, list: Vec<Arc<dyn Device>>) {
        lock(&self.by_bridge).insert(bridge.to_owned(), list);
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    fn remove(&self, bridge: &str) {
        lock(&self.by_bridge).remove(bridge);
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    /// Changes with every refresh and removal.
    fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// `(bridge id, device)` of every cloud device.
    fn all(&self) -> Vec<(String, Arc<dyn Device>)> {
        lock(&self.by_bridge)
            .iter()
            .flat_map(|(b, list)| list.iter().map(|d| (b.clone(), d.clone())))
            .collect()
    }

    fn find(&self, id: &DeviceId) -> Option<Arc<dyn Device>> {
        lock(&self.by_bridge)
            .values()
            .flatten()
            .find(|d| d.id() == id)
            .cloned()
    }

    fn candidates(&self) -> Vec<CloudCandidate> {
        self.all()
            .into_iter()
            .map(|(_, d)| CloudCandidate {
                id: d.id().clone(),
                serial: d.info().serial,
                ptz: d.capabilities().ptz.is_some(),
            })
            .collect()
    }

    fn playback_candidates(&self) -> Vec<PlaybackCandidate> {
        self.all()
            .into_iter()
            .map(|(_, d)| PlaybackCandidate {
                id: d.id().clone(),
                serial: d.info().serial,
                playback: d.capabilities().playback.is_some_and(|p| p.sd || p.cloud),
            })
            .collect()
    }
}

/// Keeps `cloud` equal to the devices `provider` lists: once at start, then after every
/// event that can change the list. Ends with the provider.
async fn watch_cloud(
    cloud: CloudDevices,
    bridge_id: String,
    provider: Arc<BridgeProvider>,
    repaint: RepaintFn,
) {
    use broadcast::error::RecvError;
    let mut events = provider.subscribe();
    loop {
        match provider.devices().await {
            Ok(list) => {
                cloud.set(&bridge_id, list);
                repaint();
            }
            Err(e) => {
                tracing::debug!(
                    bridge = %bridge_id,
                    error = i18n::error_kind(&e),
                    "listing bridge devices failed"
                );
                cloud.remove(&bridge_id);
                repaint();
            }
        }
        loop {
            match events.recv().await {
                Ok(
                    ProviderEvent::DevicesChanged
                    | ProviderEvent::DeviceUpdated(_)
                    | ProviderEvent::Health(ProviderHealth::Running),
                )
                | Err(RecvError::Lagged(_)) => break,
                Ok(_) => {}
                Err(RecvError::Closed) => return,
            }
        }
    }
}

/// Where the PTZ of LAN tile `dev` goes now: the cloud device that stands in for a LAN
/// camera without ONVIF PTZ, else the tile's own device.
fn ptz_device_of(lan: &LanDevice, dev: &Arc<TileDevice>, cloud: &CloudDevices) -> Arc<TileDevice> {
    let route = ptz_route(
        &lan.capabilities(),
        lan.ptz_probe_failed(),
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

/// Picks the device for one PTZ command. The route can change while a camera moves (a
/// bridge list error, a new LAN probe), and a stop must reach the device that got the
/// move. So a move pins the device it used, later moves reuse it, and a stop goes to the
/// pinned device and releases it. `fresh` is the device the route picks now.
fn pin_ptz<K: Clone + Eq + std::hash::Hash, V: Clone>(
    pinned: &mut HashMap<K, V>,
    id: &K,
    cmd: &PtzCmd,
    fresh: Option<V>,
) -> Option<V> {
    match cmd {
        PtzCmd::Move(_) => match pinned.get(id) {
            Some(v) => Some(v.clone()),
            None => {
                let v = fresh?;
                pinned.insert(id.clone(), v.clone());
                Some(v)
            }
        },
        PtzCmd::Stop => pinned.remove(id).or(fresh),
        PtzCmd::Goto(_) => fresh,
    }
}

/// Bridge account metadata persisted in `Config.bridges`.
#[derive(Debug)]
pub struct ConfigAccounts(pub Arc<ConfigStore>);

fn save_error(e: SaveError) -> Error {
    match e {
        SaveError::ReadOnly => Error::Io("config.toml is read-only".into()),
        SaveError::Io(e) => Error::Io(e.kind().to_string()),
    }
}

impl ConfigAccounts {
    fn modify(&self, f: impl FnOnce(&mut Config)) -> Result<(), Error> {
        let _w = lock(&CONFIG_WRITE);
        let mut config = self.0.load_config().value;
        f(&mut config);
        self.0.save_config(&config).map_err(save_error)
    }
}

impl BridgeAccountStore for ConfigAccounts {
    fn accounts(&self, bridge_id: &str) -> Vec<BridgeAccountMeta> {
        self.0
            .load_config()
            .value
            .bridges
            .get(bridge_id)
            .map(|b| {
                b.accounts
                    .iter()
                    .map(|a| BridgeAccountMeta {
                        account_id: a.account_id.clone(),
                        display_name: a.display_name.clone().unwrap_or_default(),
                        credential_refs: a.credential_refs.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn save_account(&self, bridge_id: &str, meta: BridgeAccountMeta) -> Result<(), Error> {
        self.modify(|c| {
            let accounts = &mut c.bridges.entry(bridge_id.to_owned()).or_default().accounts;
            let entry = AccountMeta {
                account_id: meta.account_id,
                display_name: (!meta.display_name.is_empty()).then_some(meta.display_name),
                credential_refs: meta.credential_refs,
            };
            match accounts
                .iter_mut()
                .find(|a| a.account_id == entry.account_id)
            {
                Some(a) => *a = entry,
                None => accounts.push(entry),
            }
        })
    }

    fn remove_account(&self, bridge_id: &str, account_id: &str) -> Result<(), Error> {
        self.modify(|c| {
            if let Some(b) = c.bridges.get_mut(bridge_id) {
                b.accounts.retain(|a| a.account_id != account_id);
            }
        })
    }
}

// ---- Openers ----------------------------------------------------------------------------

fn not_live() -> Error {
    Error::NotSupported {
        capability: CapabilityKind::Live,
    }
}

fn not_playback() -> Error {
    Error::NotSupported {
        capability: CapabilityKind::Playback,
    }
}

struct PlaybackOpener {
    dev: Arc<TileDevice>,
    from: SystemTime,
    to: SystemTime,
    source: PlaybackSource,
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

fn unix_to_system_time(unix: i64) -> SystemTime {
    if unix >= 0 {
        SystemTime::UNIX_EPOCH + Duration::from_secs(unix as u64)
    } else {
        SystemTime::UNIX_EPOCH - Duration::from_secs(unix.unsigned_abs())
    }
}

fn system_time_to_unix(t: SystemTime) -> i64 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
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
}

/// The device snapshot, when the device has one.
struct DeviceSnapshot(Arc<TileDevice>);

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

// ---- Tiles ------------------------------------------------------------------------------

/// Active recorded-video playback runner.
struct PlaybackTile {
    device: DeviceId,
    handle: Arc<TileHandle>,
    slot: Arc<FrameSlot>,
}

/// What the UI sees of every running tile.
#[derive(Default)]
pub struct Tiles {
    /// `Arc` so a snapshot can run on the runtime while the UI keeps the handle.
    pub handles: HashMap<DeviceId, Arc<TileHandle>>,
    pub slots: HashMap<DeviceId, Arc<FrameSlot>>,
    watches: HashMap<DeviceId, watch::Receiver<TileView>>,
    devices: HashMap<DeviceId, Arc<TileDevice>>,
    /// LAN devices of running tiles, for their PTZ probe state.
    lan: HashMap<DeviceId, Arc<LanDevice>>,
    /// Devices of the running bridges: the PTZ fallback of LAN tiles and the bridges dialog.
    cloud: CloudDevices,
    /// The PTZ device a moving tile uses, kept until its stop (see [`pin_ptz`]).
    ptz_pinned: HashMap<DeviceId, Arc<TileDevice>>,
    /// Serials of LAN tiles that ran before, so a stopped tile still hides its cloud twin.
    lan_serials: HashMap<DeviceId, String>,
    ephemeral: HashMap<DeviceId, SecretString>,
    /// Tiles that cannot start because FFmpeg is missing; reported once.
    ffmpeg_missing: HashSet<DeviceId>,
    ffmpeg_unreported: HashSet<DeviceId>,
    playback: Option<PlaybackTile>,
    playback_ffmpeg_missing: bool,
}

/// The view of a tile that cannot play because FFmpeg is missing.
pub fn ffmpeg_missing_view() -> TileView {
    TileView {
        state: StateKind::Closed,
        path: None,
        hint: Some(Hint::FfmpegMissing),
        stream: StreamId::Main,
    }
}

impl Tiles {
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
        out
    }

    pub fn stop(&mut self, id: &DeviceId) {
        if let Some(h) = self.handles.remove(id) {
            h.close();
        }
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
    }

    pub fn stop_playback(&mut self) {
        if let Some(pb) = self.playback.take() {
            pb.handle.close();
        }
        self.playback_ffmpeg_missing = false;
    }

    pub fn ids(&self) -> Vec<DeviceId> {
        self.handles.keys().cloned().collect()
    }

    fn mark_ffmpeg_missing(&mut self, id: DeviceId) {
        self.ffmpeg_missing.insert(id.clone());
        self.ffmpeg_unreported.insert(id);
    }

    /// The LAN tiles whose PTZ goes to a cloud device now.
    fn cloud_ptz_tiles(&self) -> Vec<DeviceId> {
        self.lan
            .keys()
            .filter(|id| self.ptz_via_cloud(id))
            .cloned()
            .collect()
    }

    /// The device that gets the PTZ of tile `id`: the matching cloud device for a LAN tile
    /// without ONVIF PTZ, else the tile's own device.
    /// The device a PTZ command of tile `id` goes to, pinned for the length of a move.
    fn ptz_target(&mut self, id: &DeviceId, cmd: &PtzCmd) -> Option<Arc<TileDevice>> {
        let fresh = self.ptz_device(id);
        pin_ptz(&mut self.ptz_pinned, id, cmd, fresh)
    }

    fn ptz_device(&self, id: &DeviceId) -> Option<Arc<TileDevice>> {
        let dev = self.devices.get(id)?;
        Some(match self.lan.get(id) {
            Some(lan) => ptz_device_of(lan, dev, &self.cloud),
            None => dev.clone(),
        })
    }

    /// The opener for `stream` of tile `id`, with its ephemeral secret if one was entered.
    fn opener(&self, id: &DeviceId, stream: StreamId) -> Option<Arc<dyn SourceOpener>> {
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

impl TileSource for Tiles {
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

    /// The PTZ part is the cloud device's when the cloud stands in for the camera's PTZ.
    fn capabilities(&self, id: &DeviceId) -> Option<Capabilities> {
        let dev = self.devices.get(id)?;
        let mut caps = dev.cached()?.capabilities();
        if let Some(ptz) = self.ptz_device(id).filter(|p| !Arc::ptr_eq(p, dev)) {
            caps.ptz = ptz.cached().and_then(|d| d.capabilities().ptz);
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
        !id.as_str().starts_with("bridge:")
            && self
                .serial(id)
                .and_then(|s| match_cloud_playback_by_serial(&s, &self.cloud.playback_candidates()))
                .is_some()
    }
}

// ---- Runtime ----------------------------------------------------------------------------

/// One running bridge.
pub struct BridgeRt {
    pub sup: SupervisorHandle,
    pub provider: Arc<BridgeProvider>,
    pub health: watch::Receiver<ProviderHealth>,
    /// The task that keeps `Tiles::cloud` current.
    cloud_task: tokio::task::AbortHandle,
}

/// A login waiting for its `user_input` fields.
struct PendingLogin {
    login_id: String,
    secret_fields: HashSet<String>,
}

/// Everything effects act on, apart from [`AppState`].
pub struct Runtime {
    pub handle: tokio::runtime::Handle,
    pub config: Arc<ConfigStore>,
    pub store: Arc<dyn SecretStore>,
    pub lan: Arc<LanProvider>,
    lan_health: watch::Sender<ProviderHealth>,
    pub bridges: BTreeMap<String, BridgeRt>,
    /// Folder holding `<id>\bridge.toml`.
    pub bridges_root: PathBuf,
    pub tiles: Tiles,
    /// Created on the first tile start unless decoding is forced onto the CPU.
    pub gpu: Option<Arc<DeviceManager>>,
    pub ffmpeg_ok: bool,
    pub env_cpu: bool,
    pub repaint: RepaintFn,
    /// Brings the window to the front.
    pub activate: Option<Box<dyn Fn()>>,
    /// Extra arguments for every bridge process (tests use `--fake`).
    pub bridge_args: Vec<String>,
    msgs_tx: Sender<Msg>,
    msgs_rx: Receiver<Msg>,
    logins: Arc<Mutex<HashMap<String, PendingLogin>>>,
    /// `user_input` login steps for the bridges dialog, by bridge id.
    pub login_steps: Arc<Mutex<HashMap<String, LoginStep>>>,
    /// Supervisor state of every bridge started so far, by bridge id.
    bridge_states: Arc<Mutex<HashMap<String, watch::Receiver<BridgeState>>>>,
    /// `CloudDevices::version` the PTZ presets were last refreshed for.
    cloud_seen: AtomicU64,
}

impl Runtime {
    pub fn new(
        handle: tokio::runtime::Handle,
        config: Arc<ConfigStore>,
        store: Arc<dyn SecretStore>,
        lan: Arc<LanProvider>,
        bridges_root: PathBuf,
    ) -> Runtime {
        let (msgs_tx, msgs_rx) = std::sync::mpsc::channel();
        let (lan_health, _) = watch::channel(ProviderHealth::Running);
        Runtime {
            handle,
            config,
            store,
            lan,
            lan_health,
            bridges: BTreeMap::new(),
            bridges_root,
            tiles: Tiles::default(),
            gpu: None,
            ffmpeg_ok: true,
            env_cpu: camdeck_media::path::env_forces_cpu(),
            repaint: Arc::new(|| {}),
            activate: None,
            bridge_args: Vec::new(),
            msgs_tx,
            msgs_rx,
            logins: Arc::new(Mutex::new(HashMap::new())),
            login_steps: Arc::new(Mutex::new(HashMap::new())),
            bridge_states: Arc::new(Mutex::new(HashMap::new())),
            cloud_seen: AtomicU64::new(0),
        }
    }

    /// Live supervisor state of a bridge by id, for the bridges dialog.
    pub fn bridge_states(&self) -> crate::ui::bridges::StateLookup {
        let states = self.bridge_states.clone();
        Arc::new(move |id: &str| lock(&states).get(id).map(|rx| *rx.borrow()))
    }

    pub fn data_dir(&self) -> &DataDir {
        self.config.data_dir()
    }

    /// Messages produced by finished background work (snapshots, logins, bridge errors).
    pub fn drain_msgs(&self) -> Vec<Msg> {
        self.refresh_cloud_presets();
        self.msgs_rx.try_iter().collect()
    }

    /// After the cloud devices changed, loads the presets of every LAN tile whose PTZ now goes
    /// to a cloud device (the PTZ route is re-evaluated on every use; presets are not).
    fn refresh_cloud_presets(&self) {
        let v = self.tiles.cloud.version();
        if self.cloud_seen.swap(v, Ordering::AcqRel) == v {
            return;
        }
        let n = self.notifier();
        for id in self.tiles.cloud_ptz_tiles() {
            let Some(dev) = self.tiles.ptz_device(&id) else {
                continue;
            };
            let n = n.clone();
            self.handle.spawn(async move {
                if let Some(list) = fetch_presets(dev).await {
                    n.send(Msg::PresetsLoaded(id, list));
                }
            });
        }
    }

    fn notifier(&self) -> Notifier {
        Notifier {
            tx: self.msgs_tx.clone(),
            repaint: self.repaint.clone(),
        }
    }

    /// Reloads the LAN provider from the cameras in `state`.
    pub fn sync_lan(&self, state: &AppState) {
        let cams = state.to_config().camera;
        self.lan.load(lan_configs(&cams));
    }

    /// Starts a tile for every camera whose provider is up.
    pub fn start_all(&mut self, state: &AppState) {
        for cam in &state.cameras {
            start_tile(state, self, cam.id.clone());
        }
    }

    /// Starts every enabled bridge found under [`Self::bridges_root`], then the tiles of
    /// their cameras.
    pub fn start_bridges(&mut self, state: &AppState) {
        let enabled = |id: &str| state.settings.bridges.get(id).is_some_and(|b| b.enabled);
        for m in discover(&self.bridges_root, &enabled) {
            self.start_bridge(state, m);
        }
    }

    fn start_bridge(&mut self, state: &AppState, manifest: Manifest) {
        let id = manifest.id.clone();
        if self.bridges.contains_key(&id) {
            return;
        }
        let _enter = self.handle.enter();
        let accounts: Arc<dyn BridgeAccountStore> = Arc::new(ConfigAccounts(self.config.clone()));
        let replay = Arc::new(BridgeAccounts::new(
            id.clone(),
            self.store.clone(),
            accounts.clone(),
        ));
        let tuning = SupervisorTuning {
            extra_args: self.bridge_args.clone(),
            ..SupervisorTuning::default()
        };
        let sup = Supervisor::start(
            manifest,
            self.data_dir().bridge_data(&id),
            Arc::new(JobSpawner::default()),
            replay,
            self.data_dir().logs(),
            tuning,
        );
        let provider = Arc::new(BridgeProvider::new(
            sup.clone(),
            id.clone(),
            self.store.clone(),
            accounts,
        ));
        let health = health_watch(&self.handle, sup.state());
        lock(&self.bridge_states).insert(id.clone(), sup.state());
        tracing::info!(bridge = %id, "bridge started");
        let cloud_task = self
            .handle
            .spawn(watch_cloud(
                self.tiles.cloud.clone(),
                id.clone(),
                provider.clone(),
                self.repaint.clone(),
            ))
            .abort_handle();
        self.bridges.insert(
            id.clone(),
            BridgeRt {
                sup,
                provider,
                health,
                cloud_task,
            },
        );
        let pid = format!("bridge:{id}");
        for cam in state.cameras.iter().filter(|c| c.provider.as_str() == pid) {
            start_tile(state, self, cam.id.clone());
        }
    }

    fn ensure_gpu(&mut self, decode: DecodeMode) -> Option<Arc<DeviceManager>> {
        if self.env_cpu || decode == DecodeMode::Cpu {
            return None;
        }
        if self.gpu.is_none() {
            // Called on the UI thread; DeviceManager::new needs a runtime context.
            let _enter = self.handle.enter();
            self.gpu = Some(DeviceManager::new(Arc::new(D3d11Factory::new())));
        }
        self.gpu.clone()
    }

    /// Stops every tile and bridge.
    pub fn shutdown(&mut self) {
        self.tiles.stop_playback();
        for id in self.tiles.ids() {
            self.tiles.stop(&id);
        }
        let bridges = std::mem::take(&mut self.bridges);
        self.handle.block_on(shutdown_all(
            bridges
                .into_values()
                .map(|b| async move { b.sup.shutdown().await }),
            SHUTDOWN_TIMEOUT,
        ));
    }
}

/// Runs every bridge shutdown at once and gives up on them together after `timeout`, so
/// closing the app waits about one grace period however many bridges hang.
async fn shutdown_all<F: std::future::Future<Output = ()>>(
    stops: impl IntoIterator<Item = F>,
    timeout: Duration,
) {
    if tokio::time::timeout(timeout, futures::future::join_all(stops))
        .await
        .is_err()
    {
        tracing::warn!("bridges did not stop in time");
    }
}

/// Maps a bridge's lifecycle onto provider health for tile runners.
pub fn health_watch(
    handle: &tokio::runtime::Handle,
    mut states: watch::Receiver<BridgeState>,
) -> watch::Receiver<ProviderHealth> {
    fn health(s: BridgeState) -> Option<ProviderHealth> {
        match s {
            BridgeState::Starting => None,
            BridgeState::Running => Some(ProviderHealth::Running),
            BridgeState::Incompatible => Some(ProviderHealth::Incompatible),
            BridgeState::Disabled => Some(ProviderHealth::Disabled),
            _ => Some(ProviderHealth::Unavailable {
                reason: "bridge is not running".into(),
            }),
        }
    }
    let first = health(*states.borrow_and_update()).unwrap_or(ProviderHealth::Unavailable {
        reason: "bridge is starting".into(),
    });
    let (tx, rx) = watch::channel(first);
    handle.spawn(async move {
        while states.changed().await.is_ok() {
            let s = *states.borrow_and_update();
            if let Some(h) = health(s)
                && tx.send(h).is_err()
            {
                return;
            }
        }
    });
    rx
}

/// Posts a message to the UI thread and wakes it.
#[derive(Clone)]
struct Notifier {
    tx: Sender<Msg>,
    repaint: RepaintFn,
}

impl Notifier {
    fn send(&self, msg: Msg) {
        if self.tx.send(msg).is_ok() {
            (self.repaint)();
        }
    }

    fn banner(&self, kind: BannerKind, text: impl Into<String>) {
        self.send(Msg::Banner(Banner {
            kind,
            text: text.into(),
        }));
    }
}

// ---- Effects ----------------------------------------------------------------------------

fn start_tile(state: &AppState, rt: &mut Runtime, id: DeviceId) {
    rt.tiles.stop(&id);
    let Some(cam) = state.camera(&id) else {
        tracing::warn!("start requested for an unknown camera");
        return;
    };
    if !rt.ffmpeg_ok {
        rt.tiles.mark_ffmpeg_missing(id);
        return;
    }
    let provider = cam.provider.as_str();
    let mut lan_dev = None;
    let (dev, health, events): (_, _, broadcast::Receiver<ProviderEvent>) = if provider == "lan" {
        let Some(d) = rt.lan.device(&id) else {
            tracing::warn!("LAN camera is not loaded");
            return;
        };
        lan_dev = Some(d.clone());
        let d: Arc<dyn Device> = d;
        (
            TileDevice::ready(d),
            rt.lan_health.subscribe(),
            rt.lan.subscribe(),
        )
    } else if let Some(b) = provider
        .strip_prefix("bridge:")
        .and_then(|b| rt.bridges.get(b))
    {
        let p: Arc<dyn Provider> = b.provider.clone();
        (
            TileDevice::lazy(id.clone(), p),
            b.health.clone(),
            b.provider.subscribe(),
        )
    } else {
        // The bridge is not running (yet); `start_bridge` starts its tiles.
        return;
    };
    let decode = state.settings.decode;
    let gpu = rt.ensure_gpu(decode);
    let stream = state.chosen.get(&id).cloned().unwrap_or(StreamId::Main);
    rt.tiles.devices.insert(id.clone(), dev.clone());
    if let Some(lan) = lan_dev {
        if needs_probe(&lan.capabilities(), lan.ptz_probe_failed()) {
            rt.handle.spawn(probe_lan(
                id.clone(),
                lan.clone(),
                dev.clone(),
                rt.tiles.cloud.clone(),
                rt.notifier(),
            ));
        }
        rt.tiles.lan.insert(id.clone(), lan);
    }
    let Some(opener) = rt.tiles.opener(&id, stream) else {
        return;
    };
    let slot = Arc::new(FrameSlot::default());
    let snap: Arc<dyn Snapshot> = Arc::new(DeviceSnapshot(dev));
    let _enter = rt.handle.enter();
    let handle = TileRunner::spawn(
        opener,
        rt.store.clone(),
        health,
        gpu,
        decode,
        rt.env_cpu,
        events,
        Some(snap),
        slot.clone(),
        rt.repaint.clone(),
    );
    rt.tiles.watches.insert(id.clone(), handle.state());
    rt.tiles.slots.insert(id.clone(), slot);
    rt.tiles.handles.insert(id, Arc::new(handle));
}

/// `config.toml` from `state`, keeping the bridge accounts already on disk: bridges save
/// them directly through [`ConfigAccounts`], so the copy in `state` may be stale.
fn save_config(state: &AppState, rt: &Runtime, n: &Notifier) {
    let _w = lock(&CONFIG_WRITE);
    let mut config = state.to_config();
    let disk = rt.config.load_config().value;
    for (id, b) in &mut config.bridges {
        b.accounts = disk
            .bridges
            .get(id)
            .map(|d| d.accounts.clone())
            .unwrap_or_default();
    }
    for (id, d) in disk.bridges {
        config.bridges.entry(id).or_insert(d);
    }
    if let Err(e) = rt.config.save_config(&config) {
        tracing::warn!(error = %e, "saving config.toml failed");
        n.banner(BannerKind::Warning, i18n::settings_save_failed());
    }
}

fn bridge(rt: &Runtime, id: &str, n: &Notifier) -> Option<Arc<BridgeProvider>> {
    let p = rt.bridges.get(id).map(|b| b.provider.clone());
    if p.is_none() {
        n.banner(BannerKind::Warning, i18n::bridge_not_running(id));
    }
    p
}

/// The login state shared by the effects and the bridges dialog.
#[derive(Clone)]
struct LoginMaps {
    pending: Arc<Mutex<HashMap<String, PendingLogin>>>,
    steps: Arc<Mutex<HashMap<String, LoginStep>>>,
}

impl LoginMaps {
    fn of(rt: &Runtime) -> LoginMaps {
        LoginMaps {
            pending: rt.logins.clone(),
            steps: rt.login_steps.clone(),
        }
    }

    fn forget(&self, bridge_id: &str) {
        lock(&self.pending).remove(bridge_id);
        lock(&self.steps).remove(bridge_id);
    }
}

/// Reports a login step; a `user_input` step is remembered for the next submit and handed
/// to the bridges dialog, which shows its fields.
fn on_login_step(maps: &LoginMaps, bridge_id: &str, step: Result<LoginStep, Error>, n: &Notifier) {
    if let Ok(s @ LoginStep::UserInput { .. }) = &step {
        lock(&maps.steps).insert(bridge_id.to_owned(), s.clone());
    }
    let logins = &maps.pending;
    match step {
        Ok(LoginStep::UserInput {
            login_id,
            fields,
            error,
        }) => {
            let secret_fields = fields
                .iter()
                .filter(|f| f.kind == FieldKind::Secret)
                .map(|f| f.name.clone())
                .collect();
            lock(logins).insert(
                bridge_id.to_owned(),
                PendingLogin {
                    login_id,
                    secret_fields,
                },
            );
            if error.is_some() {
                n.banner(BannerKind::Warning, i18n::login_check_fields());
            }
        }
        Ok(LoginStep::Complete { .. }) => {
            maps.forget(bridge_id);
            n.send(Msg::CloseDialog);
            n.banner(BannerKind::Info, i18n::login_done(bridge_id));
        }
        Ok(_) => maps.forget(bridge_id),
        Err(e) => {
            maps.forget(bridge_id);
            n.banner(BannerKind::Error, i18n::login_failed(bridge_id, &e));
        }
    }
}

/// A LAN camera is probed when its tile starts unless an earlier probe already detected
/// its capabilities; without a probe its PTZ controls never appear.
pub(crate) fn needs_probe(caps: &Capabilities, ptz_probe_failed: bool) -> bool {
    caps.probed_at.is_none() || ptz_probe_failed
}

/// Probes a LAN camera, then loads its presets: the fetch made when the tile went live
/// ran before the probe knew about PTZ. The presets come from the cloud device when the probe
/// found no working ONVIF PTZ and the camera's serial matches one. The device logs every
/// failed step itself.
async fn probe_lan(
    id: DeviceId,
    lan: Arc<LanDevice>,
    dev: Arc<TileDevice>,
    cloud: CloudDevices,
    n: Notifier,
) {
    // A failed probe may still have set the PTZ-failed flag the route depends on.
    let _ = lan.probe().await;
    if let Some(list) = fetch_presets(ptz_device_of(&lan, &dev, &cloud)).await {
        n.send(Msg::PresetsLoaded(id, list));
        return;
    }
    // The tile reads capabilities and the PTZ hint each frame.
    (n.repaint)();
}

/// The presets of a tile's device; `None` without the presets capability or on error.
async fn fetch_presets(dev: Arc<TileDevice>) -> Option<Vec<Preset>> {
    let dev = dev.get().await.ok()?;
    if !dev.capabilities().ptz.is_some_and(|p| p.presets) {
        return None;
    }
    match dev.ptz()?.presets().await {
        Ok(list) => Some(list),
        Err(e) => {
            tracing::warn!(error = i18n::error_kind(&e), "fetching PTZ presets failed");
            None
        }
    }
}

async fn ptz(dev: Arc<TileDevice>, cmd: PtzCmd) {
    let Ok(dev) = dev.get().await else {
        return;
    };
    let Some(p) = dev.ptz() else {
        return;
    };
    let r = match cmd {
        PtzCmd::Move(v) => p.continuous_move(v, PTZ_TIMEOUT).await,
        PtzCmd::Stop => p.stop().await,
        PtzCmd::Goto(preset) => p.goto_preset(&preset).await,
    };
    if let Err(e) = r {
        tracing::warn!(error = i18n::error_kind(&e), "PTZ command failed");
    }
}

/// Executes one effect of [`crate::state::update`].
pub fn apply(effect: Effect, state: &AppState, rt: &mut Runtime) {
    let n = rt.notifier();
    match effect {
        Effect::SaveConfig => {
            save_config(state, rt, &n);
            rt.sync_lan(state);
        }
        Effect::SaveLayout => {
            if let Err(e) = rt.config.save_layout(&state.layout) {
                tracing::warn!(error = %e, "saving layout.toml failed");
                n.banner(BannerKind::Warning, i18n::layout_save_failed());
            }
        }
        Effect::WriteImportDone(done) => {
            if let Err(e) = write_import_done(rt.data_dir(), &done) {
                tracing::warn!(error = %e, "writing import-done.json failed");
            }
        }
        Effect::StartTile(id) => start_tile(state, rt, id),
        Effect::StopTile(id) => rt.tiles.stop(&id),
        Effect::SwitchStream(id, stream) => {
            if let (Some(h), Some(o)) = (
                rt.tiles.handles.get(&id),
                rt.tiles.opener(&id, stream.clone()),
            ) {
                h.switch_stream_to(o, stream);
            }
        }
        Effect::RetryTile(id) => {
            if let Some(h) = rt.tiles.handles.get(&id) {
                h.retry();
            }
        }
        Effect::SetEphemeral(id, secret) => {
            let Some(h) = rt.tiles.handles.get(&id).cloned() else {
                return;
            };
            rt.tiles.ephemeral.insert(id.clone(), secret);
            let stream = h.state().borrow().stream.clone();
            if let Some(o) = rt.tiles.opener(&id, stream.clone()) {
                h.switch_stream_to(o, stream);
                h.retry();
            }
        }
        Effect::Ptz(id, cmd) => {
            if let Some(dev) = rt.tiles.ptz_target(&id, &cmd) {
                rt.handle.spawn(ptz(dev, cmd));
            }
        }
        Effect::FetchPresets(id) => {
            if let Some(dev) = rt.tiles.ptz_device(&id) {
                rt.handle.spawn(async move {
                    if let Some(list) = fetch_presets(dev).await {
                        n.send(Msg::PresetsLoaded(id, list));
                    }
                });
            }
        }
        Effect::Snapshot(id, dir) => {
            let Some(h) = rt.tiles.handles.get(&id).cloned() else {
                return;
            };
            let name = state
                .camera(&id)
                .map_or_else(String::new, |c| c.name.clone());
            rt.handle.spawn(async move {
                match snapshot(&h, &name, &dir).await {
                    Ok(path) => n.banner(BannerKind::Info, i18n::snapshot_saved(&path)),
                    Err(e) => n.banner(BannerKind::Error, i18n::snapshot_failed(&e)),
                }
            });
        }
        Effect::ResumeAll => {
            for h in rt.tiles.handles.values() {
                h.resume();
            }
            if let Some(pb) = &rt.tiles.playback {
                pb.handle.resume();
            }
            if let Some(gpu) = &rt.gpu {
                gpu.housekeeping();
            }
        }
        Effect::ActivateWindow => {
            if let Some(f) = &rt.activate {
                f();
            }
        }
        Effect::BridgeEnable(id, on) => {
            if on {
                let root = rt.bridges_root.clone();
                if let Some(m) = discover(&root, &|b| b == id).into_iter().next() {
                    rt.start_bridge(state, m);
                } else {
                    n.banner(BannerKind::Warning, i18n::bridge_not_installed(&id));
                }
            } else if let Some(b) = rt.bridges.remove(&id) {
                b.cloud_task.abort();
                rt.tiles.cloud.remove(&id);
                rt.handle.spawn(async move { b.sup.shutdown().await });
            }
        }
        Effect::BridgeLoginStart(id) => {
            let Some(p) = bridge(rt, &id, &n) else {
                return;
            };
            let maps = LoginMaps::of(rt);
            rt.handle.spawn(async move {
                let params = LoginStartParams {
                    flow: LOGIN_FLOW.into(),
                };
                let step = p.login_start(params).await;
                on_login_step(&maps, &id, step, &n);
            });
        }
        Effect::BridgeLoginSubmit(id, fields) => {
            let Some(p) = bridge(rt, &id, &n) else {
                return;
            };
            let Some(pending) = lock(&rt.logins).remove(&id) else {
                n.banner(BannerKind::Warning, i18n::login_expired());
                return;
            };
            let values = fields
                .into_iter()
                .map(|(k, v)| {
                    let v = if pending.secret_fields.contains(&k) {
                        LoginValue::Secret(SecretValue {
                            secret: v.expose_secret().to_owned(),
                        })
                    } else {
                        LoginValue::Text(v.expose_secret().to_owned())
                    };
                    (k, v)
                })
                .collect();
            let maps = LoginMaps::of(rt);
            rt.handle.spawn(async move {
                let params = LoginSubmitParams {
                    login_id: pending.login_id,
                    values,
                };
                let step = p.login_submit(params).await;
                on_login_step(&maps, &id, step, &n);
            });
        }
        Effect::BridgeLoginCancel(id) => {
            lock(&rt.login_steps).remove(&id);
            let Some(pending) = lock(&rt.logins).remove(&id) else {
                return;
            };
            if let Some(p) = rt.bridges.get(&id).map(|b| b.provider.clone()) {
                rt.handle.spawn(async move {
                    if p.login_cancel(&pending.login_id).await.is_err() {
                        tracing::debug!("cancelling a bridge login failed");
                    }
                });
            }
        }
        Effect::BridgeAccount(id, account, op) => {
            let Some(p) = bridge(rt, &id, &n) else {
                return;
            };
            rt.handle.spawn(async move {
                let r = match op {
                    AccountOp::Connect => p.account_connect(&account).await,
                    AccountOp::Disconnect => p.account_disconnect(&account).await,
                    AccountOp::Logout => p.account_logout(&account).await,
                };
                if let Err(e) = r {
                    n.banner(BannerKind::Error, i18n::account_action_failed(&e));
                }
            });
        }
        Effect::BridgeRetry(id) => match rt.bridges.get(&id) {
            Some(b) => b.sup.retry(),
            None => {
                let root = rt.bridges_root.clone();
                if let Some(m) = discover(&root, &|b| b == id).into_iter().next() {
                    rt.start_bridge(state, m);
                }
            }
        },
        Effect::PlaybackList {
            device,
            from_unix,
            to_unix,
            request_id,
        } => {
            let Some((dev, _)) = playback_device_of(&device, &rt.tiles, &rt.bridges) else {
                n.send(Msg::PlaybackSegmentsLoaded {
                    request_id,
                    result: Err(PlaybackListError::Unsupported),
                });
                return;
            };
            let from = unix_to_system_time(from_unix);
            let to = unix_to_system_time(to_unix);
            rt.handle.spawn(async move {
                let res = async {
                    let d = dev.get().await?;
                    let pb = d.playback().ok_or_else(not_playback)?;
                    pb.list(from, to, PlaybackSource::Sd).await
                }
                .await;
                let result = match res {
                    Ok(segs) => Ok(segs
                        .into_iter()
                        .map(|s| (system_time_to_unix(s.from), system_time_to_unix(s.to)))
                        .filter(|(a, b)| a < b)
                        .collect()),
                    Err(Error::NotSupported { .. }) => Err(PlaybackListError::Unsupported),
                    Err(e) => Err(PlaybackListError::Message(i18n::playback_list_failed(&e))),
                };
                n.send(Msg::PlaybackSegmentsLoaded { request_id, result });
            });
        }
        Effect::PlaybackOpen {
            device,
            from_unix,
            to_unix,
        } => {
            rt.tiles.stop_playback();
            if !rt.ffmpeg_ok {
                rt.tiles.playback_ffmpeg_missing = true;
                return;
            }
            let Some((dev, target_id)) = playback_device_of(&device, &rt.tiles, &rt.bridges) else {
                return;
            };
            let (health, events) = provider_channels_for(rt, &target_id);
            let decode = state.settings.decode;
            let gpu = rt.ensure_gpu(decode);
            let opener: Arc<dyn SourceOpener> = Arc::new(PlaybackOpener {
                dev,
                from: unix_to_system_time(from_unix),
                to: unix_to_system_time(to_unix),
                source: PlaybackSource::Sd,
            });
            let slot = Arc::new(FrameSlot::default());
            let _enter = rt.handle.enter();
            let handle = TileRunner::spawn(
                opener,
                rt.store.clone(),
                health,
                gpu,
                decode,
                rt.env_cpu,
                events,
                None,
                slot.clone(),
                rt.repaint.clone(),
            );
            rt.tiles.playback = Some(PlaybackTile {
                device,
                handle: Arc::new(handle),
                slot,
            });
        }
        Effect::PlaybackStop => rt.tiles.stop_playback(),
        Effect::PlaybackRetry => {
            if let Some(pb) = &rt.tiles.playback {
                pb.handle.retry();
            }
        }
        Effect::SetVerificationCode(id, secret) => {
            for b in rt.bridges.values() {
                b.provider.add_redacted_secret(&secret);
            }
            let mut refs = vec![device_key_ref(&id)];
            if let Some(serial) = rt.tiles.serial(&id) {
                for (_, dev) in rt.tiles.cloud.all() {
                    if dev.id() != &id
                        && dev
                            .info()
                            .serial
                            .as_deref()
                            .is_some_and(|s| serials_match(s, &serial))
                    {
                        refs.push(device_key_ref(dev.id()));
                    }
                }
            }
            let store = rt.store.clone();
            let live_handle = rt.tiles.handles.get(&id).cloned();
            let pb_handle = rt
                .tiles
                .playback
                .as_ref()
                .filter(|pb| pb.device == id)
                .map(|pb| pb.handle.clone());
            let secret_for_err = secret.clone();
            rt.handle.spawn(async move {
                let saved = tokio::task::spawn_blocking(move || {
                    for r in &refs {
                        store.set(r, &secret)?;
                    }
                    Ok::<(), SecretError>(())
                })
                .await;
                match saved {
                    Ok(Ok(())) => {
                        n.banner(BannerKind::Info, i18n::verify_code_saved());
                        if let Some(h) = live_handle {
                            h.retry();
                        }
                        if let Some(h) = pb_handle {
                            h.retry();
                        }
                    }
                    _ => {
                        n.banner(BannerKind::Warning, i18n::verify_code_ephemeral());
                        n.send(Msg::EphemeralSecret(id, secret_for_err));
                        if let Some(h) = pb_handle {
                            h.retry();
                        }
                    }
                }
            });
        }
    }
}

/// Resolves the device that serves playback for `id`, along with that target device's id.
fn playback_device_of(
    id: &DeviceId,
    tiles: &Tiles,
    bridges: &BTreeMap<String, BridgeRt>,
) -> Option<(Arc<TileDevice>, DeviceId)> {
    if let Some(dev) = tiles.devices.get(id)
        && dev.cached().is_some_and(|d| d.playback().is_some())
    {
        return Some((dev.clone(), id.clone()));
    }
    if let Some(rest) = id.as_str().strip_prefix("bridge:") {
        if let Some(dev) = tiles.cloud.find(id) {
            return dev
                .playback()
                .is_some()
                .then(|| (TileDevice::ready(dev), id.clone()));
        }
        let bridge_id = rest.split_once(':')?.0;
        let b = bridges.get(bridge_id)?;
        return Some((TileDevice::lazy(id.clone(), b.provider.clone()), id.clone()));
    }
    let serial = tiles.serial(id)?;
    let cloud_id = match_cloud_playback_by_serial(&serial, &tiles.cloud.playback_candidates())?;
    let cloud_dev = tiles.cloud.find(&cloud_id)?;
    Some((TileDevice::ready(cloud_dev), cloud_id))
}

fn provider_channels_for(
    rt: &Runtime,
    target_id: &DeviceId,
) -> (
    watch::Receiver<ProviderHealth>,
    broadcast::Receiver<ProviderEvent>,
) {
    if let Some(b) = target_id
        .as_str()
        .strip_prefix("bridge:")
        .and_then(|rest| rest.split_once(':'))
        .and_then(|(b_id, _)| rt.bridges.get(b_id))
    {
        return (b.health.clone(), b.provider.subscribe());
    }
    (rt.lan_health.subscribe(), rt.lan.subscribe())
}

async fn snapshot(h: &TileHandle, name: &str, dir: &Path) -> Result<PathBuf, Error> {
    let dir = dir.to_path_buf();
    let d = dir.clone();
    tokio::task::spawn_blocking(move || std::fs::create_dir_all(&d))
        .await
        .map_err(|e| Error::Internal(e.to_string()))?
        .map_err(|e| Error::Io(e.kind().to_string()))?;
    h.snapshot(name, &dir).await
}

#[cfg(test)]
mod tests {
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetKey, ProviderId};

    use super::*;

    fn cam(id: DeviceId, provider: &str) -> CameraConfig {
        let mut c = CameraConfig::new(
            id,
            "Front",
            ProviderId::new(provider),
            PresetKey::new("generic"),
            "192.0.2.10",
        );
        c.username = Some("admin".into());
        c.needs_secret = true;
        c
    }

    fn candidate(vendor: &str, serial: Option<&str>, ptz: bool) -> CloudCandidate {
        CloudCandidate {
            id: DeviceId::bridge("ezviz", vendor),
            serial: serial.map(Into::into),
            ptz,
        }
    }

    fn caps(ptz: bool, probed: bool) -> Capabilities {
        Capabilities {
            ptz: ptz.then_some(camdeck_core::caps::PtzCaps {
                continuous: true,
                presets: true,
                absolute: false,
                relative: false,
            }),
            probed_at: probed.then(std::time::SystemTime::now),
            ..Capabilities::default()
        }
    }

    #[test]
    fn match_cloud_by_serial_ignores_case_and_space() {
        let cloud = [
            candidate("A", Some("OTHER"), true),
            candidate("B", Some("Abc123"), true),
        ];
        assert_eq!(
            match_cloud_by_serial("  abc123 ", &cloud),
            Some(DeviceId::bridge("ezviz", "B"))
        );
        assert_eq!(match_cloud_by_serial("nope", &cloud), None);
        assert_eq!(match_cloud_by_serial("", &cloud), None);
    }

    #[test]
    fn serials_match_full_onvif_serial_ending_in_cloud_serial() {
        // Hikvision-family ONVIF reports model + date + short serial; the cloud has the short one.
        assert!(serials_match(
            "CS-H8c-R100-1K3WKFL20000101AAAAZZ0000009",
            "ZZ0000009"
        ));
        assert!(serials_match(
            "ZZ0000009",
            "CS-H8C-R100-1K3WKFL20000101AAAAZZ0000009"
        ));
        // A short tail is too weak to mean the same camera.
        assert!(!serials_match("CS-H8c-R100-1K3WKFL2000AAAA009", "139"));
        assert!(!serials_match("XZZ0000009", "ZZ0000008"));
    }

    #[test]
    fn match_cloud_by_serial_skips_devices_without_ptz() {
        let cloud = [
            candidate("A", Some("ABC123"), false),
            candidate("B", Some("ABC123"), true),
            candidate("C", None, true),
        ];
        assert_eq!(
            match_cloud_by_serial("ABC123", &cloud),
            Some(DeviceId::bridge("ezviz", "B"))
        );
        assert_eq!(match_cloud_by_serial("ABC123", &cloud[..1]), None);
    }

    #[test]
    fn ptz_stop_goes_to_the_device_that_got_the_move() {
        use camdeck_core::traits::PtzVelocity;
        let mv = PtzCmd::Move(PtzVelocity {
            pan: 0.5,
            tilt: 0.0,
            zoom: 0.0,
        });
        let mut pinned = HashMap::new();
        // The move goes to the cloud, then the route flips to the LAN mid-move.
        assert_eq!(pin_ptz(&mut pinned, &1, &mv, Some("cloud")), Some("cloud"));
        assert_eq!(pin_ptz(&mut pinned, &1, &mv, Some("lan")), Some("cloud"));
        assert_eq!(
            pin_ptz(&mut pinned, &1, &PtzCmd::Stop, Some("lan")),
            Some("cloud")
        );
        // Released: the next move follows the current route.
        assert_eq!(pin_ptz(&mut pinned, &1, &mv, Some("lan")), Some("lan"));
        // A stop with no move in flight follows the route.
        assert_eq!(
            pin_ptz(&mut pinned, &2, &PtzCmd::Stop, Some("lan")),
            Some("lan")
        );
        assert!(pin_ptz(&mut pinned, &3, &mv, None::<&str>).is_none());
        assert!(!pinned.contains_key(&3));
    }

    #[test]
    fn ptz_routes_to_cloud_when_onvif_ptz_missing() {
        let cloud = [candidate("B", Some("ABC123"), true)];
        let want = PtzRoute::Cloud(DeviceId::bridge("ezviz", "B"));
        // Probed, no ONVIF PTZ.
        assert_eq!(
            ptz_route(&caps(false, true), false, Some("abc123"), &cloud),
            want
        );
        // Probed, the PTZ step of the probe failed (caps may still claim PTZ).
        assert_eq!(
            ptz_route(&caps(true, true), true, Some("ABC123"), &cloud),
            want
        );
        // No serial match: nothing to fall back to.
        assert_eq!(
            ptz_route(&caps(false, true), false, Some("OTHER"), &cloud),
            PtzRoute::Lan
        );
        assert_eq!(
            ptz_route(&caps(false, true), false, None, &cloud),
            PtzRoute::Lan
        );
        // A cloud device without PTZ is no fallback.
        let no_ptz = [candidate("B", Some("ABC123"), false)];
        assert_eq!(
            ptz_route(&caps(false, true), false, Some("ABC123"), &no_ptz),
            PtzRoute::Lan
        );
    }

    #[test]
    fn ptz_stays_on_lan_when_onvif_ptz_works() {
        let cloud = [candidate("B", Some("ABC123"), true)];
        assert_eq!(
            ptz_route(&caps(true, true), false, Some("ABC123"), &cloud),
            PtzRoute::Lan
        );
        // Not probed yet: the probe decides, no flicker to the cloud meanwhile.
        assert_eq!(
            ptz_route(&caps(false, false), false, Some("ABC123"), &cloud),
            PtzRoute::Lan
        );
    }

    #[test]
    fn lan_configs_never_carry_secret() {
        let lan = DeviceId::lan("6f1c");
        let cams = vec![
            cam(lan.clone(), "lan"),
            cam(DeviceId::bridge("fake", "CAM-0001"), "bridge:fake"),
        ];
        let out = lan_configs(&cams);
        assert_eq!(out.len(), 1, "only LAN cameras");
        let c = &out[0];
        assert_eq!(c.id, lan);
        assert!(c.spec.secret.is_none());
        assert!(c.needs_secret);
        assert_eq!(c.spec.host, "192.0.2.10");
        assert_eq!(c.spec.username.as_deref(), Some("admin"));
        assert_eq!(c.spec.rtsp_port, 554);
    }

    /// Regression (T24): the UI thread is not a tokio thread, and `DeviceManager::new` needs
    /// a runtime context. Without a D3D11 device the manager falls back to the CPU path
    /// instead of failing, so this runs on any machine.
    #[test]
    fn ensure_gpu_works_outside_the_runtime() {
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime");
        let home = tempfile::tempdir().expect("tempdir");
        let dir = DataDir::resolve(Some(home.path().as_os_str().to_owned()), home.path());
        let store: Arc<dyn SecretStore> =
            Arc::new(camdeck_core::secret::InMemorySecretStore::new());
        let lan = Arc::new(LanProvider::new(store.clone(), None));
        let mut rt = Runtime::new(
            tokio.handle().clone(),
            Arc::new(ConfigStore::new(dir)),
            store,
            lan,
            home.path().join("bridges"),
        );
        rt.env_cpu = false; // scripts/env.ps1 forces CPU for the suite
        assert!(tokio::runtime::Handle::try_current().is_err());
        assert!(rt.ensure_gpu(DecodeMode::Auto).is_some());
        assert!(rt.ensure_gpu(DecodeMode::Cpu).is_none());
    }

    /// Regression: the runner dropping its sender must not swallow the final view.
    #[test]
    fn drain_updates_keeps_the_final_view_of_a_closed_runner() {
        let id = DeviceId::lan("6f1c");
        let (tx, rx) = watch::channel(TileView {
            state: StateKind::Opening,
            path: None,
            hint: None,
            stream: StreamId::Main,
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

    /// Bridges that ignore `shutdown` until their grace period runs out stop together.
    #[tokio::test(start_paused = true)]
    async fn bridges_shut_down_concurrently() {
        let grace = Duration::from_secs(3);
        let slow = (0..4).map(|_| tokio::time::sleep(grace));
        let start = tokio::time::Instant::now();
        shutdown_all(slow, SHUTDOWN_TIMEOUT).await;
        assert_eq!(start.elapsed(), grace, "one grace period, not four");

        let hung = (0..4).map(|_| std::future::pending::<()>());
        let start = tokio::time::Instant::now();
        shutdown_all(hung, SHUTDOWN_TIMEOUT).await;
        assert_eq!(
            start.elapsed(),
            SHUTDOWN_TIMEOUT,
            "bounded by one overall timeout"
        );
    }

    #[test]
    fn config_accounts_roundtrip() {
        let home = tempfile::tempdir().expect("tempdir");
        let dir = DataDir::resolve(Some(home.path().as_os_str().to_owned()), home.path());
        let store = Arc::new(ConfigStore::new(dir));
        let accounts = ConfigAccounts(store.clone());
        assert!(accounts.accounts("fake").is_empty());

        let meta = BridgeAccountMeta {
            account_id: "acc-1".into(),
            display_name: "Fake user".into(),
            credential_refs: vec!["bridge/fake/acc-1/token".into()],
        };
        accounts.save_account("fake", meta.clone()).expect("save");
        assert_eq!(accounts.accounts("fake"), vec![meta.clone()]);

        let renamed = BridgeAccountMeta {
            display_name: String::new(),
            ..meta.clone()
        };
        accounts
            .save_account("fake", renamed.clone())
            .expect("replace");
        assert_eq!(accounts.accounts("fake"), vec![renamed]);
        let on_disk = store.load_config().value;
        assert_eq!(on_disk.bridges["fake"].accounts[0].display_name, None);

        accounts.remove_account("fake", "acc-1").expect("remove");
        assert!(accounts.accounts("fake").is_empty());
        assert!(accounts.accounts("other").is_empty());
    }

    #[test]
    fn playback_route_matches_cloud_twin_or_reports_unsupported() {
        let with_pb = [PlaybackCandidate {
            id: DeviceId::bridge("ezviz", "CAM1"),
            serial: Some("ZZ0000009".into()),
            playback: true,
        }];
        let without_pb = [PlaybackCandidate {
            id: DeviceId::bridge("ezviz", "CAM1"),
            serial: Some("ZZ0000009".into()),
            playback: false,
        }];

        // Own playback wins even without cloud candidates.
        assert_eq!(playback_route(true, None, &[]), Some(PlaybackRoute::Own));
        // LAN camera with matching cloud twin that has playback routes to cloud.
        assert_eq!(
            playback_route(
                false,
                Some("CS-H8c-R100-1K3WKFL20000101AAAAZZ0000009"),
                &with_pb
            ),
            Some(PlaybackRoute::Cloud(DeviceId::bridge("ezviz", "CAM1")))
        );
        // Cloud twin without playback capability is unsupported.
        assert_eq!(playback_route(false, Some("ZZ0000009"), &without_pb), None);
        // Pure LAN camera with no matching cloud twin is unsupported.
        assert_eq!(playback_route(false, Some("OTHER12345"), &with_pb), None);
        assert_eq!(playback_route(false, None, &with_pb), None);
    }
}

#[cfg(test)]
mod ptz_login_tests {
    use std::sync::mpsc;

    use camdeck_bridge::proto::methods::LoginField;
    use camdeck_core::caps::{DeviceInfo, PtzCaps};
    use camdeck_core::ids::PresetId;
    use camdeck_core::traits::{Ptz, PtzVelocity};

    use super::*;

    /// A PTZ camera that records the timeout of every continuous move.
    struct FakePtz {
        id: DeviceId,
        presets: bool,
        timeouts: Mutex<Vec<Duration>>,
    }

    impl FakePtz {
        fn new(presets: bool) -> Arc<FakePtz> {
            Arc::new(FakePtz {
                id: DeviceId::new("lan:fake-ptz"),
                presets,
                timeouts: Mutex::new(Vec::new()),
            })
        }
    }

    impl Device for FakePtz {
        fn id(&self) -> &DeviceId {
            &self.id
        }
        fn info(&self) -> DeviceInfo {
            DeviceInfo {
                name: "Fake".into(),
                manufacturer: None,
                model: None,
                firmware: None,
                serial: None,
                online: true,
            }
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                ptz: Some(PtzCaps {
                    continuous: true,
                    presets: self.presets,
                    ..PtzCaps::default()
                }),
                ..Capabilities::default()
            }
        }
        fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
            Box::pin(async move { Ok(self.capabilities()) })
        }
        fn ptz(&self) -> Option<&dyn Ptz> {
            Some(self)
        }
    }

    impl Ptz for FakePtz {
        fn continuous_move(
            &self,
            _v: PtzVelocity,
            timeout: Duration,
        ) -> BoxFuture<'_, Result<(), Error>> {
            lock(&self.timeouts).push(timeout);
            Box::pin(async { Ok(()) })
        }
        fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
            Box::pin(async {
                Ok(vec![Preset {
                    id: PresetId::new("1"),
                    name: "Cổng".into(),
                }])
            })
        }
        fn goto_preset<'a>(&'a self, _id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(f)
    }

    #[test]
    fn ptz_timeout_is_one_second() {
        assert_eq!(PTZ_TIMEOUT, Duration::from_secs(1));
        let cam = FakePtz::new(false);
        let v = PtzVelocity {
            pan: 0.5,
            tilt: 0.0,
            zoom: 0.0,
        };
        block_on(ptz(TileDevice::ready(cam.clone()), PtzCmd::Move(v)));
        assert_eq!(*lock(&cam.timeouts), vec![Duration::from_secs(1)]);
    }

    #[test]
    fn presets_fetched_only_with_capability() {
        let with = block_on(fetch_presets(TileDevice::ready(FakePtz::new(true))));
        assert_eq!(with.map(|l| l.len()), Some(1));
        let without = block_on(fetch_presets(TileDevice::ready(FakePtz::new(false))));
        assert!(without.is_none());
    }

    #[test]
    fn lan_tile_probes_until_ptz_is_detected() {
        let fresh = Capabilities::default();
        assert!(needs_probe(&fresh, false), "never probed");
        let probed = Capabilities {
            probed_at: Some(std::time::SystemTime::now()),
            ..Capabilities::default()
        };
        assert!(!needs_probe(&probed, false), "probed and PTZ step fine");
        assert!(
            needs_probe(&probed, true),
            "the PTZ part of the probe failed"
        );
    }

    fn user_input(login_id: &str) -> LoginStep {
        LoginStep::UserInput {
            login_id: login_id.into(),
            fields: vec![LoginField {
                name: "password".into(),
                label: "Mật khẩu".into(),
                kind: FieldKind::Secret,
            }],
            error: None,
        }
    }

    #[test]
    fn login_step_is_shared_with_the_dialog() {
        let maps = LoginMaps {
            pending: Arc::new(Mutex::new(HashMap::new())),
            steps: Arc::new(Mutex::new(HashMap::new())),
        };
        let (tx, rx) = mpsc::channel();
        let n = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        on_login_step(&maps, "fake", Ok(user_input("L1")), &n);
        assert!(matches!(
            lock(&maps.steps).get("fake"),
            Some(LoginStep::UserInput { login_id, .. }) if login_id == "L1"
        ));
        assert!(lock(&maps.pending).contains_key("fake"));

        let done = LoginStep::Complete {
            login_id: "L1".into(),
            account_id: "acc-1".into(),
            display_name: None,
            credentials: Default::default(),
        };
        on_login_step(&maps, "fake", Ok(done), &n);
        assert!(lock(&maps.steps).is_empty());
        assert!(lock(&maps.pending).is_empty());
        let msgs: Vec<Msg> = rx.try_iter().collect();
        assert!(msgs.iter().any(|m| matches!(m, Msg::CloseDialog)));
    }
}
