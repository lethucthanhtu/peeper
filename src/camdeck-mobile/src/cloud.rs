//! Cloud accounts: the EZVIZ and Imou bridges run inside the app process (ADR-0042).
//!
//! Mobile platforms cannot spawn child processes, so each bridge is linked as a library and
//! hosted by the in-process spawner behind the same supervisor and `BridgeProvider` the desktop
//! app uses. A host is started on the first sign-in, or at engine start when the brand has a
//! stored account; the supervisor then replays the stored credentials after every restart.
//!
//! The camera list of each host is cached. A background task refreshes it when the bridge says
//! the devices changed, when it becomes ready and once a minute, so `cameras()` never waits on
//! the network.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camdeck_bridge::host::inproc::{InProcSpawner, ServeFn};
use camdeck_bridge::host::manifest::{LoginKind, Manifest, ProtocolRange, SerialRule};
use camdeck_bridge::host::provider::{
    BridgeAccounts, BridgeProvider, FieldKind, LoginField, LoginStep,
};
use camdeck_bridge::host::rpc::default_timeout;
use camdeck_bridge::host::spawner::Spawner;
use camdeck_bridge::host::supervisor::{
    BridgeState, Supervisor, SupervisorHandle, SupervisorTuning,
};
use camdeck_bridge::proto::methods::{DEVICES_LIST, DevicesList, DevicesListParams};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::accounts::BridgeAccountStore;
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::{MAX_SECRET_BYTES, SecretStore, SecretString};
use camdeck_core::sync::lock;
use camdeck_core::traits::{AlarmEvent, Device, Provider, ProviderEvent};
use futures::FutureExt;
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

use crate::engine::model_text;
use crate::error::EngineError;
use crate::types::{CloudAccountInfo, CloudBrand, CloudSignInInput, CloudSignInResult};

/// How long a sign-in waits for the bridge to come up.
const START_TIMEOUT: Duration = Duration::from_secs(20);
/// Upper bound for one camera-list request.
const LIST_TIMEOUT: Duration = Duration::from_secs(15);
/// The cached camera list is refreshed at least this often.
const REFRESH_EVERY: Duration = Duration::from_secs(60);
/// Sign-in steps the engine keeps waiting for a code; older ones are dropped.
const MAX_PENDING: usize = 16;
const MAX_FIELD_CHARS: usize = 256;

/// Names of the login-form fields the bridges ask for. `sign_in` fills them from the account,
/// secret and region the user typed: Imou asks for an app id and an app secret, EZVIZ for an
/// account, a password and a region.
const IMOU_ID: &str = "appId";
const IMOU_SECRET: &str = "appSecret";
const EZVIZ_ACCOUNT: &str = "account";
const EZVIZ_PASSWORD: &str = "password";
const EZVIZ_REGION: &str = "region";

/// Called when a host's camera list changed.
pub(crate) type Changed = Arc<dyn Fn() + Send + Sync>;
/// Called for every alarm a bridge reports.
pub(crate) type OnAlarm = Arc<dyn Fn(AlarmEvent) + Send + Sync>;

/// What the engine needs to know about one cloud camera.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloudCamera {
    pub id: DeviceId,
    pub name: String,
    pub brand: CloudBrand,
    pub model: String,
    pub online: bool,
    pub has_ptz: bool,
    pub has_live: bool,
}

struct Listed {
    cam: CloudCamera,
    device: Arc<dyn Device>,
}

struct Host {
    brand: CloudBrand,
    sup: SupervisorHandle,
    provider: Arc<BridgeProvider>,
    cache: Arc<Mutex<Vec<Listed>>>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl Host {
    fn running(&self) -> bool {
        *self.sup.state().borrow() == BridgeState::Running
    }
}

/// A sign-in that waits for the user's SMS code.
struct Pending {
    brand: CloudBrand,
    field: String,
    secret: bool,
}

/// The cloud side of one engine.
pub(crate) struct Cloud {
    handle: Handle,
    dir: DataDir,
    store: Arc<ConfigStore>,
    secrets: Arc<dyn SecretStore>,
    spawner: Arc<dyn Spawner>,
    changed: Changed,
    on_alarm: OnAlarm,
    hosts: Mutex<Vec<Arc<Host>>>,
    pending: Mutex<HashMap<String, Pending>>,
    closed: AtomicBool,
}

pub(crate) fn bridge_id(brand: CloudBrand) -> &'static str {
    match brand {
        CloudBrand::Ezviz => "ezviz",
        CloudBrand::Imou => "imou",
    }
}

const BRANDS: [CloudBrand; 2] = [CloudBrand::Ezviz, CloudBrand::Imou];

fn manifest(brand: CloudBrand) -> Manifest {
    let (name, exec, brands, login) = match brand {
        CloudBrand::Ezviz => (
            "EZVIZ",
            "camdeck-bridge-ezviz.exe",
            vec!["EZVIZ".to_owned()],
            LoginKind::CaptchaSms,
        ),
        CloudBrand::Imou => (
            "Imou",
            "camdeck-bridge-imou.exe",
            vec!["Imou".to_owned(), "Dahua".to_owned(), "Lechange".to_owned()],
            LoginKind::AppKey,
        ),
    };
    Manifest {
        id: bridge_id(brand).to_owned(),
        name: name.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: ProtocolRange {
            min: "1.0".to_owned(),
            max: "1.3".to_owned(),
        },
        exec: PathBuf::from(exec),
        brands,
        memory_limit_mb: None,
        display_name: name.to_owned(),
        i18n_key: None,
        serial: Some(SerialRule {
            strip_prefix: String::new(),
        }),
        login,
    }
}

/// The spawner the engine uses: both bridges linked in and run as tasks.
pub(crate) fn embedded_spawner() -> Arc<dyn Spawner> {
    let ezviz: ServeFn = Arc::new(|r, w, dir| {
        async move { camdeck_bridge_ezviz::serve_embedded(r, w, dir).await }.boxed()
    });
    let imou: ServeFn = Arc::new(|r, w, dir| {
        async move { camdeck_bridge_imou::serve_embedded(r, w, dir).await }.boxed()
    });
    Arc::new(
        InProcSpawner::new()
            .with_bridge("ezviz", ezviz)
            .with_bridge("imou", imou),
    )
}

fn listed(brand: CloudBrand, device: Arc<dyn Device>, online_host: bool) -> Listed {
    let info = device.info();
    let caps = device.capabilities();
    let name = info.name.trim();
    let cam = CloudCamera {
        id: device.id().clone(),
        name: if name.is_empty() {
            device.id().to_string()
        } else {
            name.to_owned()
        },
        brand,
        model: model_text(&info).unwrap_or_else(|| match brand {
            CloudBrand::Ezviz => "EZVIZ".to_owned(),
            CloudBrand::Imou => "Imou".to_owned(),
        }),
        online: online_host && info.online,
        has_ptz: caps.ptz.is_some(),
        // EZVIZ video comes through a Windows helper over a named pipe; there is none here.
        has_live: brand == CloudBrand::Imou && caps.live.is_some_and(|l| !l.streams.is_empty()),
    };
    Listed { cam, device }
}

/// Asks the bridge for its devices and stores the list when it differs from the cache.
async fn refresh(host: &Host, changed: &Changed) {
    if !host.running() {
        return;
    }
    let devices = match tokio::time::timeout(LIST_TIMEOUT, host.provider.devices()).await {
        Ok(Ok(d)) => d,
        Ok(Err(e)) => {
            tracing::debug!(brand = ?host.brand, error = %e, "cloud camera list failed");
            return;
        }
        Err(_) => return,
    };
    let fresh: Vec<Listed> = devices
        .into_iter()
        .map(|d| listed(host.brand, d, true))
        .collect();
    let differs = {
        let mut cache = lock(&host.cache);
        let same =
            cache.len() == fresh.len() && cache.iter().zip(&fresh).all(|(a, b)| a.cam == b.cam);
        if !same {
            *cache = fresh;
        }
        !same
    };
    if differs {
        changed();
    }
}

/// Keeps one host's camera list fresh and forwards its alarms.
async fn host_task(
    host: Arc<Host>,
    mut events: tokio::sync::broadcast::Receiver<ProviderEvent>,
    changed: Changed,
    on_alarm: OnAlarm,
) {
    let mut tick = tokio::time::interval(REFRESH_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(ProviderEvent::Alarm(alarm)) => on_alarm(alarm),
                Ok(ProviderEvent::DevicesChanged | ProviderEvent::Health(_))
                | Err(RecvError::Lagged(_)) => {
                    refresh(&host, &changed).await;
                    // The online flags follow the bridge's state, which may just have changed.
                    changed();
                }
                Ok(_) => {}
                Err(RecvError::Closed) => break,
            },
            _ = tick.tick() => refresh(&host, &changed).await,
        }
    }
}

fn invalid(field: &str) -> EngineError {
    EngineError::InvalidInput {
        field: field.to_owned(),
    }
}

fn plain_field(value: &str, field: &str) -> Result<String, EngineError> {
    let value = value.trim();
    if value.is_empty()
        || value.chars().count() > MAX_FIELD_CHARS
        || value.chars().any(char::is_control)
    {
        return Err(invalid(field));
    }
    Ok(value.to_owned())
}

impl Cloud {
    pub(crate) fn new(
        handle: Handle,
        dir: DataDir,
        store: Arc<ConfigStore>,
        secrets: Arc<dyn SecretStore>,
        spawner: Arc<dyn Spawner>,
        changed: Changed,
        on_alarm: OnAlarm,
    ) -> Self {
        Self {
            handle,
            dir,
            store,
            secrets,
            spawner,
            changed,
            on_alarm,
            hosts: Mutex::new(Vec::new()),
            pending: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
        }
    }

    /// Starts the bridge of every brand that has a stored account.
    pub(crate) fn start_stored(&self) {
        for brand in BRANDS {
            if self.store.accounts(bridge_id(brand)).is_empty() {
                continue;
            }
            if let Err(e) = self.ensure_host(brand) {
                tracing::warn!(brand = ?brand, error = %e, "cannot start the cloud bridge");
            }
        }
    }

    /// Stops background work. The bridges end with the runtime.
    pub(crate) fn stop(&self) {
        self.closed.store(true, Ordering::SeqCst);
        for host in lock(&self.hosts).drain(..) {
            if let Some(task) = lock(&host.task).take() {
                task.abort();
            }
        }
        lock(&self.pending).clear();
    }

    fn host(&self, brand: CloudBrand) -> Option<Arc<Host>> {
        lock(&self.hosts).iter().find(|h| h.brand == brand).cloned()
    }

    fn ensure_host(&self, brand: CloudBrand) -> Result<Arc<Host>, EngineError> {
        let mut hosts = lock(&self.hosts);
        if let Some(h) = hosts.iter().find(|h| h.brand == brand) {
            return Ok(h.clone());
        }
        if self.closed.load(Ordering::SeqCst) {
            return Err(EngineError::internal("engine is shut down"));
        }
        let id = bridge_id(brand);
        let data = self.dir.bridge_data(id);
        let logs = self.dir.logs();
        for dir in [&data, &logs] {
            std::fs::create_dir_all(dir).map_err(|e| {
                EngineError::internal(format!("cannot create {}: {e}", dir.display()))
            })?;
        }
        // The supervisor and the provider spawn tasks.
        let _runtime = self.handle.enter();
        let account_store: Arc<dyn BridgeAccountStore> = self.store.clone();
        let replay = Arc::new(BridgeAccounts::new(
            id.to_owned(),
            self.secrets.clone(),
            account_store.clone(),
        ));
        let manifest = manifest(brand);
        let serial = manifest.serial.clone();
        let sup = Supervisor::start(
            manifest,
            data,
            self.spawner.clone(),
            replay,
            logs,
            SupervisorTuning::default(),
        );
        let provider = Arc::new(BridgeProvider::new(
            sup.clone(),
            id.to_owned(),
            self.secrets.clone(),
            account_store,
            serial,
        ));
        let events = provider.subscribe();
        let cache = Arc::new(Mutex::new(Vec::new()));
        let host = Arc::new(Host {
            brand,
            sup,
            provider,
            cache,
            task: Mutex::new(None),
        });
        let task = self.handle.spawn(host_task(
            host.clone(),
            events,
            self.changed.clone(),
            self.on_alarm.clone(),
        ));
        *lock(&host.task) = Some(task);
        hosts.push(host.clone());
        Ok(host)
    }

    /// The cached cloud cameras. A camera is offline while its bridge is not running.
    pub(crate) fn cameras(&self) -> Vec<CloudCamera> {
        let hosts = lock(&self.hosts).clone();
        let mut out = Vec::new();
        for host in hosts {
            let running = host.running();
            out.extend(lock(&host.cache).iter().map(|l| {
                let mut cam = l.cam.clone();
                cam.online &= running;
                cam
            }));
        }
        out
    }

    /// The cached device with this id.
    pub(crate) fn device(&self, id: &DeviceId) -> Option<Arc<dyn Device>> {
        let hosts = lock(&self.hosts).clone();
        hosts.iter().find_map(|h| {
            lock(&h.cache)
                .iter()
                .find(|l| &l.cam.id == id)
                .map(|l| l.device.clone())
        })
    }

    async fn wait_running(&self, host: &Host) -> Result<(), EngineError> {
        let mut state = host.sup.state();
        let reached = tokio::time::timeout(
            START_TIMEOUT,
            state.wait_for(|s| {
                matches!(
                    s,
                    BridgeState::Running | BridgeState::Incompatible | BridgeState::Disabled
                )
            }),
        )
        .await;
        match reached {
            Ok(Ok(s)) if *s == BridgeState::Running => Ok(()),
            _ => Err(EngineError::Unreachable),
        }
    }

    /// How many cameras the bridge lists for one account.
    async fn count_for(&self, host: &Host, account_id: &str) -> u32 {
        let Some(client) = host.sup.client() else {
            return 0;
        };
        let params = DevicesListParams {
            account_id: Some(account_id.to_owned()),
        };
        let list: Result<DevicesList, _> = client
            .call(DEVICES_LIST, params, default_timeout(DEVICES_LIST))
            .await;
        list.map_or(0, |l| u32::try_from(l.devices.len()).unwrap_or(u32::MAX))
    }

    /// Signs in with the account details. A bridge that wants an SMS code answers
    /// `NeedsCode`; the code goes to `submit_code`.
    pub(crate) async fn sign_in(
        &self,
        input: CloudSignInInput,
    ) -> Result<CloudSignInResult, EngineError> {
        let account = plain_field(&input.account, "account")?;
        if input.secret.is_empty() || input.secret.len() > MAX_SECRET_BYTES {
            return Err(invalid("secret"));
        }
        let region = input.region.trim();
        if region.chars().count() > MAX_FIELD_CHARS || region.chars().any(char::is_control) {
            return Err(invalid("region"));
        }
        let brand = input.brand;
        let host = self.ensure_host(brand)?;
        self.wait_running(&host).await?;
        let step = host.provider.start_login().await?;
        let LoginStep::UserInput {
            login_id, fields, ..
        } = step
        else {
            return Err(EngineError::internal("unexpected sign-in step"));
        };
        let mut values: BTreeMap<String, SecretString> = BTreeMap::new();
        let mut secret_fields = HashSet::new();
        for field in &fields {
            let value = match (brand, field.name.as_str()) {
                (CloudBrand::Imou, IMOU_ID) | (CloudBrand::Ezviz, EZVIZ_ACCOUNT) => &account,
                (CloudBrand::Imou, IMOU_SECRET) | (CloudBrand::Ezviz, EZVIZ_PASSWORD) => {
                    &input.secret
                }
                (CloudBrand::Ezviz, EZVIZ_REGION) => region,
                _ => {
                    self.cancel(&host, &login_id).await;
                    return Err(EngineError::internal("unexpected sign-in form"));
                }
            };
            if field.kind == FieldKind::Secret {
                secret_fields.insert(field.name.clone());
            }
            values.insert(field.name.clone(), SecretString::from(value));
        }
        let step = host
            .provider
            .submit_login(&login_id, values, &secret_fields)
            .await?;
        self.finish(&host, step).await
    }

    /// Sends the SMS code for a sign-in that asked for one.
    pub(crate) async fn submit_code(
        &self,
        challenge_id: &str,
        code: &str,
    ) -> Result<CloudSignInResult, EngineError> {
        let code = code.trim();
        if code.is_empty() || code.len() > MAX_SECRET_BYTES {
            return Err(invalid("code"));
        }
        let (brand, field, secret) = {
            let pending = lock(&self.pending);
            let p = pending.get(challenge_id).ok_or(EngineError::NotFound)?;
            (p.brand, p.field.clone(), p.secret)
        };
        let host = self.host(brand).ok_or(EngineError::NotFound)?;
        let secret_fields: HashSet<String> = secret.then(|| field.clone()).into_iter().collect();
        let values = BTreeMap::from([(field, SecretString::from(code.to_owned()))]);
        let step = host
            .provider
            .submit_login(challenge_id, values, &secret_fields)
            .await;
        match step {
            Ok(step) => {
                if matches!(step, LoginStep::Complete { .. }) {
                    lock(&self.pending).remove(challenge_id);
                }
                self.finish(&host, step).await
            }
            Err(e) => {
                // The bridge forgot the sign-in (restart, timeout): nothing left to answer.
                lock(&self.pending).remove(challenge_id);
                Err(e.into())
            }
        }
    }

    async fn cancel(&self, host: &Host, login_id: &str) {
        lock(&self.pending).remove(login_id);
        if let Err(e) = host.provider.login_cancel(login_id).await {
            tracing::debug!(error = %e, "login.cancel failed");
        }
    }

    /// Turns the bridge's answer to a sign-in step into the engine's result.
    async fn finish(&self, host: &Host, step: LoginStep) -> Result<CloudSignInResult, EngineError> {
        match step {
            LoginStep::Complete { account_id, .. } => {
                refresh(host, &self.changed).await;
                let cameras = self.count_for(host, &account_id).await;
                Ok(CloudSignInResult::Done {
                    account_id,
                    cameras_added: cameras,
                })
            }
            LoginStep::UserInput {
                login_id,
                fields,
                error,
            } => {
                if fields.iter().any(|f| f.kind == FieldKind::Captcha) {
                    // The picture needs a screen the engine contract does not have yet.
                    self.cancel(host, &login_id).await;
                    return Err(EngineError::Unsupported);
                }
                let code_field: Option<&LoginField> = match fields.as_slice() {
                    [one] => Some(one),
                    _ => None,
                };
                let Some(field) = code_field else {
                    self.cancel(host, &login_id).await;
                    return Err(match error {
                        Some(_) => EngineError::AuthFailed,
                        None => EngineError::internal("unexpected sign-in form"),
                    });
                };
                let wrong_code = lock(&self.pending).contains_key(&login_id) && error.is_some();
                {
                    let mut pending = lock(&self.pending);
                    if pending.len() >= MAX_PENDING {
                        pending.clear();
                    }
                    pending.insert(
                        login_id.clone(),
                        Pending {
                            brand: host.brand,
                            field: field.name.clone(),
                            secret: field.kind == FieldKind::Secret,
                        },
                    );
                }
                if wrong_code {
                    // The same step again with a message: the code was wrong; the sign-in
                    // stays open for another try.
                    Err(EngineError::AuthFailed)
                } else {
                    Ok(CloudSignInResult::NeedsCode {
                        challenge_id: login_id,
                    })
                }
            }
            LoginStep::DisplayAndWait { login_id, .. } => {
                self.cancel(host, &login_id).await;
                Err(EngineError::Unsupported)
            }
        }
    }

    /// Every stored account with the number of cameras it lists right now.
    pub(crate) async fn accounts(&self) -> Vec<CloudAccountInfo> {
        let mut out = Vec::new();
        for brand in BRANDS {
            let host = self.host(brand);
            for meta in self.store.accounts(bridge_id(brand)) {
                let cameras = match &host {
                    Some(h) => self.count_for(h, &meta.account_id).await,
                    None => 0,
                };
                let label = if meta.display_name.is_empty() {
                    meta.account_id.clone()
                } else {
                    meta.display_name
                };
                out.push(CloudAccountInfo {
                    id: meta.account_id,
                    brand,
                    label,
                    cameras,
                });
            }
        }
        out
    }

    /// Signs the account out at the bridge and forgets it and its secrets.
    pub(crate) async fn remove_account(&self, account_id: &str) -> Result<(), EngineError> {
        let brand = BRANDS
            .into_iter()
            .find(|b| {
                self.store
                    .accounts(bridge_id(*b))
                    .iter()
                    .any(|a| a.account_id == account_id)
            })
            .ok_or(EngineError::NotFound)?;
        let host = self.ensure_host(brand)?;
        self.wait_running(&host).await?;
        host.provider.account_logout(account_id).await?;
        refresh(&host, &self.changed).await;
        (self.changed)();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Instant;

    use camdeck_bridge_ezviz::api::fake::{FakeApi as EzvizFake, FakeFixture as EzvizFixture};
    use camdeck_bridge_imou::api::fake::{FakeApi as ImouFake, FakeFixture as ImouFixture};

    use super::*;
    use crate::engine::{Engine, Options};
    use crate::error::EngineError;
    use crate::types::{
        AccessUnit, CameraSource, CloudBrand, CloudSignInInput, CloudSignInResult, LiveQuality,
        StreamEnd, VideoFormat, VideoSink,
    };
    use crate::vault::SecretVault;
    use crate::vault::fake::FakeVault;

    /// Both bridges served over in-memory pipes against fake clouds.
    fn fake_spawner(ezviz: EzvizFixture) -> Arc<dyn Spawner> {
        let ezviz_serve: ServeFn = Arc::new(move |r, w, dir| {
            let api = Arc::new(EzvizFake::from_fixture(ezviz.clone()));
            async move {
                let opts = camdeck_bridge_ezviz::rpc::ServeOpts {
                    data_dir: Some(dir),
                    ..Default::default()
                };
                camdeck_bridge_ezviz::rpc::serve(r, w, api, opts).await;
            }
            .boxed()
        });
        let imou_serve: ServeFn = Arc::new(|r, w, dir| {
            let api = Arc::new(ImouFake::from_fixture(ImouFixture::standard()));
            async move {
                let opts = camdeck_bridge_imou::rpc::ServeOpts {
                    fake: false,
                    data_dir: Some(dir),
                };
                camdeck_bridge_imou::rpc::serve(r, w, api, opts).await;
            }
            .boxed()
        });
        Arc::new(
            InProcSpawner::new()
                .with_bridge("ezviz", ezviz_serve)
                .with_bridge("imou", imou_serve),
        )
    }

    fn engine_in(dir: &Path, vault: &Arc<FakeVault>, ezviz: EzvizFixture) -> Arc<Engine> {
        let vault: Arc<dyn SecretVault> = vault.clone();
        Engine::with_parts(
            dir.to_str().unwrap(),
            vault,
            Options {
                discovery: None,
                auto_probe: false,
                spawner: Some(fake_spawner(ezviz)),
            },
        )
        .unwrap()
    }

    fn imou_input(secret: &str) -> CloudSignInInput {
        CloudSignInInput {
            brand: CloudBrand::Imou,
            account: "fake-imou-app-id".into(),
            secret: secret.into(),
            region: String::new(),
        }
    }

    fn ezviz_input(password: &str) -> CloudSignInInput {
        CloudSignInInput {
            brand: CloudBrand::Ezviz,
            account: "fake-user".into(),
            secret: password.into(),
            region: String::new(),
        }
    }

    /// The camera list fills in from a background task, so poll for it.
    fn wait_cameras(engine: &Engine, source: CameraSource, n: usize) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if engine
                .cameras()
                .iter()
                .filter(|c| c.source == source)
                .count()
                == n
            {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn imou_sign_in_lists_the_cameras_and_remove_forgets_them() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let engine = engine_in(dir.path(), &vault, EzvizFixture::standard());
        assert!(engine.cloud_accounts().is_empty());

        let result = engine
            .sign_in_cloud(imou_input("fake-imou-app-secret"))
            .unwrap();
        let CloudSignInResult::Done {
            account_id,
            cameras_added,
        } = result
        else {
            panic!("expected Done, got {result:?}");
        };
        assert_eq!(cameras_added, 2);

        let accounts = engine.cloud_accounts();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].id, account_id);
        assert_eq!(accounts[0].brand, CloudBrand::Imou);
        assert_eq!(accounts[0].cameras, 2);

        assert!(wait_cameras(&engine, CameraSource::Imou, 2));
        assert!(
            !vault.map.lock().unwrap().is_empty(),
            "the secret should be stored in the vault"
        );

        engine.remove_cloud_account(account_id).unwrap();
        assert!(engine.cloud_accounts().is_empty());
        assert!(wait_cameras(&engine, CameraSource::Imou, 0));
    }

    #[test]
    fn ezviz_wrong_password_is_an_auth_failure() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let engine = engine_in(dir.path(), &vault, EzvizFixture::standard());
        let err = engine
            .sign_in_cloud(ezviz_input("wrong-password"))
            .unwrap_err();
        assert_eq!(err, EngineError::AuthFailed);
        assert!(engine.cloud_accounts().is_empty());
    }

    #[test]
    fn sign_in_input_is_validated_before_any_bridge_starts() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let engine = engine_in(dir.path(), &vault, EzvizFixture::standard());
        let mut input = imou_input("x");
        input.account = "   ".into();
        assert!(matches!(
            engine.sign_in_cloud(input).unwrap_err(),
            EngineError::InvalidInput { .. }
        ));
        assert!(matches!(
            engine.sign_in_cloud(imou_input("")).unwrap_err(),
            EngineError::InvalidInput { .. }
        ));
        assert_eq!(
            engine
                .submit_cloud_code("no-such-challenge".into(), "123456".into())
                .unwrap_err(),
            EngineError::NotFound
        );
        assert_eq!(
            engine.remove_cloud_account("nobody".into()).unwrap_err(),
            EngineError::NotFound
        );
    }

    #[test]
    fn ezviz_sms_code_flow() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let engine = engine_in(dir.path(), &vault, EzvizFixture::with_mfa());

        let result = engine.sign_in_cloud(ezviz_input("FAKE-PASSWORD")).unwrap();
        let CloudSignInResult::NeedsCode { challenge_id } = result else {
            panic!("expected NeedsCode, got {result:?}");
        };
        assert!(
            engine.cloud_accounts().is_empty(),
            "no account before the code"
        );

        // A wrong code keeps the sign-in open.
        let err = engine
            .submit_cloud_code(challenge_id.clone(), "000000".into())
            .unwrap_err();
        assert_eq!(err, EngineError::AuthFailed);

        let result = engine
            .submit_cloud_code(challenge_id.clone(), "123456".into())
            .unwrap();
        let CloudSignInResult::Done { cameras_added, .. } = result else {
            panic!("expected Done, got {result:?}");
        };
        assert_eq!(cameras_added, 2);
        assert_eq!(engine.cloud_accounts().len(), 1);
        assert!(wait_cameras(&engine, CameraSource::Ezviz, 2));
        // The challenge is used up.
        assert_eq!(
            engine
                .submit_cloud_code(challenge_id, "123456".into())
                .unwrap_err(),
            EngineError::NotFound
        );
    }

    #[test]
    fn a_captcha_step_is_unsupported_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let mut fixture = EzvizFixture::with_mfa();
        fixture.captcha = Some("ABCD".into());
        let engine = engine_in(dir.path(), &vault, fixture);
        // The bridge asks for the picture right after the password.
        let err = engine
            .sign_in_cloud(ezviz_input("FAKE-PASSWORD"))
            .unwrap_err();
        assert_eq!(err, EngineError::Unsupported);
        assert!(engine.cloud_accounts().is_empty());
    }

    #[test]
    fn accounts_and_cameras_come_back_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        {
            let engine = engine_in(dir.path(), &vault, EzvizFixture::standard());
            engine
                .sign_in_cloud(imou_input("fake-imou-app-secret"))
                .unwrap();
            engine.shutdown();
        }
        let engine = engine_in(dir.path(), &vault, EzvizFixture::standard());
        assert_eq!(engine.cloud_accounts().len(), 1);
        assert!(wait_cameras(&engine, CameraSource::Imou, 2));
    }

    #[derive(Default)]
    struct EndSink(Mutex<Vec<StreamEnd>>);

    impl VideoSink for EndSink {
        fn on_format(&self, _format: VideoFormat) {}
        fn on_access_unit(&self, _au: AccessUnit) {}
        fn on_end(&self, reason: StreamEnd) {
            self.0.lock().unwrap().push(reason);
        }
    }

    #[test]
    fn ezviz_cameras_cannot_stream_on_mobile() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let engine = engine_in(dir.path(), &vault, EzvizFixture::standard());
        engine.sign_in_cloud(ezviz_input("FAKE-PASSWORD")).unwrap();
        assert!(wait_cameras(&engine, CameraSource::Ezviz, 2));
        let cams = engine.cameras();
        let cam = cams
            .iter()
            .find(|c| c.source == CameraSource::Ezviz)
            .unwrap();
        assert!(!cam.has_live, "EZVIZ video needs the Windows helper");

        let sink = Arc::new(EndSink::default());
        match engine.start_live(cam.id.clone(), LiveQuality::Sub, sink.clone()) {
            Err(e) => assert_eq!(e, EngineError::Unsupported),
            Ok(stream) => {
                let deadline = Instant::now() + Duration::from_secs(10);
                while sink.0.lock().unwrap().is_empty() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                stream.stop();
                assert_eq!(sink.0.lock().unwrap().as_slice(), [StreamEnd::Unsupported]);
            }
        }
    }
}
