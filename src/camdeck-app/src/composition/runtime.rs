//! The running providers, bridges and tiles that effects act on.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camdeck_bridge::host::job::JobSpawner;
use camdeck_bridge::host::manifest::{Manifest, discover};
use camdeck_bridge::host::provider::{BridgeAccountStore, BridgeAccounts, BridgeProvider};
use camdeck_bridge::host::supervisor::{
    BridgeState, Supervisor, SupervisorHandle, SupervisorTuning,
};
use camdeck_bridge::host::{FieldKind, LoginStep};
use camdeck_config::model::CameraConfig;
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::caps::DecodeMode;
use camdeck_core::error::Error;
use camdeck_core::frame::RepaintFn;
use camdeck_core::ids::ProviderId;
use camdeck_core::secret::SecretStore;
use camdeck_core::sync::lock;
use camdeck_core::traits::{DeviceSpec, ProviderHealth};
use camdeck_lan::provider::{LanDeviceConfig, LanProvider};
use camdeck_media::d3d::D3d11Factory;
use camdeck_media::device_manager::DeviceManager;
use tokio::sync::watch;

use super::alarms::watch_alarms;
use super::cloud::watch_cloud;
use super::tiles::Tiles;
use super::{fetch_presets, start_tile, start_tile_keeping};
use crate::autostart::{MemoryRunKey, RunKey};
use crate::i18n;
use crate::state::{AppState, Banner, BannerKind, Msg};
use crate::update::{Http, OfflineHttp};

/// Longest wait for all bridges together when the app closes: their grace period plus
/// time to flush logs.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
/// How long app exit waits for open recordings to write their last fragment.
const RECORDING_CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
/// The LAN cameras of `cams` as [`LanProvider`] input. The secret is always `None`: it lives
/// in the secret store under the device's credential ref.
pub fn lan_configs(cams: &[CameraConfig]) -> Vec<LanDeviceConfig> {
    cams.iter()
        .filter(|c| c.provider.is_lan())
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

/// One running bridge.
pub struct BridgeRt {
    pub sup: SupervisorHandle,
    pub provider: Arc<BridgeProvider>,
    pub health: watch::Receiver<ProviderHealth>,
    /// The task that keeps `Tiles::cloud` current.
    pub(super) cloud_task: tokio::task::AbortHandle,
    /// The task that listens for incoming alarms.
    pub(super) alarms_task: tokio::task::AbortHandle,
}

/// A login waiting for its `user_input` fields.
pub(super) struct PendingLogin {
    pub(super) login_id: String,
    pub(super) secret_fields: HashSet<String>,
    /// The step the dialog shows, put back when a submit does not reach the cloud.
    pub(super) step: LoginStep,
    /// What was typed so far, kept for sync once the sign-in completes (ADR-0083).
    pub(super) capture: Option<super::bridge_login::Capture>,
}

/// Starts the detached update helper with a plan (ADR-0039).
pub type HelperStarter =
    Arc<dyn Fn(&crate::update::helper::Plan) -> std::io::Result<()> + Send + Sync>;

/// Everything effects act on, apart from [`AppState`].
pub struct Runtime {
    pub handle: tokio::runtime::Handle,
    pub config: Arc<ConfigStore>,
    pub store: Arc<dyn SecretStore>,
    pub lan: Arc<LanProvider>,
    pub(super) lan_health: watch::Sender<ProviderHealth>,
    pub bridges: BTreeMap<String, BridgeRt>,
    /// Folder holding `<id>\bridge.toml`.
    pub bridges_root: PathBuf,
    pub tiles: Tiles,
    /// Created on the first tile start unless decoding is forced onto the CPU.
    pub gpu: Option<Arc<DeviceManager>>,
    /// The adapter id `gpu` was created for (`None` = system default).
    gpu_adapter: Option<String>,
    pub ffmpeg_ok: bool,
    pub env_cpu: bool,
    pub repaint: RepaintFn,
    /// Eco mode, kept equal to `Settings::eco` by the app. The repaint callback reads it.
    pub eco: crate::eco::EcoFlag,
    /// Brings the window to the front.
    pub activate: Option<Box<dyn Fn()>>,
    /// Extra arguments for every bridge process (tests use `--fake`).
    pub bridge_args: Vec<String>,
    /// The Windows Run key. `main` installs the registry; the default is in memory.
    pub run_key: Arc<dyn RunKey>,
    /// The running `peeper.exe`, written to the Run key.
    pub exe_path: PathBuf,
    /// HTTPS for the update check. `main` installs WinHTTP; the default is always offline.
    pub http: Arc<dyn Http>,
    /// Starts the update helper. The default refuses; `main` copies `peeper.exe` into the
    /// staging folder and runs it in `--apply-update` mode.
    pub start_helper: HelperStarter,
    /// Reads MSI packages and the registered Peeper product. `main` installs `msi.dll`; the
    /// default knows no package.
    pub msi: Arc<dyn crate::update::install::MsiApi + Send + Sync>,
    /// Whether the internet connection is metered. `main` asks Windows; the default says no.
    pub metered: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Closes the window (the update installer replaces `peeper.exe`).
    pub quit: Option<Box<dyn Fn()>>,
    /// The account and sync service (ADR-0061). The default is the disabled stub: it never
    /// leaves the PC.
    pub sync: Arc<dyn crate::sync_flow::SyncService>,
    /// The account key on this PC: setup, device approval and recovery (ADR-0051). The default
    /// is off, like [`Runtime::sync`].
    pub sync_keys: Arc<dyn crate::sync_flow::SyncKeys>,
    /// Camera and settings record sync (ADR-0063). The default has no backend.
    pub records: Arc<dyn crate::record_sync::runner::RecordSync>,
    /// Whether an automatic record round is planned; the sync timer is silent while false.
    pub(super) sync_planned: Arc<AtomicBool>,
    /// Periodic task that sends [`Msg::SyncTick`].
    pub(super) sync_task: Option<tokio::task::AbortHandle>,
    msgs_tx: Sender<Msg>,
    msgs_rx: Receiver<Msg>,
    pub(super) logins: Arc<Mutex<HashMap<String, PendingLogin>>>,
    /// `user_input` login steps for the bridges dialog, by bridge id.
    pub login_steps: Arc<Mutex<HashMap<String, LoginStep>>>,
    /// Supervisor state of every bridge started so far, by bridge id.
    bridge_states: Arc<Mutex<HashMap<String, watch::Receiver<BridgeState>>>>,
    /// `CloudDevices::version` the PTZ presets were last refreshed for.
    cloud_seen: AtomicU64,
    /// Clock used by the background preset scheduler tick task (injectable for tests).
    pub clock: Arc<dyn crate::preset_schedule::Clock>,
    /// Periodic task that ticks [`crate::preset_schedule::PresetScheduler`].
    schedule_task: Option<tokio::task::AbortHandle>,
    /// Whether any camera has an enabled schedule; the ticker is idle while this is false.
    schedules_active: Arc<AtomicBool>,
    /// Periodic task that sends [`Msg::AutoUpdateTick`].
    update_task: Option<tokio::task::AbortHandle>,
    /// Polls where each PTZ camera points, to follow moves made outside Peeper.
    pub(super) ptz_observers: super::ptz_observer::PtzObservers,
}

/// How often the update ticker asks whether a check is due (the check itself runs every
/// [`crate::update::CHECK_INTERVAL_SECS`]).
const UPDATE_TICK: Duration = Duration::from_secs(30 * 60);

/// Sends [`Msg::AutoUpdateTick`] with the unix time at once and then every `period`.
async fn run_update_ticker(notifier: Notifier, period: Duration) {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        notifier.send(Msg::AutoUpdateTick(super::unix_now()));
    }
}

/// How often the preset-schedule ticker runs.
const SCHEDULE_TICK: Duration = Duration::from_secs(5);

/// Posts `Msg::PresetScheduleTick` every `period` while `active` is set, starting at once.
///
/// While `active` is false nothing is sent and no repaint is requested.
async fn run_schedule_ticker(
    clock: Arc<dyn crate::preset_schedule::Clock>,
    notifier: Notifier,
    active: Arc<AtomicBool>,
    period: Duration,
) {
    // Without a known local offset a tick is skipped (warned once), never read as UTC.
    let mut warned = false;
    let mut tick = || {
        if !active.load(Ordering::Acquire) {
            return;
        }
        if let Some(now) = crate::preset_schedule::read_clock(clock.as_ref(), &mut warned) {
            notifier.send(Msg::PresetScheduleTick(now));
        }
    };
    tick();
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    interval.tick().await;
    loop {
        interval.tick().await;
        tick();
    }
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
            gpu_adapter: None,
            ffmpeg_ok: true,
            env_cpu: camdeck_media::path::env_forces_cpu(),
            repaint: Arc::new(|| {}),
            eco: Default::default(),
            activate: None,
            bridge_args: Vec::new(),
            run_key: Arc::new(MemoryRunKey::default()),
            exe_path: PathBuf::from(crate::brand::EXE_NAME),
            http: Arc::new(OfflineHttp),
            start_helper: Arc::new(|_| Err(std::io::Error::other("no update helper configured"))),
            msi: Arc::new(crate::update::install::NoMsi),
            metered: Arc::new(|| false),
            quit: None,
            sync: Arc::new(crate::sync_flow::DisabledSyncService),
            sync_keys: Arc::new(crate::sync_flow::NoKeys),
            records: Arc::new(crate::record_sync::runner::NoRecords),
            sync_planned: Arc::new(AtomicBool::new(false)),
            sync_task: None,
            msgs_tx,
            msgs_rx,
            logins: Arc::new(Mutex::new(HashMap::new())),
            login_steps: Arc::new(Mutex::new(HashMap::new())),
            bridge_states: Arc::new(Mutex::new(HashMap::new())),
            cloud_seen: AtomicU64::new(0),
            clock: Arc::new(crate::preset_schedule::SystemClock),
            schedule_task: None,
            schedules_active: Arc::new(AtomicBool::new(false)),
            update_task: None,
            ptz_observers: Default::default(),
        }
    }

    /// Starts the update ticker: a [`Msg::AutoUpdateTick`] now and every 30 minutes. The
    /// reducer decides whether a check is due.
    pub fn start_update_ticker(&mut self) {
        if self.update_task.is_some() {
            return;
        }
        let handle = self
            .handle
            .spawn(run_update_ticker(self.notifier(), UPDATE_TICK));
        self.update_task = Some(handle.abort_handle());
    }

    /// Starts the periodic preset-schedule ticker (every 5 s, plus an immediate anchor tick).
    ///
    /// While no schedule is enabled ([`Self::set_schedules_active`]) it sends nothing and asks for
    /// no repaint, so an idle app does not wake up every 5 s.
    pub fn start_preset_scheduler(&mut self) {
        if self.schedule_task.is_some() {
            return;
        }
        let handle = self.handle.spawn(run_schedule_ticker(
            self.clock.clone(),
            self.notifier(),
            self.schedules_active.clone(),
            SCHEDULE_TICK,
        ));
        self.schedule_task = Some(handle.abort_handle());
    }

    /// Tells the ticker whether any schedule is enabled (see
    /// [`AppState::has_enabled_preset_schedule`]).
    pub fn set_schedules_active(&self, active: bool) {
        self.schedules_active.store(active, Ordering::Release);
    }

    /// Live supervisor state of a bridge by id, for the bridges dialog.
    pub fn bridge_states(&self) -> crate::ports::cloud::StateLookup {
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

    /// The bridge device id names, for fetching alarm pictures.
    pub fn cloud_device(
        &self,
        id: &camdeck_core::ids::DeviceId,
    ) -> Option<Arc<dyn camdeck_core::traits::Device>> {
        self.tiles.cloud.find(id)
    }

    /// Posts msg to the UI thread after delay (the stop that ends a timed PTZ move).
    pub fn post_after(&self, delay: Duration, msg: Msg) {
        let n = self.notifier();
        self.handle.spawn(async move {
            tokio::time::sleep(delay).await;
            n.send(msg);
        });
    }

    /// [`Self::post_after`], but the message is dropped unless `still` says yes when the delay is
    /// over (an agent's newer PTZ move has replaced the one this stop belongs to).
    pub fn post_after_if(
        &self,
        delay: Duration,
        msg: Msg,
        still: impl FnOnce() -> bool + Send + 'static,
    ) {
        let n = self.notifier();
        self.handle.spawn(async move {
            tokio::time::sleep(delay).await;
            if still() {
                n.send(msg);
            }
        });
    }

    pub(super) fn notifier(&self) -> Notifier {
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

    pub(super) fn start_bridge(&mut self, state: &AppState, manifest: Manifest) {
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
        let serial = manifest.serial.clone();
        self.tiles
            .bridge_names
            .insert(id.clone(), manifest.display_name.clone());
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
            serial,
        ));
        let health = health_watch(&self.handle, sup.state(), sup.ready());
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
        let alarms_task = self
            .handle
            .spawn(watch_alarms(id.clone(), provider.clone(), self.notifier()))
            .abort_handle();
        self.bridges.insert(
            id.clone(),
            BridgeRt {
                sup,
                provider,
                health,
                cloud_task,
                alarms_task,
            },
        );
        let pid = ProviderId::bridge(&id);
        for cam in state.cameras.iter().filter(|c| c.provider == pid) {
            start_tile(state, self, cam.id.clone());
        }
    }

    /// The shared GPU device for `decode` on `adapter` (a saved `GpuAdapter::id`; `None` is the
    /// system default). Created on first use; recreated when the adapter changed; dropped when
    /// the CPU path is forced, so CPU mode holds no GPU memory.
    pub(super) fn ensure_gpu(
        &mut self,
        decode: DecodeMode,
        adapter: Option<&str>,
    ) -> Option<Arc<DeviceManager>> {
        if self.env_cpu || decode == DecodeMode::Cpu {
            self.gpu = None;
            self.gpu_adapter = None;
            return None;
        }
        if self.gpu.is_none() || self.gpu_adapter.as_deref() != adapter {
            // Runs on the UI thread: DeviceManager::new calls D3D11CreateDevice synchronously
            // (tens of ms). It stays here on purpose: it happens only on the first GPU tile and
            // on an adapter change, and start_tile needs the device before it can spawn the
            // runner. A failed create does not block: recovery runs as a task on the runtime.
            let _enter = self.handle.enter();
            let factory = D3d11Factory::new().with_adapter(adapter.map(str::to_owned));
            self.gpu = Some(DeviceManager::new(Arc::new(factory)));
            self.gpu_adapter = adapter.map(str::to_owned);
        }
        self.gpu.clone()
    }

    /// Applies a changed decode mode or adapter now: stops the running tiles, then starts
    /// them again so each opens on the new decoder (the device is recreated on a new adapter).
    /// A tile that is recording or talking is not restarted: it keeps its runner, and with it
    /// the old decoder and the old `DeviceManager`, until that tile stops or reopens. A
    /// restart keeps the password typed for this session.
    pub fn restart_tiles(&mut self, state: &AppState) {
        let talking = self.tiles.talk.as_ref().map(|(id, _)| id.clone());
        let ids = restartable_tiles(
            self.tiles.handles.keys(),
            &state.recordings,
            talking.as_ref(),
        );
        for id in ids {
            let secret = self.tiles.ephemeral.get(&id).cloned();
            start_tile_keeping(state, self, id, secret);
        }
    }

    /// Lists the hardware GPUs once, off the UI thread, and answers with
    /// [`Msg::GpuAdaptersFound`]. Cheap: DXGI only, no device is created.
    pub fn enumerate_gpus(&self) {
        let n = self.notifier();
        self.handle
            .spawn_blocking(move || match camdeck_media::d3d::enumerate_adapters() {
                Ok(list) => n.send(Msg::GpuAdaptersFound(list)),
                Err(e) => tracing::warn!(error = %e, "listing GPUs failed"),
            });
    }

    /// Stops every tile and bridge.
    pub fn shutdown(&mut self) {
        if let Some(task) = self.schedule_task.take() {
            task.abort();
        }
        if let Some(task) = self.update_task.take() {
            task.abort();
        }
        if let Some(task) = self.sync_task.take() {
            task.abort();
        }
        self.ptz_observers.shutdown();
        self.tiles.finish_recordings(RECORDING_CLOSE_TIMEOUT);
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

/// Maps a bridge's lifecycle onto provider health for tile runners. A running bridge is
/// `Starting` until `ready` says its replayed accounts have connected (ADR-0023), so tiles
/// wait instead of opening against a bridge that lists no devices yet.
pub fn health_watch(
    handle: &tokio::runtime::Handle,
    mut states: watch::Receiver<BridgeState>,
    mut ready: watch::Receiver<bool>,
) -> watch::Receiver<ProviderHealth> {
    fn health(s: BridgeState, ready: bool) -> Option<ProviderHealth> {
        match s {
            // A restart keeps the previous health: tiles stay where the crash left them.
            BridgeState::Starting => None,
            BridgeState::Running if ready => Some(ProviderHealth::Running),
            BridgeState::Running => Some(ProviderHealth::Starting),
            BridgeState::Incompatible => Some(ProviderHealth::Incompatible),
            BridgeState::Disabled => Some(ProviderHealth::Disabled),
            BridgeState::Crashed | BridgeState::Backoff(_) => Some(ProviderHealth::Unavailable {
                reason: "bridge is not running".into(),
            }),
        }
    }
    let first = health(*states.borrow_and_update(), *ready.borrow_and_update())
        .unwrap_or(ProviderHealth::Starting);
    let (tx, rx) = watch::channel(first);
    handle.spawn(async move {
        loop {
            tokio::select! {
                r = states.changed() => if r.is_err() { return },
                r = ready.changed() => if r.is_err() { return },
            }
            let h = health(*states.borrow_and_update(), *ready.borrow_and_update());
            if let Some(h) = h {
                tx.send_if_modified(|cur| {
                    let changed = *cur != h;
                    *cur = h;
                    changed
                });
                if tx.is_closed() {
                    return;
                }
            }
        }
    });
    rx
}

/// Posts a message to the UI thread and wakes it.
#[derive(Clone)]
pub(super) struct Notifier {
    pub(super) tx: Sender<Msg>,
    pub(super) repaint: RepaintFn,
}

impl Notifier {
    pub(super) fn send(&self, msg: Msg) {
        if self.tx.send(msg).is_ok() {
            (self.repaint)();
        }
    }

    pub(super) fn banner(&self, kind: BannerKind, text: impl Into<String>) {
        self.send(Msg::Banner(Banner {
            kind,
            text: text.into(),
        }));
    }
}

/// The login state shared by the effects and the bridges dialog.
#[derive(Clone)]
pub(super) struct LoginMaps {
    pub(super) pending: Arc<Mutex<HashMap<String, PendingLogin>>>,
    pub(super) steps: Arc<Mutex<HashMap<String, LoginStep>>>,
}

impl LoginMaps {
    pub(super) fn of(rt: &Runtime) -> LoginMaps {
        LoginMaps {
            pending: rt.logins.clone(),
            steps: rt.login_steps.clone(),
        }
    }

    pub(super) fn forget(&self, bridge_id: &str) {
        lock(&self.pending).remove(bridge_id);
        lock(&self.steps).remove(bridge_id);
    }
}

/// Reports a login step; a `user_input` step is remembered for the next submit and handed
/// to the bridges dialog, which shows its fields.
pub(super) fn on_login_step(
    maps: &LoginMaps,
    bridge_id: &str,
    capture: Option<super::bridge_login::Capture>,
    step: Result<LoginStep, Error>,
    n: &Notifier,
) {
    if let Ok(s @ LoginStep::UserInput { .. }) = &step {
        lock(&maps.steps).insert(bridge_id.to_owned(), s.clone());
    }
    let logins = &maps.pending;
    match step {
        Ok(
            ref shown @ LoginStep::UserInput {
                ref login_id,
                ref fields,
                ref error,
            },
        ) => {
            let secret_fields = fields
                .iter()
                .filter(|f| matches!(f.kind, FieldKind::Secret | FieldKind::Captcha))
                .map(|f| f.name.clone())
                .collect();
            let mut pending = PendingLogin::of(login_id.clone(), secret_fields, shown.clone());
            pending.capture = capture;
            lock(logins).insert(bridge_id.to_owned(), pending);
            if error.is_some() {
                n.banner(BannerKind::Warning, i18n::login_check_fields());
            }
        }
        Ok(LoginStep::Complete { .. }) => {
            maps.forget(bridge_id);
            n.send(Msg::CloseDialog);
            n.banner(BannerKind::Success, i18n::login_done(bridge_id));
        }
        Ok(_) => maps.forget(bridge_id),
        Err(e) => {
            maps.forget(bridge_id);
            n.banner(BannerKind::Error, i18n::login_failed(bridge_id, &e));
        }
    }
}

/// Reports the answer to a submit of `pending`. When the cloud could not be reached the
/// bridge keeps the sign-in on the same step, so the dialog shows that step again (with a
/// CAPTCHA, the same picture) instead of making the user start over.
pub(super) fn on_login_submitted(
    maps: &LoginMaps,
    bridge_id: &str,
    pending: PendingLogin,
    step: Result<LoginStep, Error>,
    n: &Notifier,
) {
    match step {
        Err(e @ (Error::Offline { .. } | Error::Timeout | Error::RateLimited { .. })) => {
            lock(&maps.steps).insert(bridge_id.to_owned(), pending.step.clone());
            lock(&maps.pending).insert(bridge_id.to_owned(), pending);
            n.banner(BannerKind::Warning, i18n::login_retry(bridge_id, &e));
        }
        step => super::bridge_login::finish_submit(maps, bridge_id, pending.capture, step, n),
    }
}

#[cfg(test)]
mod tests {
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{DeviceId, PresetKey};

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn health_is_starting_until_the_running_bridge_is_ready() {
        let (state_tx, states) = watch::channel(BridgeState::Starting);
        let (ready_tx, ready) = watch::channel(false);
        let mut health = health_watch(&tokio::runtime::Handle::current(), states, ready);
        assert_eq!(*health.borrow(), ProviderHealth::Starting);

        async fn step(health: &mut watch::Receiver<ProviderHealth>, want: ProviderHealth) {
            tokio::time::timeout(Duration::from_secs(1), health.wait_for(|h| *h == want))
                .await
                .expect("health changes in time")
                .expect("the watch stays open");
        }
        state_tx.send(BridgeState::Running).unwrap();
        tokio::task::yield_now().await;
        assert_eq!(*health.borrow(), ProviderHealth::Starting);
        ready_tx.send(true).unwrap();
        step(&mut health, ProviderHealth::Running).await;

        // A crash, then a restart: unavailable until the new process is ready again.
        ready_tx.send(false).unwrap();
        state_tx.send(BridgeState::Crashed).unwrap();
        let down = ProviderHealth::Unavailable {
            reason: "bridge is not running".into(),
        };
        step(&mut health, down).await;
        state_tx.send(BridgeState::Starting).unwrap();
        tokio::task::yield_now().await;
        assert!(matches!(
            *health.borrow(),
            ProviderHealth::Unavailable { .. }
        ));
        state_tx.send(BridgeState::Running).unwrap();
        step(&mut health, ProviderHealth::Starting).await;
        ready_tx.send(true).unwrap();
        step(&mut health, ProviderHealth::Running).await;
    }

    /// Runs the schedule ticker on paused time; returns the message receiver, the repaint
    /// counter and the active flag.
    fn spawn_ticker(
        active: bool,
    ) -> (
        std::sync::mpsc::Receiver<Msg>,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<AtomicBool>,
        tokio::task::JoinHandle<()>,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let repaints = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = repaints.clone();
        let repaint: RepaintFn = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let flag = Arc::new(AtomicBool::new(active));
        let clock = Arc::new(crate::preset_schedule::FakeClock::new(
            time::OffsetDateTime::UNIX_EPOCH,
        ));
        let task = tokio::spawn(run_schedule_ticker(
            clock,
            Notifier { tx, repaint },
            flag.clone(),
            SCHEDULE_TICK,
        ));
        (rx, repaints, flag, task)
    }

    #[tokio::test(start_paused = true)]
    async fn schedule_ticker_sends_nothing_and_requests_no_repaint_while_no_schedule_is_enabled() {
        let (rx, repaints, _flag, task) = spawn_ticker(false);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(rx.try_recv().is_err(), "no tick while idle");
        assert_eq!(repaints.load(Ordering::SeqCst), 0, "no repaint while idle");
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn schedule_ticker_ticks_at_start_and_every_period_while_a_schedule_is_enabled() {
        let (rx, repaints, _flag, task) = spawn_ticker(true);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(rx.try_iter().count(), 1, "immediate anchor tick");
        tokio::time::sleep(SCHEDULE_TICK * 3).await;
        assert_eq!(rx.try_iter().count(), 3, "one tick per period");
        assert_eq!(repaints.load(Ordering::SeqCst), 4);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn schedule_ticker_resumes_when_a_schedule_is_enabled_and_idles_when_none_is_left() {
        let (rx, repaints, flag, task) = spawn_ticker(false);
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert_eq!(repaints.load(Ordering::SeqCst), 0);
        flag.store(true, Ordering::Release);
        tokio::time::sleep(SCHEDULE_TICK).await;
        assert!(rx.try_iter().count() >= 1, "ticks resume");
        flag.store(false, Ordering::Release);
        let before = repaints.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(repaints.load(Ordering::SeqCst), before, "idle again");
        assert!(rx.try_recv().is_err());
        task.abort();
    }

    fn cam(id: DeviceId, provider: ProviderId) -> CameraConfig {
        let mut c = CameraConfig::new(
            id,
            "Front",
            provider,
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
            cam(lan.clone(), ProviderId::lan()),
            cam(
                DeviceId::bridge("fake", "CAM-0001"),
                ProviderId::bridge("fake"),
            ),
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

    /// Regression: the UI thread is not a tokio thread, and `DeviceManager::new` needs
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
        let first = rt.ensure_gpu(DecodeMode::Auto, None).expect("auto");
        let again = rt.ensure_gpu(DecodeMode::Gpu, None).expect("gpu mode");
        assert!(
            Arc::ptr_eq(&first, &again),
            "same adapter: the device is kept"
        );
        assert!(rt.ensure_gpu(DecodeMode::Cpu, None).is_none());
        assert!(rt.gpu.is_none(), "CPU mode drops the device");
    }

    /// A new adapter recreates the process-wide device; the same one keeps it.
    #[test]
    fn a_new_adapter_recreates_the_device() {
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
        rt.env_cpu = false;
        let default = rt.ensure_gpu(DecodeMode::Auto, None).expect("default");
        let chosen = rt
            .ensure_gpu(DecodeMode::Gpu, Some("10de-2484-146b1458-a1"))
            .expect("chosen");
        assert!(
            !Arc::ptr_eq(&default, &chosen),
            "adapter changed: new device"
        );
        let kept = rt
            .ensure_gpu(DecodeMode::Auto, Some("10de-2484-146b1458-a1"))
            .expect("kept");
        assert!(Arc::ptr_eq(&chosen, &kept));
        let back = rt.ensure_gpu(DecodeMode::Auto, None).expect("back");
        assert!(
            !Arc::ptr_eq(&kept, &back),
            "back to the default: new device"
        );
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

/// The running tiles a decoder change may restart now, in a stable order: not the ones that
/// are recording (a restart would end the clip) and not the one that is talking.
///
/// `recording` is `AppState::recordings`. It covers every recording: the record button, the
/// fullscreen button, the action dispatcher and MCP all send `Msg::ToggleRecord`, the only
/// caller of `TileHandle::start_recording` is `Effect::StartRecording`, and its
/// `RecordEvent::Started` inserts the id (`Saved`/`Failed` remove it). There is no separate
/// alarm or clip recorder.
fn restartable_tiles<'a>(
    running: impl Iterator<Item = &'a camdeck_core::ids::DeviceId>,
    recording: &HashMap<camdeck_core::ids::DeviceId, std::time::Instant>,
    talking: Option<&camdeck_core::ids::DeviceId>,
) -> Vec<camdeck_core::ids::DeviceId> {
    let mut ids: Vec<_> = running
        .filter(|id| !recording.contains_key(*id) && talking != Some(*id))
        .cloned()
        .collect();
    ids.sort();
    ids
}

#[cfg(test)]
mod restart_tests {
    use super::*;
    use camdeck_core::ids::DeviceId;

    fn id(s: &str) -> DeviceId {
        DeviceId::from(s)
    }

    #[test]
    fn a_decoder_change_skips_recording_and_talking_tiles() {
        let running = [id("a"), id("b"), id("c"), id("d")];
        let recording = HashMap::from([(id("b"), std::time::Instant::now())]);
        let talking = id("c");
        let ids = restartable_tiles(running.iter(), &recording, Some(&talking));
        assert_eq!(ids, vec![id("a"), id("d")]);
    }

    #[test]
    fn with_nothing_recording_every_tile_restarts() {
        let running = [id("b"), id("a")];
        let ids = restartable_tiles(running.iter(), &HashMap::new(), None);
        assert_eq!(ids, vec![id("a"), id("b")]);
    }
}
