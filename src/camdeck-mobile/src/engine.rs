//! The engine the Android and iOS shells drive over UniFFI.
//!
//! Calls are synchronous: each one drives a future on the engine's tokio runtime with
//! `Handle::block_on` from the foreign thread. Listener callbacks never run on that thread or on
//! a runtime worker. One dedicated thread delivers them in order, so a slow shell cannot stall
//! probes and a callback may call back into the engine.

use std::collections::HashMap;
use std::ffi::OsString;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, Once, Weak};
use std::time::{Duration, Instant, SystemTime};

use camdeck_bridge::host::spawner::Spawner;
use camdeck_config::model::{CameraConfig, Config};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::caps::{DeviceInfo, StreamId};
use camdeck_core::error::{Error, MediaError};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::{MAX_SECRET_BYTES, SecretStore, SecretString};
use camdeck_core::sync::lock;
use camdeck_core::traits::{
    AlarmEvent, Device, DeviceSpec, Discovery, Provider, ProviderEvent, PtzVelocity,
};
use camdeck_lan::device::LanDevice;
use camdeck_lan::discovery::{Targets, WsDiscovery};
use camdeck_lan::provider::{LanDeviceConfig, LanProvider};
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinSet;

use crate::cloud::{Cloud, CloudCamera, embedded_spawner};
use crate::error::{EngineError, scrub_detail};
use crate::live::{self, Connect, Connected, LiveStream, Phase};
use crate::notifications::{NotificationStore, item_from_alarm};
use crate::tile::{Reach, TileState};
use crate::types::{
    CameraInfo, CameraSource, CloudAccountInfo, CloudBrand, CloudSignInInput, CloudSignInResult,
    DiscoveredCamera, EngineListener, LanCameraInput, LiveQuality, NotificationItem, StreamEnd,
    VideoSink,
};
use crate::vault::{SecretVault, VaultStore};

/// How often the background task probes every camera again.
const PROBE_INTERVAL: Duration = Duration::from_secs(30);
/// An offline camera is probed again before a snapshot or PTZ call when its last probe is older.
const OFFLINE_REPROBE_AFTER: Duration = Duration::from_secs(15);
/// How long a camera stays offline after its first failed stream. Each further failure in a
/// row doubles it, up to `RETRY_MAX`.
const RETRY_BASE: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(300);
/// How long a tile shows the alarm state after an alarm.
const ALARM_WINDOW: Duration = Duration::from_secs(30);
/// Device-side safety net for a PTZ move; the shell always follows with `ptz_stop`.
const PTZ_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound for one snapshot or PTZ request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_NAME_CHARS: usize = 100;
const MIN_DISCOVERY_MS: u32 = 200;
const MAX_DISCOVERY_MS: u32 = 30_000;
const GENERIC_PRESET: &str = "generic";

/// Installs `ring` as the rustls process default once (ADR-0043). A provider the host process
/// installed first is left alone.
fn install_tls_provider() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// What the dispatcher thread hands to the shell's listener.
enum Event {
    CamerasChanged,
    TileState {
        camera_id: String,
        state: TileState,
        detail: Option<String>,
    },
    Notification(NotificationItem),
}

/// Per-camera runtime state; nothing here is persisted.
struct CamState {
    reach: Reach,
    alarm_until: Option<Instant>,
    /// The last tile state sent to the listener, so only changes are reported.
    last: Option<TileState>,
    /// Serialises probes of one camera.
    probe: Arc<AsyncMutex<()>>,
    /// What the running live stream, if any, says about the tile.
    live: Option<LiveMark>,
    /// Numbers the streams of this camera, so a late report of an old one is ignored.
    next_live: u64,
    /// Streams that failed in a row; a stream that goes live starts the count again.
    stream_failures: u32,
    /// Until then a failed camera stays offline whatever a probe finds, so the shells are not
    /// asked to open a stream that has just failed.
    hold_until: Option<Instant>,
    /// The camera refused the login. Nothing retries it (a wrong password repeated can lock
    /// the camera out) until it is changed or removed.
    auth_locked: bool,
}

/// How long a camera is held offline after `failures` failed streams in a row.
fn retry_delay(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(8);
    RETRY_BASE.saturating_mul(1 << doublings).min(RETRY_MAX)
}

#[derive(Clone, Copy)]
struct LiveMark {
    generation: u64,
    state: TileState,
}

impl CamState {
    fn new() -> Self {
        Self {
            reach: Reach::Probing,
            alarm_until: None,
            last: None,
            probe: Arc::new(AsyncMutex::new(())),
            live: None,
            next_live: 0,
            stream_failures: 0,
            hold_until: None,
            auth_locked: false,
        }
    }

    fn held(&self) -> bool {
        self.hold_until.is_some_and(|t| t > Instant::now())
    }
}

/// How the engine is wired. Tests swap discovery and switch background probing off.
pub(crate) struct Options {
    pub discovery: Option<Arc<dyn Discovery>>,
    pub auto_probe: bool,
    /// How the cloud bridges run; `None` links the real ones in.
    pub spawner: Option<Arc<dyn Spawner>>,
}

type SharedListener = Arc<Mutex<Option<Arc<dyn EngineListener>>>>;

/// State shared between the `Engine`, its tasks and the dispatcher thread.
struct Shared {
    provider: LanProvider,
    store: Arc<ConfigStore>,
    secrets: Arc<dyn SecretStore>,
    cloud: Cloud,
    discovery: Option<Arc<dyn Discovery>>,
    auto_probe: bool,
    states: Mutex<HashMap<DeviceId, CamState>>,
    notifications: NotificationStore,
    listener: SharedListener,
    events: Mutex<Option<Sender<Event>>>,
    closed: AtomicBool,
}

impl Shared {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn emit(&self, event: Event) {
        if self.is_closed() {
            return;
        }
        if let Some(tx) = lock(&self.events).as_ref() {
            // The receiver only goes away at shutdown.
            let _ = tx.send(event);
        }
    }

    fn devices(&self) -> Vec<Arc<LanDevice>> {
        self.provider
            .configs()
            .iter()
            .filter_map(|c| self.provider.device(&c.id))
            .collect()
    }

    /// Starts tracking a camera. Its first tile state is recorded without a callback because
    /// the shell reads it from `cameras()`.
    fn register(&self, dev: &LanDevice) {
        lock(&self.states).insert(dev.id().clone(), CamState::new());
        let tile = self.tile_state(dev);
        if let Some(state) = lock(&self.states).get_mut(dev.id()) {
            state.last = Some(tile);
        }
    }

    fn probe_lock(&self, id: &DeviceId) -> Arc<AsyncMutex<()>> {
        lock(&self.states)
            .entry(id.clone())
            .or_insert_with(CamState::new)
            .probe
            .clone()
    }

    /// The tile state now: the alarm window, then a running stream, then reachability.
    fn tile(&self, id: &DeviceId, needs_secret: bool) -> TileState {
        let (reach, alarm, live) =
            lock(&self.states)
                .get(id)
                .map_or((Reach::Probing, false, None), |s| {
                    (
                        s.reach,
                        s.alarm_until.is_some_and(|t| t > Instant::now()),
                        s.live.map(|l| l.state),
                    )
                });
        if alarm {
            return TileState::Alarm;
        }
        live.unwrap_or_else(|| TileState::of(Some(reach.view(needs_secret)), false))
    }

    fn tile_state(&self, dev: &LanDevice) -> TileState {
        self.tile(dev.id(), dev.needs_secret())
    }

    /// Sends `on_tile_state` when the tile state differs from the last one reported.
    fn refresh_tile(&self, id: &DeviceId, detail: Option<String>) {
        let needs_secret = self.provider.device(id).is_some_and(|d| d.needs_secret());
        let tile = self.tile(id, needs_secret);
        let changed = {
            let mut states = lock(&self.states);
            let Some(state) = states.get_mut(id) else {
                return;
            };
            let changed = state.last != Some(tile);
            state.last = Some(tile);
            changed
        };
        if changed {
            self.emit(Event::TileState {
                camera_id: id.to_string(),
                state: tile,
                detail,
            });
        }
    }

    /// Records what a probe found. A refused login and a failed stream outrank a probe that
    /// merely reaches the camera or leaves the question open, until the hold runs out.
    fn set_probed(&self, id: &DeviceId, found: Reach, detail: Option<String>) {
        if let Some(state) = lock(&self.states).get_mut(id) {
            state.reach = if state.auth_locked {
                Reach::AuthFailed
            } else if matches!(found, Reach::Online | Reach::Probing) && state.held() {
                Reach::Offline
            } else {
                found
            };
        }
        self.refresh_tile(id, detail);
    }

    /// Forgets failures and holds, as after a change to the camera, and looks again.
    fn reset_reach(&self, id: &DeviceId) {
        if let Some(state) = lock(&self.states).get_mut(id) {
            state.stream_failures = 0;
            state.hold_until = None;
            state.auth_locked = false;
            state.reach = Reach::Probing;
        }
        self.refresh_tile(id, None);
    }

    fn auth_locked(&self, id: &DeviceId) -> bool {
        lock(&self.states).get(id).is_some_and(|s| s.auth_locked)
    }

    fn camera_info(&self, dev: &LanDevice) -> CameraInfo {
        let caps = dev.capabilities();
        CameraInfo {
            id: dev.id().to_string(),
            name: dev.spec().name,
            source: CameraSource::Lan,
            model: model_label(&dev.info()),
            state: self.tile_state(dev),
            has_ptz: caps.ptz.is_some(),
            has_live: caps.live.is_some_and(|l| !l.streams.is_empty()),
        }
    }

    fn cloud_info(&self, c: &CloudCamera) -> CameraInfo {
        CameraInfo {
            id: c.id.to_string(),
            name: c.name.clone(),
            source: match c.brand {
                CloudBrand::Ezviz => CameraSource::Ezviz,
                CloudBrand::Imou => CameraSource::Imou,
            },
            model: c.model.clone(),
            state: self.tile(&c.id, false),
            has_ptz: c.has_ptz,
            has_live: c.has_live,
        }
    }

    /// Brings the per-camera state of the cloud cameras in line with the bridge lists and
    /// returns the list. Tile changes are reported; a camera seen for the first time is not.
    fn sync_cloud(&self) -> Vec<CloudCamera> {
        let cams = self.cloud.cameras();
        let lan: Vec<DeviceId> = self.provider.configs().into_iter().map(|c| c.id).collect();
        let mut changes = Vec::new();
        {
            let mut states = lock(&self.states);
            states.retain(|id, _| lan.contains(id) || cams.iter().any(|c| &c.id == id));
            for cam in &cams {
                let state = states.entry(cam.id.clone()).or_insert_with(CamState::new);
                state.reach = if cam.online {
                    Reach::Online
                } else {
                    Reach::Offline
                };
            }
        }
        for cam in &cams {
            let tile = self.tile(&cam.id, false);
            let mut states = lock(&self.states);
            if let Some(state) = states.get_mut(&cam.id) {
                let was = state.last.replace(tile);
                if was.is_some_and(|w| w != tile) {
                    changes.push((cam.id.to_string(), tile));
                }
            }
        }
        for (camera_id, state) in changes {
            self.emit(Event::TileState {
                camera_id,
                state,
                detail: None,
            });
        }
        cams
    }

    /// Marks a stream as connecting and returns its number.
    fn begin_live(&self, id: &DeviceId) -> u64 {
        let generation = {
            let mut states = lock(&self.states);
            let state = states.entry(id.clone()).or_insert_with(CamState::new);
            state.next_live += 1;
            let generation = state.next_live;
            state.live = Some(LiveMark {
                generation,
                state: TileState::Connecting,
            });
            generation
        };
        self.refresh_tile(id, None);
        generation
    }

    /// Applies what stream number `generation` reports. A stream that has been replaced is
    /// ignored.
    fn live_phase(&self, id: &DeviceId, generation: u64, phase: Phase) {
        let detail = {
            let mut states = lock(&self.states);
            let Some(state) = states.get_mut(id) else {
                return;
            };
            if state.live.is_none_or(|l| l.generation != generation) {
                return;
            }
            match phase {
                Phase::Live => {
                    state.live = Some(LiveMark {
                        generation,
                        state: TileState::Live,
                    });
                    state.stream_failures = 0;
                    state.hold_until = None;
                    None
                }
                Phase::Ended(end) => {
                    state.live = None;
                    match end {
                        StreamEnd::Stopped | StreamEnd::Unsupported => None,
                        StreamEnd::AuthFailed => {
                            state.reach = Reach::AuthFailed;
                            state.auth_locked = true;
                            Some("auth failed".to_owned())
                        }
                        StreamEnd::Offline | StreamEnd::Error => {
                            state.reach = Reach::Offline;
                            state.stream_failures = state.stream_failures.saturating_add(1);
                            state.hold_until =
                                Some(Instant::now() + retry_delay(state.stream_failures));
                            Some("stream ended".to_owned())
                        }
                    }
                }
            }
        };
        self.refresh_tile(id, detail);
    }

    /// Probes the camera and records the outcome. The caller holds the probe lock.
    async fn probe_locked(&self, dev: &LanDevice) -> Result<(), Error> {
        let result = dev.probe().await;
        match &result {
            Ok(_) if dev.info().online => self.set_probed(dev.id(), Reach::Online, None),
            // ONVIF is silent, but explicit RTSP paths can still stream (an RTSP-only
            // camera). The live stream decides, as on the desktop; a stream that failed
            // keeps the camera offline for a while (see `set_probed`).
            Ok(_) if has_explicit_rtsp(dev) => self.set_probed(dev.id(), Reach::Probing, None),
            Ok(_) => self.set_probed(dev.id(), Reach::Offline, None),
            Err(Error::Auth { .. }) => {
                if let Some(state) = lock(&self.states).get_mut(dev.id()) {
                    state.auth_locked = true;
                }
                self.set_probed(dev.id(), Reach::AuthFailed, Some("auth failed".into()));
            }
            Err(e) => self.set_probed(dev.id(), Reach::Offline, Some(scrub_detail(&e.to_string()))),
        }
        result.map(|_| ())
    }

    async fn probe_now(&self, id: &DeviceId) {
        let Some(dev) = self.provider.device(id) else {
            return;
        };
        if self.auth_locked(id) {
            return;
        }
        let probe = self.probe_lock(id);
        let _guard = probe.lock().await;
        // The outcome is recorded in the tile state.
        let _ = self.probe_locked(&dev).await;
    }

    /// The camera, probed when it has never been or has been offline for a while. Errors when
    /// it still cannot be reached. A camera with explicit RTSP paths is not unreachable just
    /// because ONVIF is silent, as for live; what it then lacks reads `Unsupported`.
    async fn ensure_probed(&self, id: &DeviceId) -> Result<Arc<LanDevice>, EngineError> {
        let dev = self.provider.device(id).ok_or(EngineError::NotFound)?;
        if self.auth_locked(id) {
            return Err(EngineError::AuthFailed);
        }
        let probe = self.probe_lock(id);
        let _guard = probe.lock().await;
        if is_stale(&dev) {
            self.probe_locked(&dev).await?;
        }
        if dev.needs_secret() {
            return Err(EngineError::AuthFailed);
        }
        if !dev.info().online && !has_explicit_rtsp(&dev) {
            return Err(EngineError::Unreachable);
        }
        Ok(dev)
    }

    /// Adds an alarm to the notification centre, tells the listener and lights the tile.
    fn record_alarm(self: &Arc<Self>, alarm: &AlarmEvent, handle: &Handle) {
        let name = self
            .provider
            .device(&alarm.device_id)
            .map(|d| d.spec().name)
            .or_else(|| {
                self.cloud
                    .cameras()
                    .into_iter()
                    .find(|c| c.id == alarm.device_id)
                    .map(|c| c.name)
            })
            .unwrap_or_else(|| alarm.device_id.to_string());
        let item = item_from_alarm(alarm, name);
        if !self.notifications.push(item.clone()) {
            return;
        }
        self.emit(Event::Notification(item));
        let id = alarm.device_id.clone();
        if let Some(state) = lock(&self.states).get_mut(&id) {
            state.alarm_until = Some(Instant::now() + ALARM_WINDOW);
        }
        self.refresh_tile(&id, None);
        let shared = self.clone();
        handle.spawn(async move {
            tokio::time::sleep(ALARM_WINDOW + Duration::from_millis(50)).await;
            shared.refresh_tile(&id, None);
        });
    }
}

/// Whether the user gave an RTSP path, so live does not depend on ONVIF.
fn has_explicit_rtsp(dev: &LanDevice) -> bool {
    let spec = dev.spec();
    [spec.main_path, spec.sub_path]
        .iter()
        .flatten()
        .any(|p| !p.trim().is_empty())
}

fn is_stale(dev: &LanDevice) -> bool {
    let Some(at) = dev.capabilities().probed_at else {
        return true;
    };
    !dev.info().online
        && SystemTime::now()
            .duration_since(at)
            .map_or(true, |age| age > OFFLINE_REPROBE_AFTER)
}

/// "Manufacturer model" when the camera told us, else the protocol name. Never a serial or IP.
fn model_label(info: &DeviceInfo) -> String {
    model_text(info).unwrap_or_else(|| "ONVIF".to_owned())
}

/// "Manufacturer model" when the device told us. Never a serial or IP.
pub(crate) fn model_text(info: &DeviceInfo) -> Option<String> {
    let clean = |s: &Option<String>| {
        s.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    match (clean(&info.manufacturer), clean(&info.model)) {
        (Some(maker), Some(model)) if model.starts_with(&maker) => Some(model),
        (Some(maker), Some(model)) => Some(format!("{maker} {model}")),
        (Some(one), None) | (None, Some(one)) => Some(one),
        (None, None) => None,
    }
}

/// How a failure to open a stream reads to the shell.
fn end_of(e: &Error) -> StreamEnd {
    match e {
        Error::Auth { .. } => StreamEnd::AuthFailed,
        Error::Offline { .. } | Error::Timeout => StreamEnd::Offline,
        Error::NotSupported { .. } | Error::Media(MediaError::Unsupported) => {
            StreamEnd::Unsupported
        }
        Error::Media(MediaError::RtspStatus(401 | 403)) => StreamEnd::AuthFailed,
        _ => StreamEnd::Error,
    }
}

fn invalid(field: &str) -> EngineError {
    EngineError::InvalidInput {
        field: field.to_owned(),
    }
}

fn closed_error() -> EngineError {
    EngineError::internal("engine is shut down")
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn valid_name(name: &str) -> Result<String, EngineError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(invalid("name"));
    }
    Ok(name.to_owned())
}

/// A host that cannot change the meaning of a URL (the same rule `camdeck-lan` applies).
fn valid_host(host: &str) -> Result<String, EngineError> {
    let host = host.trim();
    if host.is_empty()
        || host.contains(['@', '/', '?', '#', '\\'])
        || host.contains(char::is_whitespace)
    {
        return Err(invalid("host"));
    }
    Ok(host.to_owned())
}

fn spec_from_input(input: LanCameraInput) -> Result<DeviceSpec, EngineError> {
    let name = valid_name(&input.name)?;
    let host = valid_host(&input.host)?;
    if input.rtsp_port == 0 {
        return Err(invalid("rtsp_port"));
    }
    if input.onvif_port == 0 {
        return Err(invalid("onvif_port"));
    }
    let secret = match input.password.filter(|p| !p.is_empty()) {
        Some(p) if p.len() > MAX_SECRET_BYTES => return Err(invalid("password")),
        Some(p) => Some(SecretString::from(p)),
        None => None,
    };
    Ok(DeviceSpec {
        name,
        host,
        rtsp_port: input.rtsp_port,
        onvif_port: input.onvif_port,
        username: non_empty(input.username),
        preset: PresetKey::new(GENERIC_PRESET),
        main_path: non_empty(input.main_path),
        sub_path: non_empty(input.sub_path),
        secret,
    })
}

fn camera_config(c: &LanDeviceConfig) -> CameraConfig {
    CameraConfig {
        id: c.id.clone(),
        name: c.spec.name.clone(),
        provider: ProviderId::lan(),
        preset: c.spec.preset.clone(),
        host: c.spec.host.clone(),
        rtsp_port: c.spec.rtsp_port,
        onvif_port: c.spec.onvif_port,
        username: c.spec.username.clone(),
        main_path: c.spec.main_path.clone(),
        sub_path: c.spec.sub_path.clone(),
        needs_secret: c.needs_secret,
        group: String::new(),
    }
}

fn lan_config(c: &CameraConfig) -> LanDeviceConfig {
    LanDeviceConfig {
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
    }
}

/// Runs a device request with a time limit; a timeout counts as unreachable.
async fn timed<T>(fut: impl Future<Output = Result<T, Error>>) -> Result<T, EngineError> {
    match tokio::time::timeout(REQUEST_TIMEOUT, fut).await {
        Ok(r) => r.map_err(EngineError::from),
        Err(_) => Err(EngineError::Unreachable),
    }
}

/// Delivers listener callbacks in order on their own thread. A panic in the shell's callback is
/// caught so it cannot kill the thread.
fn spawn_dispatcher(
    rx: Receiver<Event>,
    listener: SharedListener,
    shared: Weak<Shared>,
) -> Result<(), EngineError> {
    std::thread::Builder::new()
        .name("camdeck-events".into())
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                if shared.upgrade().is_none_or(|s| s.is_closed()) {
                    continue;
                }
                let Some(l) = lock(&listener).clone() else {
                    continue;
                };
                let delivered = catch_unwind(AssertUnwindSafe(|| match event {
                    Event::CamerasChanged => l.on_cameras_changed(),
                    Event::TileState {
                        camera_id,
                        state,
                        detail,
                    } => l.on_tile_state(camera_id, state, detail),
                    Event::Notification(item) => l.on_notification(item),
                }));
                if delivered.is_err() {
                    tracing::warn!("a listener callback panicked");
                }
            }
        })
        .map(|_| ())
        .map_err(|e| EngineError::internal(format!("cannot start the event thread: {e}")))
}

fn spawn_alarm_task(shared: &Arc<Shared>, handle: &Handle) {
    let mut rx = shared.provider.subscribe();
    let shared = shared.clone();
    let task_handle = handle.clone();
    handle.spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match rx.recv().await {
                Ok(ProviderEvent::Alarm(alarm)) => shared.record_alarm(&alarm, &task_handle),
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            }
        }
    });
}

fn spawn_probe_task(shared: &Arc<Shared>, handle: &Handle) {
    let shared = shared.clone();
    handle.spawn(async move {
        loop {
            let mut probes = JoinSet::new();
            for dev in shared.devices() {
                let shared = shared.clone();
                let id = dev.id().clone();
                probes.spawn(async move { shared.probe_now(&id).await });
            }
            while probes.join_next().await.is_some() {}
            tokio::time::sleep(PROBE_INTERVAL).await;
        }
    });
}

/// The engine object the shells hold.
#[derive(uniffi::Object)]
pub struct Engine {
    shared: Arc<Shared>,
    handle: Handle,
    runtime: Mutex<Option<Runtime>>,
}

impl Engine {
    /// The wiring behind `new`. Tests pass a fake discovery and switch probing off.
    pub(crate) fn with_parts(
        data_dir: &str,
        vault: Arc<dyn SecretVault>,
        options: Options,
    ) -> Result<Arc<Self>, EngineError> {
        install_tls_provider();
        if data_dir.trim().is_empty() {
            return Err(invalid("data_dir"));
        }
        let dir = DataDir::resolve(Some(OsString::from(data_dir)), Path::new(""));
        dir.ensure_writable()
            .map_err(|e| EngineError::internal(e.to_string()))?;
        let store = Arc::new(ConfigStore::new(dir.clone()));
        let outcome = store.load_config();
        for warning in &outcome.warnings {
            tracing::warn!("config: {warning}");
        }

        let secrets: Arc<dyn SecretStore> = Arc::new(VaultStore::new(vault));
        let provider = LanProvider::new(secrets.clone(), options.discovery.clone());
        provider.load(
            outcome
                .value
                .camera
                .iter()
                .filter(|c| c.provider == ProviderId::lan())
                .map(lan_config),
        );

        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("camdeck-engine")
            .enable_all()
            .build()
            .map_err(|e| EngineError::internal(format!("cannot start the runtime: {e}")))?;
        let handle = runtime.handle().clone();

        let listener: SharedListener = Arc::new(Mutex::new(None));
        let (tx, rx) = channel();
        let spawner = options.spawner.unwrap_or_else(embedded_spawner);
        let shared = Arc::new_cyclic(|weak: &Weak<Shared>| {
            let changed: crate::cloud::Changed = {
                let weak = weak.clone();
                Arc::new(move || {
                    if let Some(shared) = weak.upgrade() {
                        shared.emit(Event::CamerasChanged);
                    }
                })
            };
            let on_alarm: crate::cloud::OnAlarm = {
                let weak = weak.clone();
                let handle = handle.clone();
                Arc::new(move |alarm| {
                    if let Some(shared) = weak.upgrade() {
                        shared.record_alarm(&alarm, &handle);
                    }
                })
            };
            let cloud = Cloud::new(
                handle.clone(),
                dir,
                store.clone(),
                secrets.clone(),
                spawner,
                changed,
                on_alarm,
            );
            Shared {
                provider,
                store,
                secrets,
                cloud,
                discovery: options.discovery,
                auto_probe: options.auto_probe,
                states: Mutex::new(HashMap::new()),
                notifications: NotificationStore::default(),
                listener: listener.clone(),
                events: Mutex::new(Some(tx)),
                closed: AtomicBool::new(false),
            }
        });
        spawn_dispatcher(rx, listener, Arc::downgrade(&shared))?;
        for dev in shared.devices() {
            shared.register(&dev);
        }
        spawn_alarm_task(&shared, &handle);
        shared.cloud.start_stored();
        if options.auto_probe {
            spawn_probe_task(&shared, &handle);
        }
        Ok(Arc::new(Self {
            shared,
            handle,
            runtime: Mutex::new(Some(runtime)),
        }))
    }

    /// Drives `fut` on the runtime from the calling (foreign) thread.
    fn block<T>(&self, fut: impl Future<Output = T>) -> Result<T, EngineError> {
        if self.shared.is_closed() {
            return Err(closed_error());
        }
        Ok(self.handle.block_on(fut))
    }

    fn run<T>(&self, fut: impl Future<Output = Result<T, EngineError>>) -> Result<T, EngineError> {
        self.block(fut)?
    }

    fn spawn_probe(&self, id: DeviceId) {
        if !self.shared.auto_probe {
            return;
        }
        let shared = self.shared.clone();
        self.handle
            .spawn(async move { shared.probe_now(&id).await });
    }

    fn save_config(&self, f: impl FnOnce(&mut Config)) -> Result<(), EngineError> {
        self.shared
            .store
            .modify_config(f)
            .map_err(|e| EngineError::internal(e.to_string()))
    }

    fn known(&self, id: &str) -> Result<(DeviceId, Arc<LanDevice>), EngineError> {
        let id = DeviceId::new(id);
        let dev = self
            .shared
            .provider
            .device(&id)
            .ok_or(EngineError::NotFound)?;
        Ok((id, dev))
    }

    fn stop(&self) {
        if self.shared.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        *lock(&self.shared.events) = None;
        *lock(&self.shared.listener) = None;
        self.shared.cloud.stop();
        if let Some(runtime) = lock(&self.runtime).take() {
            // Never joins, so shutdown may be called from a listener callback.
            runtime.shutdown_background();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[uniffi::export]
impl Engine {
    /// `data_dir`: app-private directory (config.toml, logs). `vault`: platform secret store.
    #[uniffi::constructor]
    pub fn new(data_dir: String, vault: Arc<dyn SecretVault>) -> Result<Arc<Self>, EngineError> {
        Self::with_parts(
            &data_dir,
            vault,
            Options {
                discovery: Some(Arc::new(WsDiscovery::new(Targets::Multicast))),
                auto_probe: true,
                spawner: None,
            },
        )
    }

    pub fn set_listener(&self, listener: Arc<dyn EngineListener>) {
        if !self.shared.is_closed() {
            *lock(&self.shared.listener) = Some(listener);
        }
    }

    pub fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    pub fn cameras(&self) -> Vec<CameraInfo> {
        if self.shared.is_closed() {
            return Vec::new();
        }
        let mut out: Vec<CameraInfo> = self
            .shared
            .devices()
            .iter()
            .map(|d| self.shared.camera_info(d))
            .collect();
        out.extend(
            self.shared
                .sync_cloud()
                .iter()
                .map(|c| self.shared.cloud_info(c)),
        );
        out
    }

    /// Returns the new camera id.
    pub fn add_lan_camera(&self, input: LanCameraInput) -> Result<String, EngineError> {
        let spec = spec_from_input(input)?;
        let device = self.run(async {
            self.shared
                .provider
                .add_device(spec)
                .await
                .map_err(EngineError::from)
        })?;
        let id = device.id().clone();
        let config = self
            .shared
            .provider
            .configs()
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| camera_config(&c))
            .ok_or_else(|| EngineError::internal("camera vanished while adding"))?;
        if let Err(e) = self.save_config(|c| c.camera.push(config)) {
            // Keep memory and disk in step: nothing was saved, so nothing stays.
            let _ = self.block(self.shared.provider.remove_device(&id));
            return Err(e);
        }
        let dev = self
            .shared
            .provider
            .device(&id)
            .ok_or(EngineError::NotFound)?;
        self.shared.register(&dev);
        self.spawn_probe(id.clone());
        self.shared.emit(Event::CamerasChanged);
        Ok(id.to_string())
    }

    /// ONVIF WS-Discovery. Returns what answered within `timeout_ms`; failures give an empty list.
    pub fn discover_lan(&self, timeout_ms: u32) -> Vec<DiscoveredCamera> {
        let Some(discovery) = self.shared.discovery.clone() else {
            return Vec::new();
        };
        let timeout = Duration::from_millis(u64::from(
            timeout_ms.clamp(MIN_DISCOVERY_MS, MAX_DISCOVERY_MS),
        ));
        let Ok(found) = self.block(async move { discovery.scan(timeout).await }) else {
            return Vec::new();
        };
        let found = found.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "discovery failed");
            Vec::new()
        });
        let mut out: Vec<DiscoveredCamera> = Vec::new();
        for d in found {
            let Some(host) = d.endpoint.host_str().map(str::to_owned) else {
                continue;
            };
            let onvif_port = d.endpoint.port_or_known_default().unwrap_or(80);
            if out
                .iter()
                .any(|o| o.host == host && o.onvif_port == onvif_port)
            {
                continue;
            }
            let name = non_empty(d.name)
                .or_else(|| match (non_empty(d.manufacturer), non_empty(d.model)) {
                    (Some(a), Some(b)) => Some(format!("{a} {b}")),
                    (a, b) => a.or(b),
                })
                .unwrap_or_else(|| host.clone());
            out.push(DiscoveredCamera {
                host,
                onvif_port,
                name,
            });
        }
        out
    }

    pub fn rename_camera(&self, id: String, name: String) -> Result<(), EngineError> {
        let name = valid_name(&name)?;
        let (id, dev) = self.known(&id)?;
        let old = dev.spec();
        let renamed = DeviceSpec {
            name: name.clone(),
            ..old.clone()
        };
        self.run(async {
            self.shared
                .provider
                .update_device(&id, renamed)
                .await
                .map_err(EngineError::from)
        })?;
        let saved = self.save_config(|c| {
            if let Some(cam) = c.camera.iter_mut().find(|cam| cam.id == id) {
                cam.name = name;
            }
        });
        if let Err(e) = saved {
            let _ = self.block(self.shared.provider.update_device(&id, old));
            return Err(e);
        }
        // An update resets what the engine learned about the camera, so look again.
        self.shared.reset_reach(&id);
        self.spawn_probe(id);
        self.shared.emit(Event::CamerasChanged);
        Ok(())
    }

    pub fn remove_camera(&self, id: String) -> Result<(), EngineError> {
        let (id, _dev) = self.known(&id)?;
        self.save_config(|c| c.camera.retain(|cam| cam.id != id))?;
        self.run(async {
            self.shared
                .provider
                .remove_device(&id)
                .await
                .map_err(EngineError::from)
        })?;
        lock(&self.shared.states).remove(&id);
        self.shared.emit(Event::CamerasChanged);
        Ok(())
    }

    /// Stored cloud accounts with the number of cameras each lists.
    pub fn cloud_accounts(&self) -> Vec<CloudAccountInfo> {
        self.block(self.shared.cloud.accounts()).unwrap_or_default()
    }

    /// EZVIZ and Imou sign-in through the embedded bridge. A bridge that wants an SMS code
    /// answers `NeedsCode`; a captcha picture is not supported yet and gives `Unsupported`.
    pub fn sign_in_cloud(&self, input: CloudSignInInput) -> Result<CloudSignInResult, EngineError> {
        self.run(self.shared.cloud.sign_in(input))
    }

    pub fn submit_cloud_code(
        &self,
        challenge_id: String,
        code: String,
    ) -> Result<CloudSignInResult, EngineError> {
        self.run(self.shared.cloud.submit_code(&challenge_id, &code))
    }

    pub fn remove_cloud_account(&self, account_id: String) -> Result<(), EngineError> {
        self.run(self.shared.cloud.remove_account(&account_id))
    }

    /// Starts a live stream on its own thread. The sink hears `on_format`, then access units,
    /// then `on_end`; `LiveStream::stop` silences it. A camera that cannot stream here (EZVIZ)
    /// is not an error of the call: the sink gets `on_end(Unsupported)`.
    pub fn start_live(
        &self,
        camera_id: String,
        quality: LiveQuality,
        sink: Arc<dyn VideoSink>,
    ) -> Result<Arc<LiveStream>, EngineError> {
        if self.shared.is_closed() {
            return Err(closed_error());
        }
        let id = DeviceId::new(camera_id);
        let device: Arc<dyn Device> = match self.shared.provider.device(&id) {
            Some(lan) => lan,
            None => self.shared.cloud.device(&id).ok_or(EngineError::NotFound)?,
        };
        if device.live().is_none() {
            return Err(EngineError::Unsupported);
        }
        let stream_id = match quality {
            LiveQuality::Sub => StreamId::Sub,
            LiveQuality::Main => StreamId::Main,
        };
        let generation = self.shared.begin_live(&id);
        let secrets = self.shared.secrets.clone();
        let connect: Connect = Box::pin(async move {
            let Some(stream) = device.live() else {
                return Err(StreamEnd::Unsupported);
            };
            let session = match tokio::time::timeout(REQUEST_TIMEOUT, stream.open(stream_id)).await
            {
                Ok(Ok(session)) => session,
                Ok(Err(e)) => return Err(end_of(&e)),
                Err(_) => return Err(StreamEnd::Offline),
            };
            let opened = live::open_source(&session, &*secrets).await;
            let session_id = session.id.clone();
            let closing = device.clone();
            let close: futures::future::BoxFuture<'static, ()> = Box::pin(async move {
                if let Some(stream) = closing.live() {
                    // The session may already be gone.
                    let _ = stream.close(&session_id).await;
                }
            });
            match opened {
                Ok(source) => Ok(Connected {
                    frames: Box::new(source),
                    closer: Some(close),
                }),
                Err(end) => {
                    close.await;
                    Err(end)
                }
            }
        });
        let shared = self.shared.clone();
        let report_id = id.clone();
        let report: live::Report = Arc::new(move |phase| {
            shared.live_phase(&report_id, generation, phase);
        });
        live::spawn(self.handle.clone(), connect, sink, report)
    }

    /// JPEG bytes from the camera's ONVIF snapshot URI.
    pub fn snapshot(&self, camera_id: String) -> Result<Vec<u8>, EngineError> {
        let id = DeviceId::new(camera_id);
        self.run(async {
            let dev = self.shared.ensure_probed(&id).await?;
            let snapshot = Device::snapshot(&*dev).ok_or(EngineError::Unsupported)?;
            let image = timed(snapshot.snapshot(None)).await?;
            Ok(image.bytes)
        })
    }

    /// Speeds in `-1.0..=1.0`. The shell always follows with `ptz_stop`.
    pub fn ptz_move(
        &self,
        camera_id: String,
        pan: f32,
        tilt: f32,
        zoom: f32,
    ) -> Result<(), EngineError> {
        let id = DeviceId::new(camera_id);
        let velocity = PtzVelocity::clamped(pan, tilt, zoom);
        self.run(async {
            let dev = self.shared.ensure_probed(&id).await?;
            let ptz = Device::ptz(&*dev).ok_or(EngineError::Unsupported)?;
            timed(ptz.continuous_move(velocity, PTZ_TIMEOUT)).await
        })
    }

    pub fn ptz_stop(&self, camera_id: String) -> Result<(), EngineError> {
        let id = DeviceId::new(camera_id);
        self.run(async {
            let dev = self.shared.ensure_probed(&id).await?;
            let ptz = Device::ptz(&*dev).ok_or(EngineError::Unsupported)?;
            timed(ptz.stop()).await
        })
    }

    /// Newest first.
    pub fn notifications(&self) -> Vec<NotificationItem> {
        self.shared.notifications.list()
    }

    pub fn mark_notifications_read(&self) {
        self.shared.notifications.mark_all_read();
    }

    /// Stops background work and drops the listener. Idempotent; later calls fail or return
    /// nothing.
    pub fn shutdown(&self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::time::SystemTime;

    use camdeck_core::caps::EventKind;
    use camdeck_core::ids::AlarmId;
    use camdeck_core::traits::{BoxFuture, DiscoveredDevice};

    use super::*;
    use crate::types::NotificationKind;
    use crate::vault::fake::FakeVault;

    /// Collects listener callbacks as short strings.
    #[derive(Default)]
    struct FakeListener {
        events: Mutex<Vec<String>>,
        notes: Mutex<Vec<NotificationItem>>,
    }

    impl FakeListener {
        fn seen(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }

        /// Callbacks arrive on another thread, so poll briefly.
        fn wait_for(&self, pred: impl Fn(&[String]) -> bool) -> bool {
            for _ in 0..200 {
                if pred(&self.seen()) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        }
    }

    impl EngineListener for FakeListener {
        fn on_cameras_changed(&self) {
            self.events.lock().unwrap().push("cameras".into());
        }
        fn on_tile_state(&self, camera_id: String, state: TileState, _detail: Option<String>) {
            self.events
                .lock()
                .unwrap()
                .push(format!("tile {camera_id} {state:?}"));
        }
        fn on_notification(&self, item: NotificationItem) {
            self.events
                .lock()
                .unwrap()
                .push(format!("note {}", item.id));
            self.notes.lock().unwrap().push(item);
        }
    }

    /// Forwards to a shared `FakeListener` so the test keeps a handle on it.
    struct Forward(Arc<FakeListener>);

    impl EngineListener for Forward {
        fn on_cameras_changed(&self) {
            self.0.on_cameras_changed();
        }
        fn on_tile_state(&self, camera_id: String, state: TileState, detail: Option<String>) {
            self.0.on_tile_state(camera_id, state, detail);
        }
        fn on_notification(&self, item: NotificationItem) {
            self.0.on_notification(item);
        }
    }

    struct FakeDiscovery(Vec<DiscoveredDevice>);

    impl Discovery for FakeDiscovery {
        fn scan(&self, _timeout: Duration) -> BoxFuture<'_, Result<Vec<DiscoveredDevice>, Error>> {
            let found = self.0.clone();
            Box::pin(async move { Ok(found) })
        }
    }

    fn found(
        url: &str,
        name: Option<&str>,
        maker: Option<&str>,
        model: Option<&str>,
    ) -> DiscoveredDevice {
        DiscoveredDevice {
            endpoint: url.parse().unwrap(),
            manufacturer: maker.map(str::to_owned),
            model: model.map(str::to_owned),
            name: name.map(str::to_owned),
            serial: None,
            suggested_preset: None,
        }
    }

    fn engine_in(dir: &Path, vault: &Arc<FakeVault>, found: Vec<DiscoveredDevice>) -> Arc<Engine> {
        let vault: Arc<dyn SecretVault> = vault.clone();
        Engine::with_parts(
            dir.to_str().unwrap(),
            vault,
            Options {
                discovery: Some(Arc::new(FakeDiscovery(found))),
                auto_probe: false,
                spawner: None,
            },
        )
        .unwrap()
    }

    fn input(name: &str) -> LanCameraInput {
        LanCameraInput {
            name: name.into(),
            host: "127.0.0.1".into(),
            rtsp_port: 1,
            onvif_port: 1,
            username: Some("admin".into()),
            password: Some("FAKE-PASSWORD-123".into()),
            main_path: None,
            sub_path: None,
        }
    }

    fn setup() -> (tempfile::TempDir, Arc<FakeVault>, Arc<Engine>) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let engine = engine_in(dir.path(), &vault, Vec::new());
        (dir, vault, engine)
    }

    fn alarm(device: &str, id: &str) -> AlarmEvent {
        AlarmEvent {
            id: AlarmId::new(id),
            device_id: DeviceId::new(device),
            kind: EventKind::Person,
            at: SystemTime::now(),
            has_picture: false,
        }
    }

    #[test]
    fn add_list_rename_remove() {
        let (_dir, _vault, engine) = setup();
        assert!(engine.cameras().is_empty());
        let id = engine.add_lan_camera(input("  Porch ")).unwrap();
        let cams = engine.cameras();
        assert_eq!(cams.len(), 1);
        assert_eq!(cams[0].id, id);
        assert_eq!(cams[0].name, "Porch");
        assert_eq!(cams[0].source, CameraSource::Lan);
        assert_eq!(cams[0].model, "ONVIF");
        assert!(!cams[0].has_ptz && !cams[0].has_live);

        engine.rename_camera(id.clone(), "Garden".into()).unwrap();
        assert_eq!(engine.cameras()[0].name, "Garden");

        engine.remove_camera(id.clone()).unwrap();
        assert!(engine.cameras().is_empty());
        assert_eq!(engine.remove_camera(id.clone()), Err(EngineError::NotFound));
        assert_eq!(
            engine.rename_camera(id, "x".into()),
            Err(EngineError::NotFound)
        );
    }

    #[test]
    fn input_is_validated() {
        let (_dir, _vault, engine) = setup();
        let bad = |f: &dyn Fn(&mut LanCameraInput)| {
            let mut i = input("Cam");
            f(&mut i);
            engine.add_lan_camera(i)
        };
        fn field<T>(f: &str) -> Result<T, EngineError> {
            Err(EngineError::InvalidInput { field: f.into() })
        }
        assert_eq!(bad(&|i| i.name = "   ".into()), field("name"));
        assert_eq!(bad(&|i| i.name = "a".repeat(101)), field("name"));
        assert_eq!(bad(&|i| i.host = "".into()), field("host"));
        assert_eq!(bad(&|i| i.host = "evil@host".into()), field("host"));
        assert_eq!(bad(&|i| i.host = "a/b".into()), field("host"));
        assert_eq!(bad(&|i| i.rtsp_port = 0), field("rtsp_port"));
        assert_eq!(bad(&|i| i.onvif_port = 0), field("onvif_port"));
        assert_eq!(
            bad(&|i| i.password = Some("x".repeat(MAX_SECRET_BYTES + 1))),
            field("password")
        );
        assert!(engine.cameras().is_empty());
        assert_eq!(
            engine.rename_camera("lan:nope".into(), " ".into()),
            field("name")
        );
    }

    #[test]
    fn empty_optional_fields_become_none() {
        let spec = spec_from_input(LanCameraInput {
            username: Some(" ".into()),
            password: Some(String::new()),
            main_path: Some(String::new()),
            sub_path: Some("  ".into()),
            ..input("Cam")
        })
        .unwrap();
        assert!(spec.username.is_none() && spec.secret.is_none());
        assert!(spec.main_path.is_none() && spec.sub_path.is_none());
    }

    #[test]
    fn cameras_survive_a_restart_and_secrets_stay_in_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let first = engine_in(dir.path(), &vault, Vec::new());
        let id = first.add_lan_camera(input("Porch")).unwrap();
        first.shutdown();
        drop(first);

        let config = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
        assert!(config.contains("Porch"), "{config}");
        assert!(!config.contains("FAKE-PASSWORD-123"), "{config}");
        let vault_map = vault.map.lock().unwrap().clone();
        assert_eq!(vault_map.len(), 1);
        assert_eq!(
            vault_map.values().next().map(String::as_str),
            Some("FAKE-PASSWORD-123")
        );

        let second = engine_in(dir.path(), &vault, Vec::new());
        let cams = second.cameras();
        assert_eq!(cams.len(), 1);
        assert_eq!(cams[0].id, id);
        assert_eq!(cams[0].name, "Porch");
        second.remove_camera(id).unwrap();
        assert!(
            vault.map.lock().unwrap().is_empty(),
            "secret deleted with the camera"
        );
    }

    #[test]
    fn empty_data_dir_is_rejected() {
        let vault: Arc<dyn SecretVault> = Arc::new(FakeVault::default());
        let opts = || Options {
            discovery: None,
            auto_probe: false,
            spawner: None,
        };
        assert!(matches!(
            Engine::with_parts("  ", vault.clone(), opts()),
            Err(EngineError::InvalidInput { .. })
        ));
    }

    #[test]
    fn unreachable_camera_gates_snapshot_and_ptz() {
        let (_dir, _vault, engine) = setup();
        let id = engine.add_lan_camera(input("Porch")).unwrap();
        assert_eq!(engine.snapshot(id.clone()), Err(EngineError::Unreachable));
        assert_eq!(
            engine.ptz_move(id.clone(), 0.5, 0.0, 0.0),
            Err(EngineError::Unreachable)
        );
        assert_eq!(engine.ptz_stop(id.clone()), Err(EngineError::Unreachable));
        // The failed probe moved the tile to offline.
        assert_eq!(engine.cameras()[0].state, TileState::Offline);
        assert_eq!(
            engine.snapshot("lan:nope".into()),
            Err(EngineError::NotFound)
        );
        assert_eq!(
            engine.ptz_stop("lan:nope".into()),
            Err(EngineError::NotFound)
        );
    }

    /// An RTSP-only camera (explicit paths, no ONVIF, like mediamtx) is not offline just
    /// because ONVIF is silent: the tile stays connecting so the shell tries RTSP, as the
    /// desktop does. Snapshot and PTZ then agree with live: the camera is not unreachable, it
    /// just has no ONVIF to offer, so they read `Unsupported`.
    #[test]
    fn a_silent_onvif_port_does_not_hide_explicit_rtsp_paths() {
        let (_dir, _vault, engine) = setup();
        let id = engine
            .add_lan_camera(LanCameraInput {
                main_path: Some("/cam1".into()),
                ..input("Loopback")
            })
            .unwrap();
        assert_eq!(engine.snapshot(id.clone()), Err(EngineError::Unsupported));
        assert_eq!(
            engine.ptz_move(id.clone(), 0.5, 0.0, 0.0),
            Err(EngineError::Unsupported)
        );
        assert_eq!(engine.ptz_stop(id.clone()), Err(EngineError::Unsupported));
        assert_eq!(engine.cameras()[0].state, TileState::Connecting);
        // A camera without explicit paths is still unreachable when ONVIF is silent.
        let bare = engine.add_lan_camera(input("Bare")).unwrap();
        assert_eq!(engine.snapshot(bare), Err(EngineError::Unreachable));
    }

    #[test]
    fn the_retry_delay_doubles_up_to_the_cap() {
        let secs: Vec<u64> = [0, 1, 2, 3, 4, 5, 50, u32::MAX]
            .iter()
            .map(|n| retry_delay(*n).as_secs())
            .collect();
        assert_eq!(secs, vec![30, 30, 60, 120, 240, 300, 300, 300]);
    }

    #[test]
    fn discovery_maps_names_and_dedups() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let engine = engine_in(
            dir.path(),
            &vault,
            vec![
                found(
                    "http://192.168.1.10:8080/onvif/device_service",
                    Some("Door"),
                    None,
                    None,
                ),
                found(
                    "http://192.168.1.10:8080/onvif/device_service",
                    Some("Door again"),
                    None,
                    None,
                ),
                found(
                    "http://192.168.1.11/onvif/device_service",
                    None,
                    Some("Acme"),
                    Some("C1"),
                ),
                found("http://192.168.1.12/onvif/device_service", None, None, None),
            ],
        );
        let cams = engine.discover_lan(1000);
        assert_eq!(
            cams,
            vec![
                DiscoveredCamera {
                    host: "192.168.1.10".into(),
                    onvif_port: 8080,
                    name: "Door".into()
                },
                DiscoveredCamera {
                    host: "192.168.1.11".into(),
                    onvif_port: 80,
                    name: "Acme C1".into()
                },
                DiscoveredCamera {
                    host: "192.168.1.12".into(),
                    onvif_port: 80,
                    name: "192.168.1.12".into()
                },
            ]
        );
    }

    #[test]
    fn alarms_reach_the_notification_centre_and_the_listener() {
        let (_dir, _vault, engine) = setup();
        let listener = Arc::new(FakeListener::default());
        engine.set_listener(Arc::new(Forward(listener.clone())));
        let id = engine.add_lan_camera(input("Porch")).unwrap();
        assert!(listener.wait_for(|e| e.contains(&"cameras".to_owned())));

        engine
            .shared
            .record_alarm(&alarm(&id, "a1"), &engine.handle);
        engine
            .shared
            .record_alarm(&alarm(&id, "a2"), &engine.handle);
        // The same alarm twice is shown once.
        engine
            .shared
            .record_alarm(&alarm(&id, "a2"), &engine.handle);

        let items = engine.notifications();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "a2");
        assert_eq!(items[0].camera_name, "Porch");
        assert_eq!(items[0].camera_id, id);
        assert_eq!(items[0].kind, NotificationKind::Person);
        assert!(!items[0].read);

        assert!(listener.wait_for(|e| e.contains(&"note a2".to_owned())));
        assert!(listener.wait_for(|e| {
            e.iter()
                .any(|s| s.starts_with("tile") && s.ends_with("Alarm"))
        }));
        let order: Vec<String> = listener
            .seen()
            .into_iter()
            .filter(|s| s.starts_with("note"))
            .collect();
        assert_eq!(order, vec!["note a1", "note a2"]);

        engine.mark_notifications_read();
        assert!(engine.notifications().iter().all(|n| n.read));
    }

    #[test]
    fn shutdown_is_idempotent_and_later_calls_fail_cleanly() {
        let (_dir, _vault, engine) = setup();
        let id = engine.add_lan_camera(input("Porch")).unwrap();
        engine.shutdown();
        engine.shutdown();
        assert!(engine.cameras().is_empty());
        assert!(engine.add_lan_camera(input("Other")).is_err());
        assert!(engine.snapshot(id).is_err());
        assert!(engine.discover_lan(500).is_empty());
        engine.set_listener(Arc::new(FakeListener::default()));
    }

    #[test]
    fn a_panicking_listener_does_not_stop_delivery() {
        struct Panicky(Arc<FakeListener>);
        impl EngineListener for Panicky {
            fn on_cameras_changed(&self) {
                self.0.on_cameras_changed();
                panic!("shell bug");
            }
            fn on_tile_state(&self, c: String, s: TileState, d: Option<String>) {
                self.0.on_tile_state(c, s, d);
            }
            fn on_notification(&self, item: NotificationItem) {
                self.0.on_notification(item);
            }
        }
        let (_dir, _vault, engine) = setup();
        let listener = Arc::new(FakeListener::default());
        engine.set_listener(Arc::new(Panicky(listener.clone())));
        engine.add_lan_camera(input("One")).unwrap();
        engine.add_lan_camera(input("Two")).unwrap();
        assert!(listener.wait_for(|e| e.iter().filter(|s| *s == "cameras").count() == 2));
    }

    #[test]
    fn tls_provider_install_is_idempotent() {
        install_tls_provider();
        install_tls_provider();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }

    #[test]
    fn model_label_avoids_repeating_the_maker() {
        let info = |maker: Option<&str>, model: Option<&str>| DeviceInfo {
            name: "x".into(),
            manufacturer: maker.map(str::to_owned),
            model: model.map(str::to_owned),
            firmware: None,
            serial: Some("SERIAL-1".into()),
            online: true,
            wifi_signal: None,
        };
        assert_eq!(model_label(&info(Some("Acme"), Some("C1"))), "Acme C1");
        assert_eq!(model_label(&info(Some("Acme"), Some("Acme C1"))), "Acme C1");
        assert_eq!(model_label(&info(None, Some("C1"))), "C1");
        assert_eq!(model_label(&info(Some(" "), None)), "ONVIF");
    }
    #[derive(Default)]
    struct EndSink {
        ends: Mutex<Vec<StreamEnd>>,
    }

    impl VideoSink for EndSink {
        fn on_format(&self, _format: crate::types::VideoFormat) {}
        fn on_access_unit(&self, _au: crate::types::AccessUnit) {}
        fn on_end(&self, reason: StreamEnd) {
            self.ends.lock().unwrap().push(reason);
        }
    }

    impl EndSink {
        fn wait_end(&self) -> Vec<StreamEnd> {
            for _ in 0..500 {
                let ends = self.ends.lock().unwrap().clone();
                if !ends.is_empty() {
                    return ends;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Vec::new()
        }
    }

    /// A loopback RTSP server that answers every request with `status`, and the number of
    /// connections it has taken.
    fn rtsp_refusing_counted(status: &'static str) -> (u16, Arc<AtomicUsize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { return };
                counted.fetch_add(1, AtomicOrdering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let reply = format!("RTSP/1.0 {status}\r\nCSeq: 1\r\n\r\n");
                let _ = s.write_all(reply.as_bytes());
            }
        });
        (port, hits)
    }

    fn rtsp_refusing(status: &'static str) -> u16 {
        rtsp_refusing_counted(status).0
    }

    /// A loopback port that takes a connection and drops it (a silent ONVIF service), and the
    /// number of connections it has taken.
    fn onvif_dropping() -> (u16, Arc<AtomicUsize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stream.is_err() {
                    return;
                }
                counted.fetch_add(1, AtomicOrdering::SeqCst);
            }
        });
        (port, hits)
    }

    fn tile_of(engine: &Engine, id: &str) -> TileState {
        engine.cameras().iter().find(|c| c.id == id).unwrap().state
    }

    /// Callbacks and stream reports arrive on other threads, so poll briefly.
    fn wait_tile(engine: &Engine, id: &str, want: TileState) {
        for _ in 0..500 {
            if tile_of(engine, id) == want {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(tile_of(engine, id), want);
    }

    fn probe_once(engine: &Engine, id: &str) {
        engine
            .block(engine.shared.probe_now(&DeviceId::new(id)))
            .unwrap();
    }

    fn failures(engine: &Engine, id: &str) -> u32 {
        lock(&engine.shared.states)[&DeviceId::new(id)].stream_failures
    }

    fn hold_left(engine: &Engine, id: &str) -> Option<Duration> {
        lock(&engine.shared.states)[&DeviceId::new(id)]
            .hold_until
            .map(|t| t.saturating_duration_since(Instant::now()))
    }

    /// Lets the hold run out without waiting for it.
    fn expire_hold(engine: &Engine, id: &str) {
        lock(&engine.shared.states)
            .get_mut(&DeviceId::new(id))
            .unwrap()
            .hold_until = Some(Instant::now());
    }

    fn live_once(engine: &Engine, id: &str) -> Vec<StreamEnd> {
        let sink = Arc::new(EndSink::default());
        let _stream = engine
            .start_live(id.to_owned(), LiveQuality::Sub, sink.clone())
            .unwrap();
        sink.wait_end()
    }

    fn lan_input_on(port: u16) -> LanCameraInput {
        LanCameraInput {
            rtsp_port: port,
            main_path: Some("/main".into()),
            sub_path: Some("/sub".into()),
            ..input("Loopback")
        }
    }

    #[test]
    fn a_refused_lan_stream_ends_and_the_tile_follows() {
        for (status, end, tile) in [
            ("404 Not Found", StreamEnd::Offline, TileState::Offline),
            ("401 Unauthorized", StreamEnd::AuthFailed, TileState::Failed),
        ] {
            let (_dir, _vault, engine) = setup();
            let listener = Arc::new(FakeListener::default());
            engine.set_listener(Arc::new(Forward(listener.clone())));
            let id = engine
                .add_lan_camera(lan_input_on(rtsp_refusing(status)))
                .unwrap();
            let sink = Arc::new(EndSink::default());
            let stream = engine
                .start_live(id.clone(), LiveQuality::Sub, sink.clone())
                .unwrap();
            assert_eq!(sink.wait_end(), vec![end], "{status}");
            assert!(
                listener.wait_for(|e| e.contains(&format!("tile {id} {tile:?}"))),
                "{status}: {:?}",
                listener.seen()
            );
            assert_eq!(
                engine.cameras().iter().find(|c| c.id == id).unwrap().state,
                tile
            );
            // Already over: stop changes nothing and is harmless twice.
            stream.stop();
            stream.stop();
            assert_eq!(sink.ends.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn start_live_on_an_unknown_camera_is_not_found() {
        let (_dir, _vault, engine) = setup();
        let sink = Arc::new(EndSink::default());
        let err = engine
            .start_live("lan:nope".into(), LiveQuality::Main, sink)
            .err();
        assert_eq!(err, Some(EngineError::NotFound));
    }

    #[test]
    fn start_live_after_shutdown_fails_cleanly() {
        let (_dir, _vault, engine) = setup();
        let id = engine.add_lan_camera(input("Porch")).unwrap();
        engine.shutdown();
        let sink = Arc::new(EndSink::default());
        assert!(engine.start_live(id, LiveQuality::Sub, sink).is_err());
    }

    /// An RTSP-only camera whose stream fails is offline, and stays offline across probes
    /// until the backoff runs out, so the shells are not asked to stream every probe cycle.
    #[test]
    fn a_really_offline_rtsp_only_camera_ends_offline_and_backs_off() {
        let (_dir, _vault, engine) = setup();
        let id = engine
            .add_lan_camera(lan_input_on(rtsp_refusing("404 Not Found")))
            .unwrap();

        // ONVIF is silent but there are RTSP paths: the stream decides.
        probe_once(&engine, &id);
        assert_eq!(tile_of(&engine, &id), TileState::Connecting);

        assert_eq!(live_once(&engine, &id), vec![StreamEnd::Offline]);
        wait_tile(&engine, &id, TileState::Offline);
        assert_eq!(failures(&engine, &id), 1);
        let first = hold_left(&engine, &id).unwrap();
        assert!(first > Duration::from_secs(25) && first <= Duration::from_secs(30));

        // Probe cycles do not flap the tile back to connecting.
        for _ in 0..3 {
            probe_once(&engine, &id);
            assert_eq!(tile_of(&engine, &id), TileState::Offline);
        }
        assert_eq!(failures(&engine, &id), 1);

        // Once the hold is over the probe lets one more attempt through, and a second failure
        // waits twice as long.
        expire_hold(&engine, &id);
        probe_once(&engine, &id);
        assert_eq!(tile_of(&engine, &id), TileState::Connecting);
        assert_eq!(live_once(&engine, &id), vec![StreamEnd::Offline]);
        wait_tile(&engine, &id, TileState::Offline);
        assert_eq!(failures(&engine, &id), 2);
        assert!(hold_left(&engine, &id).unwrap() > Duration::from_secs(50));
        probe_once(&engine, &id);
        assert_eq!(tile_of(&engine, &id), TileState::Offline);
    }

    #[test]
    fn a_stream_that_goes_live_clears_the_failures_and_the_hold() {
        let (_dir, _vault, engine) = setup();
        let id = engine.add_lan_camera(input("Porch")).unwrap();
        let did = DeviceId::new(id.as_str());
        let shared = &engine.shared;

        let g = shared.begin_live(&did);
        shared.live_phase(&did, g, Phase::Ended(StreamEnd::Error));
        assert_eq!(failures(&engine, &id), 1);
        assert!(hold_left(&engine, &id).is_some());
        assert_eq!(tile_of(&engine, &id), TileState::Offline);

        // A stopped stream is not a failure.
        let g = shared.begin_live(&did);
        shared.live_phase(&did, g, Phase::Ended(StreamEnd::Stopped));
        assert_eq!(failures(&engine, &id), 1);

        let g = shared.begin_live(&did);
        shared.live_phase(&did, g, Phase::Live);
        assert_eq!(failures(&engine, &id), 0);
        assert_eq!(hold_left(&engine, &id), None);
        assert_eq!(tile_of(&engine, &id), TileState::Live);
    }

    /// A refused login is not retried by anything: no probe, no snapshot, no PTZ, and no
    /// further RTSP connection, until the camera is changed.
    #[test]
    fn a_refused_login_causes_no_retry_storm() {
        let (_dir, _vault, engine) = setup();
        let (rtsp, rtsp_hits) = rtsp_refusing_counted("401 Unauthorized");
        let (onvif, onvif_hits) = onvif_dropping();
        let id = engine
            .add_lan_camera(LanCameraInput {
                onvif_port: onvif,
                ..lan_input_on(rtsp)
            })
            .unwrap();
        probe_once(&engine, &id);
        assert!(onvif_hits.load(AtomicOrdering::SeqCst) >= 1);

        assert_eq!(live_once(&engine, &id), vec![StreamEnd::AuthFailed]);
        wait_tile(&engine, &id, TileState::Failed);
        let rtsp_base = rtsp_hits.load(AtomicOrdering::SeqCst);
        let onvif_base = onvif_hits.load(AtomicOrdering::SeqCst);
        assert!(rtsp_base >= 1);

        for _ in 0..3 {
            probe_once(&engine, &id);
        }
        assert_eq!(engine.snapshot(id.clone()), Err(EngineError::AuthFailed));
        assert_eq!(
            engine.ptz_move(id.clone(), 0.5, 0.0, 0.0),
            Err(EngineError::AuthFailed)
        );
        assert_eq!(engine.ptz_stop(id.clone()), Err(EngineError::AuthFailed));
        assert_eq!(tile_of(&engine, &id), TileState::Failed);
        assert_eq!(rtsp_hits.load(AtomicOrdering::SeqCst), rtsp_base);
        assert_eq!(onvif_hits.load(AtomicOrdering::SeqCst), onvif_base);

        // Changing the camera lifts the lock and looks again.
        engine.rename_camera(id.clone(), "Porch".into()).unwrap();
        assert_eq!(tile_of(&engine, &id), TileState::Connecting);
        probe_once(&engine, &id);
        assert!(onvif_hits.load(AtomicOrdering::SeqCst) > onvif_base);
        // Probed again, so no longer failed.
        assert_ne!(tile_of(&engine, &id), TileState::Failed);
    }
}
