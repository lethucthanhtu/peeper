//! Owner: T20b. Composition: config to providers to media.
//!
//! [`apply`] executes the reducer's [`Effect`]s against a [`Runtime`]: it saves config and
//! layout, starts and stops tile runners, forwards PTZ, snapshot and bridge operations, and
//! reports asynchronous outcomes back to the UI as [`Msg`]s.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use camdeck_bridge::host::job::JobSpawner;
use camdeck_bridge::host::manifest::{Manifest, discover};
use camdeck_bridge::host::provider::{
    BridgeAccountStore, BridgeAccounts, BridgeProvider, device_key_ref,
};
use camdeck_bridge::host::supervisor::{
    BridgeState, Supervisor, SupervisorHandle, SupervisorTuning,
};
use camdeck_bridge::proto::methods::{
    FieldKind, LoginStartParams, LoginStep, LoginSubmitParams, LoginValue, SecretValue,
};
use camdeck_config::import_done::write_import_done;
use camdeck_config::model::CameraConfig;
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::caps::{Capabilities, DecodeMode, StreamId};
use camdeck_core::error::Error;
use camdeck_core::frame::{FrameSlot, RepaintFn};
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::{SecretError, SecretStore};
use camdeck_core::sync::lock;
use camdeck_core::traits::{
    Device, DeviceSpec, PlaybackSource, Preset, Provider, ProviderEvent, ProviderHealth, Snapshot,
    SourceOpener,
};
use camdeck_lan::device::LanDevice;
use camdeck_lan::provider::{LanDeviceConfig, LanProvider};
use camdeck_media::d3d::D3d11Factory;
use camdeck_media::device_manager::DeviceManager;
use camdeck_media::runner::{TileHandle, TileRunner};
use secrecy::ExposeSecret;
use tokio::sync::{broadcast, watch};

use crate::i18n;
use crate::state::{
    AccountOp, AppState, Banner, BannerKind, Effect, Msg, PlaybackListError, PtzCmd,
};
use crate::ui::TileSource;

/// Longest wait for all bridges together when the app closes: their grace period plus
/// time to flush logs.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
/// Login flow v1 offers.
const LOGIN_FLOW: &str = "user_input";

mod cloud;
mod ptz_routing;
mod tiles;

pub use cloud::CloudDevices;
use cloud::watch_cloud;
use tiles::{DeviceSnapshot, PlaybackOpener, PlaybackTile, not_playback, ptz_device_of};
pub use tiles::{TileDevice, Tiles, ffmpeg_missing_view, opener_for};

pub use ptz_routing::{
    CloudCandidate, PTZ_TIMEOUT, PlaybackCandidate, PlaybackRoute, PtzRoute, match_cloud_by_serial,
    match_cloud_playback_by_serial, playback_route, ptz_route, serials_match,
};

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
        let accounts: Arc<dyn BridgeAccountStore> = self.config.clone();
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
/// them directly through [`ConfigStore`]'s [`BridgeAccountStore`] impl, so the copy in
/// `state` may be stale.
fn save_config(state: &AppState, rt: &Runtime, n: &Notifier) {
    let result = rt.config.modify_config(|disk| {
        let mut config = state.to_config();
        for (id, b) in &mut config.bridges {
            b.accounts = disk
                .bridges
                .get(id)
                .map(|d| d.accounts.clone())
                .unwrap_or_default();
        }
        for (id, d) in disk.bridges.clone() {
            config.bridges.entry(id).or_insert(d);
        }
        *disk = config;
    });
    if let Err(e) = result {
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
                tracing::warn!(error = %e, "writing import-done.toml failed");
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
}

#[cfg(test)]
mod ptz_login_tests {
    use std::sync::mpsc;

    use camdeck_bridge::proto::methods::LoginField;
    use camdeck_core::caps::{DeviceInfo, PtzCaps};
    use camdeck_core::ids::PresetId;
    use camdeck_core::traits::{BoxFuture, Ptz, PtzVelocity};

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
