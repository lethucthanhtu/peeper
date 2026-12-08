//! Provider implementation backed by a bridge process.
//!
//! [`BridgeProvider`] maps camdeck-bridge/1 onto the core seams: `devices.list` becomes
//! [`Provider::devices`], each wire device becomes a [`BridgeDevice`] (live, PTZ, snapshot),
//! and bridge notifications become [`ProviderEvent`]s. Account credentials live in the
//! [`SecretStore`] under `bridge/<bridge>/<account>/<key>`; account and device-key refs are
//! saved in the [`BridgeAccountStore`] for offline cleanup.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::caps::{
    AudioCaps, CameraSettingKey, CameraSettingValue, Capabilities, CapabilityKind, Codec,
    ControlCaps, DefenceMode, DeviceInfo, DeviceSettingsCaps, EventCaps, EventKind, LiveCaps,
    NightVisionMode, PlaybackCaps, PtzCaps, QuickControl, SENSITIVITY_MAX, SENSITIVITY_MIN,
    SnapshotCaps, StorageCard, StorageState, StreamId, StreamInfo,
};
use camdeck_core::error::Error;
use camdeck_core::ids::{AlarmId, CredentialRef, DeviceId, PresetId, ProviderId, SessionId};
use camdeck_core::secret::{AuthSecret, RtspAuth, SecretError, SecretStore, SecretString};
use camdeck_core::source::{QuirkSet, RtspUrl, SourceDescriptor};
use camdeck_core::sync::lock;
use camdeck_core::traits::{
    AlarmEvent, BoxFuture, CameraSettings, DetectionAreas, Device, DeviceSpec, Events, Image,
    LiveStream, Maintenance, Playback, PlaybackSegment, PlaybackSource, Preset, Provider,
    ProviderCapabilities, ProviderEvent, ProviderHealth, Ptz, PtzVelocity, QuickControls, Snapshot,
    StreamEndReason, StreamSession,
};
use secrecy::ExposeSecret;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use super::manifest::SerialRule;
use super::rpc::{RpcClient, default_timeout};
use super::supervisor::{AccountReplay, BridgeState, SupervisorHandle};
use crate::proto::methods::{
    self as m, AccountConnectParams, AccountIdParams, AreaKind, CredentialsUpdated,
    DetectionAreaValue, DeviceIdParams, DevicesList, DevicesListParams, EventAlarm,
    EventsListParams, EventsListResult, EventsPictureParams, EventsSubscribeParams,
    LoginCancelParams, LoginStartParams, LoginSubmitParams, LoginValue, PlaybackListParams,
    PlaybackListResult, PlaybackOpenParams, PresetGoto, PresetRenameParams, PresetSetParams,
    PresetSetResult, PresetsList, PtzMoveParams, PtzPointParams, SecretValue, SessionParams,
    SettingKey, SettingResult, SettingValue, SettingsGetParams, SettingsSetParams,
    SnapshotGetParams, SnapshotGetResult, StorageResult, StreamEnded, StreamKind, StreamOpenParams,
    StreamOpenResult, WireAlarm, WireAuth, WireCodec, WireDevice,
};

/// The login steps and fields [`BridgeProvider`]'s login methods deal in.
pub use crate::proto::methods::{FieldKind, LoginField, LoginImage, LoginStep};

/// The login flow v1 offers.
const LOGIN_FLOW: &str = "user_input";

/// `values` as `login.submit` values: the fields in `secret_fields` as secrets, the others
/// as text.
fn login_values(
    values: BTreeMap<String, SecretString>,
    secret_fields: &HashSet<String>,
) -> BTreeMap<String, LoginValue> {
    values
        .into_iter()
        .map(|(k, v)| {
            let v = v.expose_secret().to_owned();
            let v = if secret_fields.contains(&k) {
                LoginValue::Secret(SecretValue { secret: v })
            } else {
                LoginValue::Text(v)
            };
            (k, v)
        })
        .collect()
}

/// Capacity of the provider event channel. Large enough for the alarm history a bridge
/// sends right after `events.subscribe` (EZVIZ: at most 10 pages of 30) to arrive in
/// one burst without the listener lagging and dropping alarms.
const EVENT_CAPACITY: usize = 512;

// ---- Account metadata -------------------------------------------------------------------

/// Re-exported from core, which holds the seam so `camdeck-config` implements it without
/// depending on `camdeck-bridge`.
pub use camdeck_core::accounts::{BridgeAccountMeta, BridgeAccountStore};

/// In-memory [`BridgeAccountStore`] for tests.
#[derive(Debug, Default)]
pub struct InMemoryBridgeAccounts {
    map: Mutex<BTreeMap<String, Vec<BridgeAccountMeta>>>,
}

impl InMemoryBridgeAccounts {
    pub fn new() -> Self {
        Self::default()
    }
}

impl BridgeAccountStore for InMemoryBridgeAccounts {
    fn accounts(&self, bridge_id: &str) -> Vec<BridgeAccountMeta> {
        let map = lock(&self.map);
        map.get(bridge_id).cloned().unwrap_or_default()
    }

    fn save_account(&self, bridge_id: &str, meta: BridgeAccountMeta) -> Result<(), Error> {
        let mut map = lock(&self.map);
        let list = map.entry(bridge_id.to_owned()).or_default();
        match list.iter_mut().find(|a| a.account_id == meta.account_id) {
            Some(slot) => *slot = meta,
            None => list.push(meta),
        }
        Ok(())
    }

    fn remove_account(&self, bridge_id: &str, account_id: &str) -> Result<(), Error> {
        let mut map = lock(&self.map);
        if let Some(list) = map.get_mut(bridge_id) {
            list.retain(|a| a.account_id != account_id);
        }
        Ok(())
    }
}

/// Reads stored accounts and their secrets; the supervisor replays them after every start.
pub struct BridgeAccounts {
    bridge_id: String,
    store: Arc<dyn SecretStore>,
    accounts: Arc<dyn BridgeAccountStore>,
}

impl BridgeAccounts {
    pub fn new(
        bridge_id: String,
        store: Arc<dyn SecretStore>,
        accounts: Arc<dyn BridgeAccountStore>,
    ) -> Self {
        Self {
            bridge_id,
            store,
            accounts,
        }
    }
}

impl AccountReplay for BridgeAccounts {
    fn accounts(&self) -> Vec<(String, BTreeMap<String, SecretString>)> {
        self.accounts
            .accounts(&self.bridge_id)
            .into_iter()
            .filter_map(|meta| {
                let creds = read_credentials(self.store.as_ref(), &meta)?;
                Some((meta.account_id, creds))
            })
            .collect()
    }
}

/// The secrets of one account keyed by credential name, `None` if any is missing.
fn read_credentials(
    store: &dyn SecretStore,
    meta: &BridgeAccountMeta,
) -> Option<BTreeMap<String, SecretString>> {
    let mut creds = BTreeMap::new();
    for r in &meta.credential_refs {
        if r.starts_with("device-key/") {
            continue;
        }
        let key = r.rsplit('/').next().unwrap_or(r);
        match store.get(&CredentialRef::new(r.as_str())) {
            Ok(s) => {
                creds.insert(key.to_owned(), s);
            }
            Err(e) => {
                tracing::warn!(account = %meta.account_id, error = %e, "bridge credential unreadable");
                return None;
            }
        }
    }
    Some(creds)
}

fn secret_error(e: SecretError) -> Error {
    Error::SecretStoreUnavailable(e.to_string())
}

/// Secret-store key for a per-device encryption key / verification code.
pub fn device_key_ref(id: &DeviceId) -> CredentialRef {
    CredentialRef::new(format!("device-key/{}", id.as_str().replace(':', "/")))
}

// ---- Provider ---------------------------------------------------------------------------

/// State shared by the provider, its devices and its notification task.
struct Inner {
    sup: SupervisorHandle,
    bridge_id: String,
    provider_id: ProviderId,
    store: Arc<dyn SecretStore>,
    accounts: Arc<dyn BridgeAccountStore>,
    events: broadcast::Sender<ProviderEvent>,
    account_devices: Mutex<BTreeMap<String, Vec<DeviceId>>>,
    account_meta_lock: Mutex<()>,
    /// The manifest's serial rule, for devices listed without a `serial`.
    serial: Option<SerialRule>,
}

/// A [`Provider`] whose devices live behind a supervised bridge process.
pub struct BridgeProvider {
    inner: Arc<Inner>,
    task: JoinHandle<()>,
}

impl Drop for BridgeProvider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl BridgeProvider {
    /// Must be called inside a Tokio runtime: it spawns the notification task. `serial` is
    /// the manifest's serial rule (bp §2.1).
    pub fn new(
        sup: SupervisorHandle,
        bridge_id: String,
        store: Arc<dyn SecretStore>,
        accounts: Arc<dyn BridgeAccountStore>,
        serial: Option<SerialRule>,
    ) -> Self {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let inner = Arc::new(Inner {
            provider_id: ProviderId::bridge(&bridge_id),
            sup,
            bridge_id,
            store,
            accounts,
            events,
            account_devices: Mutex::new(BTreeMap::new()),
            account_meta_lock: Mutex::new(()),
            serial,
        });
        // Subscribe before spawning so nothing sent after `new` returns is missed.
        let notes = inner.sup.notifications();
        let transitions = inner.sup.transitions();
        let task = tokio::spawn(pump(inner.clone(), notes, transitions));
        Self { inner, task }
    }

    /// Starts a login. A `display_and_wait` step is cancelled: v1 has no UI for it.
    pub async fn login_start(&self, params: LoginStartParams) -> Result<LoginStep, Error> {
        let step = self.inner.call(m::LOGIN_START, params).await?;
        self.inner.login_step(step).await
    }

    /// Submits the fields of a `user_input` step.
    pub async fn login_submit(&self, params: LoginSubmitParams) -> Result<LoginStep, Error> {
        let step = self.inner.call(m::LOGIN_SUBMIT, params).await?;
        self.inner.login_step(step).await
    }

    /// Starts the `user_input` login flow, the one v1 offers.
    pub async fn start_login(&self) -> Result<LoginStep, Error> {
        self.login_start(LoginStartParams {
            flow: LOGIN_FLOW.into(),
        })
        .await
    }

    /// Submits the field values of a `user_input` step; the fields named in `secret_fields`
    /// go to the bridge as secrets, the others as text.
    pub async fn submit_login(
        &self,
        login_id: &str,
        values: BTreeMap<String, SecretString>,
        secret_fields: &HashSet<String>,
    ) -> Result<LoginStep, Error> {
        self.login_submit(LoginSubmitParams {
            login_id: login_id.to_owned(),
            values: login_values(values, secret_fields),
        })
        .await
    }

    pub async fn login_cancel(&self, login_id: &str) -> Result<(), Error> {
        self.inner.login_cancel(login_id).await
    }

    /// Connects a stored account with its stored credentials.
    pub async fn account_connect(&self, account_id: &str) -> Result<(), Error> {
        let meta = self
            .inner
            .accounts
            .accounts(&self.inner.bridge_id)
            .into_iter()
            .find(|a| a.account_id == account_id)
            .ok_or_else(|| Error::Internal(format!("unknown bridge account {account_id}")))?;
        let store = self.inner.store.clone();
        let creds = tokio::task::spawn_blocking(move || read_credentials(store.as_ref(), &meta))
            .await
            .map_err(|e| Error::Internal(e.to_string()))?
            .ok_or_else(|| Error::SecretStoreUnavailable("account credentials missing".into()))?;
        let credentials = creds
            .into_iter()
            .map(|(k, v)| {
                let secret = SecretValue {
                    secret: v.expose_secret().to_owned(),
                };
                (k, secret)
            })
            .collect();
        let params = AccountConnectParams {
            account_id: account_id.to_owned(),
            credentials,
        };
        self.inner
            .call::<_, Value>(m::ACCOUNT_CONNECT, params)
            .await?;
        self.inner.subscribe_events().await;
        Ok(())
    }

    /// Persists an account's device-key ref so offline sign-out can remove it without
    /// depending on the bridge's current device list.
    pub fn track_device_key_ref(&self, id: &DeviceId) -> Result<(), Error> {
        let account_id = lock(&self.inner.account_devices)
            .iter()
            .find_map(|(account, devices)| devices.contains(id).then(|| account.clone()));
        let Some(account_id) = account_id else {
            return Ok(());
        };
        self.persist_device_key_ref(&account_id, id)
    }

    fn persist_device_key_ref(&self, account_id: &str, id: &DeviceId) -> Result<(), Error> {
        let _guard = lock(&self.inner.account_meta_lock);
        let Some(mut meta) = self
            .inner
            .accounts
            .accounts(&self.inner.bridge_id)
            .into_iter()
            .find(|account| account.account_id == account_id)
        else {
            return Err(Error::Internal(
                "camera account metadata disappeared before key indexing".into(),
            ));
        };
        let key_ref = device_key_ref(id).as_str().to_owned();
        if !meta.credential_refs.contains(&key_ref) {
            meta.credential_refs.push(key_ref);
            self.inner
                .accounts
                .save_account(&self.inner.bridge_id, meta)?;
        }
        Ok(())
    }

    pub async fn account_disconnect(&self, account_id: &str) -> Result<(), Error> {
        let params = AccountIdParams {
            account_id: account_id.to_owned(),
        };
        self.inner
            .call::<_, Value>(m::ACCOUNT_DISCONNECT, params)
            .await?;
        Ok(())
    }

    /// Logs out remotely and clears local secrets, retaining refs whose deletion fails.
    pub async fn account_logout(&self, account_id: &str) -> Result<(), Error> {
        let mut device_refs: Vec<_> = lock(&self.inner.account_devices)
            .get(account_id)
            .into_iter()
            .flatten()
            .map(device_key_ref)
            .collect();
        device_refs.extend(
            self.inner
                .call::<_, DevicesList>(
                    m::DEVICES_LIST,
                    DevicesListParams {
                        account_id: Some(account_id.to_owned()),
                    },
                )
                .await
                .ok()
                .map(|list| {
                    list.devices
                        .into_iter()
                        .filter(|device| device.account_id == account_id)
                        .filter_map(|device| self.inner.device_id(&device.id).ok())
                        .map(|id| device_key_ref(&id))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
        );
        let params = AccountIdParams {
            account_id: account_id.to_owned(),
        };
        let remote_result = self.inner.call::<_, Value>(m::ACCOUNT_LOGOUT, params).await;
        let inner = self.inner.clone();
        let account_id = account_id.to_owned();
        let cleanup = tokio::task::spawn_blocking(move || {
            let _guard = lock(&inner.account_meta_lock);
            let mut account = inner
                .accounts
                .accounts(&inner.bridge_id)
                .into_iter()
                .find(|account| account.account_id == account_id);
            let mut refs = account
                .as_ref()
                .into_iter()
                .flat_map(|account| account.credential_refs.iter().cloned())
                .chain(device_refs.into_iter().map(|r| r.as_str().to_owned()));
            let mut seen = HashSet::new();
            let refs = refs
                .by_ref()
                .map(CredentialRef::new)
                .filter(|r| seen.insert(r.clone()));
            let mut failed_refs = Vec::new();
            let mut first_error = None;
            for r in refs {
                match inner.store.delete(&r) {
                    Ok(()) | Err(SecretError::NotFound) => {}
                    Err(e) => {
                        failed_refs.push(r.as_str().to_owned());
                        if first_error.is_none() {
                            first_error = Some(secret_error(e));
                        }
                    }
                }
            }
            let metadata_result = if failed_refs.is_empty() {
                inner.accounts.remove_account(&inner.bridge_id, &account_id)
            } else {
                let account = account.get_or_insert_with(|| BridgeAccountMeta {
                    account_id: account_id.clone(),
                    display_name: account_id.clone(),
                    credential_refs: Vec::new(),
                });
                account.credential_refs = failed_refs;
                inner
                    .accounts
                    .save_account(&inner.bridge_id, account.clone())
            };
            lock(&inner.account_devices).remove(&account_id);
            metadata_result?;
            first_error.map_or(Ok(()), Err)
        })
        .await
        .map_err(|e| Error::Internal(e.to_string()))?;
        cleanup?;
        remote_result.map(|_| ())
    }

    /// Registers a secret with the bridge's stderr redactor (for example a freshly entered
    /// per-device verification code).
    pub fn add_redacted_secret(&self, secret: &SecretString) {
        self.inner.sup.redactor().add_secret(secret);
    }
}

impl Inner {
    fn client(&self) -> Result<Arc<RpcClient>, Error> {
        self.sup.client().ok_or(Error::Offline { device: None })
    }

    async fn call<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: P,
    ) -> Result<R, Error> {
        self.client()?
            .call(method, params, default_timeout(method))
            .await
    }

    async fn login_cancel(&self, login_id: &str) -> Result<(), Error> {
        let params = LoginCancelParams {
            login_id: login_id.to_owned(),
        };
        self.call::<_, Value>(m::LOGIN_CANCEL, params).await?;
        Ok(())
    }

    async fn login_step(&self, step: LoginStep) -> Result<LoginStep, Error> {
        match step {
            LoginStep::DisplayAndWait { login_id, .. } => {
                if let Err(e) = self.login_cancel(&login_id).await {
                    tracing::warn!(error = %e, "login.cancel failed");
                }
                Err(Error::NotSupported {
                    capability: CapabilityKind::Other,
                })
            }
            LoginStep::Complete {
                login_id,
                account_id,
                display_name,
                credentials,
            } => {
                let mut refs = self
                    .store_credentials(&account_id, credentials.clone())
                    .await?;
                let _guard = lock(&self.account_meta_lock);
                if let Some(existing) = self
                    .accounts
                    .accounts(&self.bridge_id)
                    .into_iter()
                    .find(|account| account.account_id == account_id)
                {
                    refs.extend(
                        existing
                            .credential_refs
                            .into_iter()
                            .filter(|r| r.starts_with("device-key/")),
                    );
                }
                let meta = BridgeAccountMeta {
                    display_name: display_name.clone().unwrap_or_else(|| account_id.clone()),
                    account_id: account_id.clone(),
                    credential_refs: refs,
                };
                self.accounts.save_account(&self.bridge_id, meta)?;
                drop(_guard);
                // Connect right away: the bridge only lists the cameras of connected
                // accounts, and replay runs only when the bridge starts. A failed connect
                // keeps the saved account; the user can retry with "Kết nối".
                let params = AccountConnectParams {
                    account_id: account_id.clone(),
                    credentials: credentials.clone(),
                };
                if let Err(e) = self.call::<_, Value>(m::ACCOUNT_CONNECT, params).await {
                    tracing::warn!(account = %account_id, error = %e, "account.connect after login failed");
                } else {
                    self.subscribe_events().await;
                }
                Ok(LoginStep::Complete {
                    login_id,
                    account_id,
                    display_name,
                    credentials,
                })
            }
            step @ LoginStep::UserInput { .. } => Ok(step),
        }
    }

    /// Writes every credential to the store and the redactor; returns the ref strings.
    async fn store_credentials(
        &self,
        account_id: &str,
        credentials: BTreeMap<String, SecretValue>,
    ) -> Result<Vec<String>, Error> {
        // The ids come from an untrusted bridge and become parts of a secret-store key.
        if !is_ref_part(account_id) || !credentials.keys().all(|k| is_ref_part(k)) {
            return Err(Error::Protocol(
                "bridge sent an unusable account id or credential key".into(),
            ));
        }
        let redactor = self.sup.redactor();
        let entries: Vec<(CredentialRef, SecretString)> = credentials
            .into_iter()
            .map(|(key, v)| {
                let secret = SecretString::from(v.secret);
                redactor.add_secret(&secret);
                (
                    CredentialRef::bridge(&self.bridge_id, account_id, &key),
                    secret,
                )
            })
            .collect();
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            entries
                .into_iter()
                .map(|(r, s)| {
                    store.set(&r, &s).map_err(secret_error)?;
                    Ok(r.as_str().to_owned())
                })
                .collect()
        })
        .await
        .map_err(|e| Error::Internal(e.to_string()))?
    }

    /// `account.credentialsUpdated`: store the new secrets under the account's refs.
    async fn credentials_updated(&self, update: CredentialsUpdated) -> Result<(), Error> {
        // The bridge is untrusted: only an account this app tracks may get secret-store entries,
        // and one update stays small, so a bridge cannot fill the store with made-up entries.
        let is_tracked = self
            .accounts
            .accounts(&self.bridge_id)
            .into_iter()
            .any(|account| account.account_id == update.account_id);
        if !is_tracked {
            return Err(Error::Protocol(
                "bridge updated credentials of an unknown account".into(),
            ));
        };
        if update.credentials.len() > MAX_CREDENTIAL_KEYS {
            return Err(Error::Protocol(
                "bridge sent too many credential keys".into(),
            ));
        }
        let refs = self
            .store_credentials(&update.account_id, update.credentials)
            .await?;
        let _guard = lock(&self.account_meta_lock);
        let Some(mut meta) = self
            .accounts
            .accounts(&self.bridge_id)
            .into_iter()
            .find(|account| account.account_id == update.account_id)
        else {
            return Err(Error::Protocol(
                "bridge updated credentials of an unknown account".into(),
            ));
        };
        let before = meta.credential_refs.len();
        for r in refs {
            if !meta.credential_refs.contains(&r) {
                meta.credential_refs.push(r);
            }
        }
        if meta.credential_refs.len() != before {
            self.accounts.save_account(&self.bridge_id, meta)?;
        }
        Ok(())
    }

    fn emit(&self, ev: ProviderEvent) {
        // No subscribers is fine.
        let _ = self.events.send(ev);
    }

    /// Subscribes to every device and kind of every account (bp §8, ADR-0016). Best effort:
    /// a bridge with no `events` capability answers −32010, which is not an error worth
    /// surfacing since most accounts simply have no alarms.
    async fn subscribe_events(&self) {
        let params = EventsSubscribeParams {
            device_ids: Vec::new(),
            kinds: Vec::new(),
        };
        if let Err(e) = self.call::<_, Value>(m::EVENTS_SUBSCRIBE, params).await {
            tracing::debug!(error = %e, "events.subscribe not available");
        }
    }

    /// Maps a [`WireAlarm`] to the core's brand-blind [`AlarmEvent`]. The device id must
    /// carry this bridge's prefix (bp §5); any other error is `Protocol`, never panics,
    /// since the payload comes from an untrusted bridge process.
    fn map_alarm(&self, a: &WireAlarm) -> Result<AlarmEvent, Error> {
        Ok(AlarmEvent {
            id: AlarmId::new(a.id.clone()),
            device_id: self.device_id(&a.device_id)?,
            kind: EventKind::from(a.kind.as_str()),
            at: parse_rfc3339(&a.at)
                .ok_or_else(|| Error::Protocol(format!("invalid alarm time {:?}", a.at)))?,
            has_picture: a.has_picture,
        })
    }

    fn vendor_serial(&self, wire_id: &str) -> Option<String> {
        vendor_serial(&self.bridge_id, self.serial.as_ref(), wire_id)
    }

    fn device_id(&self, wire_id: &str) -> Result<DeviceId, Error> {
        wire_id
            .strip_prefix(&self.bridge_id)
            .and_then(|r| r.strip_prefix(':'))
            .filter(|r| !r.is_empty())
            .map(|rest| DeviceId::bridge(&self.bridge_id, rest))
            .ok_or_else(|| {
                Error::Protocol(format!(
                    "device id {wire_id:?} lacks the bridge prefix {:?}",
                    self.bridge_id
                ))
            })
    }
}

/// Session ids carry the generation of the bridge process that issued them: wire ids restart
/// at every spawn, so `s-1` of one process must never be confused with `s-1` of the next.
fn session_id(wire: &str, generation: u64) -> SessionId {
    SessionId::new(format!("{wire}@{generation}"))
}

fn split_session(id: &SessionId) -> Option<(&str, u64)> {
    let (wire, generation) = id.as_str().rsplit_once('@')?;
    Some((wire, generation.parse().ok()?))
}

/// Maps bridge notifications and supervisor states to provider events.
async fn pump(
    inner: Arc<Inner>,
    mut notes: broadcast::Receiver<(String, Value)>,
    mut transitions: broadcast::Receiver<BridgeState>,
) {
    loop {
        tokio::select! {
            note = notes.recv() => match note {
                Ok((method, params)) => on_notification(&inner, &method, params).await,
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(skipped = n, "bridge notifications lagged");
                    inner.emit(ProviderEvent::DevicesChanged);
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
            state = transitions.recv() => match state {
                Ok(state) => {
                    if let Some(health) = health_of(state) {
                        inner.emit(ProviderEvent::Health(health));
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let state = *inner.sup.state().borrow();
                    if let Some(health) = health_of(state) {
                        inner.emit(ProviderEvent::Health(health));
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

fn health_of(state: BridgeState) -> Option<ProviderHealth> {
    match state {
        BridgeState::Starting => None,
        BridgeState::Running => Some(ProviderHealth::Running),
        BridgeState::Incompatible => Some(ProviderHealth::Incompatible),
        BridgeState::Disabled => Some(ProviderHealth::Disabled),
        BridgeState::Crashed => Some(ProviderHealth::Unavailable {
            reason: "bridge crashed".into(),
        }),
        BridgeState::Backoff(d) => Some(ProviderHealth::Unavailable {
            reason: format!("bridge restarting in {} s", d.as_secs()),
        }),
    }
}

/// The event a `stream.ended` becomes: `auth` asks for the key again, every other reason
/// travels with the end so the tile can say why it is retrying.
fn ended_event(id: SessionId, reason: Option<&str>) -> ProviderEvent {
    if reason == Some("auth") {
        ProviderEvent::StreamAuthFailed(id)
    } else {
        ProviderEvent::StreamEnded(id, StreamEndReason::from_wire(reason))
    }
}

/// Longest account id or credential key accepted from a bridge.
const MAX_REF_PART: usize = 128;

/// Most credential keys one `account.credentialsUpdated` may carry. The bridges send 4 at most
/// (EZVIZ session, refresh session, API domain, feature code).
const MAX_CREDENTIAL_KEYS: usize = 16;

/// True when `part` is safe as one segment of `bridge/<bridge>/<account>/<key>`: not empty,
/// not too long, no separators or control characters, not `.` or `..`.
fn is_ref_part(part: &str) -> bool {
    !part.is_empty()
        && part.chars().count() <= MAX_REF_PART
        && part != "."
        && part != ".."
        && !part.contains(['/', '\\'])
        && !part.chars().any(char::is_control)
}

async fn on_notification(inner: &Inner, method: &str, params: Value) {
    match method {
        m::DEVICES_CHANGED | m::ACCOUNT_STATE => inner.emit(ProviderEvent::DevicesChanged),
        m::STREAM_ENDED => match serde_json::from_value::<StreamEnded>(params) {
            Ok(ended) => {
                let id = session_id(&ended.session_id, inner.sup.generation());
                inner.emit(ended_event(id, ended.reason.as_deref()));
            }
            // The error text may quote the params, which come from an untrusted bridge.
            Err(_) => tracing::warn!("malformed stream.ended"),
        },
        m::ACCOUNT_CREDENTIALS_UPDATED => {
            match serde_json::from_value::<CredentialsUpdated>(params) {
                Ok(update) => {
                    if let Err(e) = inner.credentials_updated(update).await {
                        tracing::warn!(error = %e, "storing updated bridge credentials failed");
                    }
                }
                // The error text may quote the params, which hold secrets.
                Err(_) => tracing::warn!("malformed account.credentialsUpdated"),
            }
        }
        m::EVENT_ALARM => match serde_json::from_value::<EventAlarm>(params) {
            Ok(note) => match inner.map_alarm(&note.alarm) {
                Ok(alarm) => inner.emit(ProviderEvent::Alarm(alarm)),
                Err(_) => tracing::warn!("rejected event.alarm"),
            },
            Err(_) => tracing::warn!("malformed event.alarm"),
        },
        _ => {}
    }
}

impl Provider for BridgeProvider {
    fn id(&self) -> &ProviderId {
        &self.inner.provider_id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            discovery: false,
            add_device: false,
        }
    }

    fn devices(&self) -> BoxFuture<'_, Result<Vec<Arc<dyn Device>>, Error>> {
        Box::pin(async move {
            let list: DevicesList = self
                .inner
                .call(m::DEVICES_LIST, DevicesListParams { account_id: None })
                .await?;
            let mut by_account = BTreeMap::<String, Vec<DeviceId>>::new();
            let mut listed_devices = Vec::new();
            for device in &list.devices {
                if let Ok(id) = self.inner.device_id(&device.id) {
                    by_account
                        .entry(device.account_id.clone())
                        .or_default()
                        .push(id.clone());
                    listed_devices.push((device.account_id.clone(), id));
                }
            }
            *lock(&self.inner.account_devices) = by_account;
            let store = self.inner.store.clone();
            let devices_with_keys = tokio::task::spawn_blocking(move || {
                listed_devices
                    .into_iter()
                    .filter(|(_, id)| store.get(&device_key_ref(id)).is_ok())
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(|error| Error::Internal(error.to_string()))?;
            for (account_id, id) in devices_with_keys {
                if let Err(error) = self.persist_device_key_ref(&account_id, &id) {
                    tracing::warn!(error = %error, "could not persist a discovered camera key reference");
                }
            }
            list.devices
                .into_iter()
                .map(|d| BridgeDevice::new(self.inner.clone(), d).map(|d| Arc::new(d) as _))
                .collect()
        })
    }

    fn add_device(&self, _spec: DeviceSpec) -> BoxFuture<'_, Result<Arc<dyn Device>, Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: CapabilityKind::Other,
            })
        })
    }

    fn update_device<'a>(
        &'a self,
        _id: &'a DeviceId,
        _spec: DeviceSpec,
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: CapabilityKind::Other,
            })
        })
    }

    fn remove_device<'a>(&'a self, _id: &'a DeviceId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async {
            Err(Error::NotSupported {
                capability: CapabilityKind::Other,
            })
        })
    }

    fn subscribe(&self) -> broadcast::Receiver<ProviderEvent> {
        self.inner.events.subscribe()
    }
}

// ---- Device -----------------------------------------------------------------------------

/// One bridge device. The wire id (`<bridge>:<vendor>`) is what the bridge is called with.
pub struct BridgeDevice {
    inner: Arc<Inner>,
    id: DeviceId,
    wire_id: String,
    /// The owning account, for checking the credential refs the bridge names.
    account_id: String,
    info: DeviceInfo,
    caps: Capabilities,
    /// The wire flags, for `settings.get` / `settings.set` checks.
    controls: m::ControlCaps,
}

impl BridgeDevice {
    fn new(inner: Arc<Inner>, d: WireDevice) -> Result<Self, Error> {
        let id = inner.device_id(&d.id)?;
        let caps = map_caps(&d);
        let mut info = map_info(&d);
        if info.serial.is_none() {
            info.serial = inner.vendor_serial(&d.id);
        }
        Ok(Self {
            inner,
            id,
            wire_id: d.id,
            account_id: d.account_id,
            info,
            caps,
            controls: d.capabilities.controls,
        })
    }

    /// `settings.get` (bp §8, v1.2): the current value of one setting.
    pub async fn setting_get(&self, key: SettingKey) -> Result<SettingValue, Error> {
        self.check_settings_feature()?;
        check_setting(&self.controls, key, None)?;
        let params = SettingsGetParams {
            device_id: self.wire_id.clone(),
            key,
        };
        let r: SettingResult = self.call(m::SETTINGS_GET, params).await?;
        Ok(r.value)
    }

    /// `settings.set` (bp §8, v1.2): changes one setting and returns the value in effect.
    pub async fn setting_set(
        &self,
        key: SettingKey,
        value: SettingValue,
    ) -> Result<SettingValue, Error> {
        self.check_settings_feature()?;
        check_setting(&self.controls, key, Some(&value))?;
        let params = SettingsSetParams {
            device_id: self.wire_id.clone(),
            key,
            value,
        };
        let r: SettingResult = self.call(m::SETTINGS_SET, params).await?;
        if r.unverified {
            // The bridge could not check the way it wrote the value; the key is all it says.
            tracing::warn!(key = ?r.key, "setting written but not verified by the bridge");
        }
        Ok(r.value)
    }

    /// `settings.*` needs the `settings` feature (bp §4.3), not only the device flags.
    fn check_settings_feature(&self) -> Result<(), Error> {
        if self.inner.sup.has_feature(m::FEATURE_SETTINGS) {
            Ok(())
        } else {
            Err(Error::NotSupported {
                capability: CapabilityKind::Other,
            })
        }
    }

    fn device_params(&self) -> DeviceIdParams {
        DeviceIdParams {
            device_id: self.wire_id.clone(),
        }
    }

    /// A call whose `Offline` error names this device.
    async fn call<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: P,
    ) -> Result<R, Error> {
        self.inner.call(method, params).await.map_err(|e| match e {
            Error::Offline { device: None } => Error::Offline {
                device: Some(self.id.clone()),
            },
            e => e,
        })
    }
}

/// Refuses a setting the device does not advertise, or a value of the wrong type, before
/// it reaches the bridge.
fn check_setting(
    controls: &m::ControlCaps,
    key: SettingKey,
    value: Option<&SettingValue>,
) -> Result<(), Error> {
    if !key.supported_by(controls) {
        return Err(Error::NotSupported {
            capability: CapabilityKind::Other,
        });
    }
    if let Some(v) = value
        && v.value_type() != key.value_type()
    {
        return Err(Error::Protocol(format!(
            "setting {key:?} takes {:?}, got {:?}",
            key.value_type(),
            v.value_type()
        )));
    }
    if let Some(SettingValue::Area(a)) = value
        && !a.is_valid()
    {
        return Err(Error::Protocol(
            "detectionArea: size or cells are invalid".into(),
        ));
    }
    Ok(())
}

fn map_codec(c: &WireCodec) -> Option<Codec> {
    match c {
        WireCodec::H264 => Some(Codec::H264),
        WireCodec::H265 => Some(Codec::H265),
        WireCodec::Mjpeg => None,
    }
}

/// The serial `rule` reads from the vendor part of a `<bridge>:<vendor>` wire id.
fn vendor_serial(bridge_id: &str, rule: Option<&SerialRule>, wire_id: &str) -> Option<String> {
    let vendor = wire_id
        .strip_prefix(bridge_id)
        .and_then(|r| r.strip_prefix(':'))?;
    rule?.serial_of(vendor).map(str::to_owned)
}

fn map_info(d: &WireDevice) -> DeviceInfo {
    DeviceInfo {
        name: d.name.clone(),
        manufacturer: d.manufacturer.clone(),
        model: d.model.clone(),
        firmware: d.firmware.clone(),
        serial: d.serial.clone(),
        online: d.online,
        wifi_signal: d.wifi_signal.map(|s| s.min(100)),
    }
}

fn map_caps(d: &WireDevice) -> Capabilities {
    let c = &d.capabilities;
    Capabilities {
        live: c.live.as_ref().map(|l| LiveCaps {
            streams: l
                .streams
                .iter()
                .map(|s| StreamInfo {
                    id: StreamId::from(s.name.as_str()),
                    codec: map_codec(&s.codec),
                    width: s.width,
                    height: s.height,
                })
                .collect(),
        }),
        ptz: c.ptz.as_ref().map(|p| PtzCaps {
            continuous: p.continuous,
            presets: p.presets,
            absolute: p.absolute,
            relative: p.relative,
            tap_to_point: p.tap_to_point,
            preset_names: p.preset_names,
        }),
        snapshot: c.snapshot.then_some(SnapshotCaps { device_side: true }),
        audio: c.audio.as_ref().map(|a| AudioCaps {
            listen: a.listen,
            talk: a.talk,
        }),
        playback: c.playback.as_ref().map(|p| PlaybackCaps {
            sd: p.sd,
            cloud: p.cloud,
            sd_card: p.sd_card,
        }),
        events: c.events.as_ref().map(|e| EventCaps {
            kinds: e
                .kinds
                .iter()
                .map(|k| EventKind::from(k.as_str()))
                .collect(),
        }),
        controls: map_controls(&c.controls),
        probed_at: Some(SystemTime::now()),
    }
}

fn map_controls(c: &m::ControlCaps) -> ControlCaps {
    // Exhaustive on purpose: a new wire field fails to compile here until it is mapped.
    let m::ControlCaps {
        privacy,
        siren,
        alarm_light,
        image_flip,
        night_vision,
        night_vision_modes: wire_night_vision_modes,
        detection_sensitivity,
        human_detection,
        vehicle_detection,
        defence_mode,
        tracking,
        device_settings,
        clip_export,
        detection_area,
    } = c;
    let mut night_vision_modes = Vec::new();
    if *night_vision {
        for raw in wire_night_vision_modes {
            if let Some(mode) = NightVisionMode::from_wire(raw)
                && !night_vision_modes.contains(&mode)
            {
                night_vision_modes.push(mode);
            }
        }
        if night_vision_modes.is_empty() {
            night_vision_modes.extend(NightVisionMode::ALL);
        }
    }
    ControlCaps {
        privacy: *privacy,
        siren: *siren,
        alarm_light: *alarm_light,
        image_flip: *image_flip,
        night_vision: *night_vision,
        night_vision_modes,
        detection_sensitivity: *detection_sensitivity,
        human_detection: *human_detection,
        vehicle_detection: *vehicle_detection,
        defence_mode: *defence_mode,
        tracking: *tracking,
        device_settings: device_settings.as_ref().map(
            |&m::DeviceSettingsCaps {
                 reboot,
                 storage,
                 status_led,
             }| DeviceSettingsCaps {
                reboot,
                storage,
                status_led,
            },
        ),
        clip_export: *clip_export,
        detection_area: *detection_area,
        // Bridges write the area through settings.set (bp §8.1).
        detection_area_read_only: false,
    }
}

impl Device for BridgeDevice {
    fn id(&self) -> &DeviceId {
        &self.id
    }

    fn info(&self) -> DeviceInfo {
        self.info.clone()
    }

    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }

    fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
        Box::pin(async move {
            let list: DevicesList = self
                .call(m::DEVICES_LIST, DevicesListParams { account_id: None })
                .await?;
            list.devices
                .iter()
                .find(|d| d.id == self.wire_id)
                .map(map_caps)
                .ok_or_else(|| Error::Offline {
                    device: Some(self.id.clone()),
                })
        })
    }

    fn live(&self) -> Option<&dyn LiveStream> {
        self.caps.live.is_some().then_some(self as &dyn LiveStream)
    }

    fn ptz(&self) -> Option<&dyn Ptz> {
        self.caps.ptz.is_some().then_some(self as &dyn Ptz)
    }

    fn snapshot(&self) -> Option<&dyn Snapshot> {
        self.caps
            .snapshot
            .is_some()
            .then_some(self as &dyn Snapshot)
    }

    fn playback(&self) -> Option<&dyn Playback> {
        self.caps
            .playback
            .is_some_and(|p| p.sd || p.cloud)
            .then_some(self as &dyn Playback)
    }

    fn events(&self) -> Option<&dyn Events> {
        self.caps.events.is_some().then_some(self as &dyn Events)
    }

    fn quick_controls(&self) -> Option<&dyn QuickControls> {
        let any = QuickControl::ALL
            .iter()
            .any(|c| c.supported_by(&self.caps.controls));
        (any && self.inner.sup.has_feature(m::FEATURE_SETTINGS))
            .then_some(self as &dyn QuickControls)
    }

    fn camera_settings(&self) -> Option<&dyn CameraSettings> {
        let any = CameraSettingKey::ALL
            .iter()
            .any(|k| k.supported_by(&self.caps.controls));
        (any && self.inner.sup.has_feature(m::FEATURE_SETTINGS))
            .then_some(self as &dyn CameraSettings)
    }

    fn detection_area(&self) -> Option<&dyn DetectionAreas> {
        (self.controls.detection_area && self.inner.sup.has_feature(m::FEATURE_SETTINGS))
            .then_some(self as &dyn DetectionAreas)
    }

    fn maintenance(&self) -> Option<&dyn Maintenance> {
        self.controls
            .device_settings
            .as_ref()
            .is_some_and(|d| d.reboot || d.storage)
            .then_some(self as &dyn Maintenance)
    }
}

/// The `settings.*` key behind a quick control.
fn setting_key(c: QuickControl) -> SettingKey {
    match c {
        QuickControl::Privacy => SettingKey::Privacy,
        QuickControl::Tracking => SettingKey::Tracking,
        QuickControl::Siren => SettingKey::Siren,
        QuickControl::AlarmLight => SettingKey::AlarmLight,
        QuickControl::ImageFlip => SettingKey::ImageFlip,
        QuickControl::StatusLed => SettingKey::StatusLed,
    }
}

/// The `settings.*` key behind a camera setting.
fn camera_setting_key(k: CameraSettingKey) -> SettingKey {
    match k {
        CameraSettingKey::DetectionSensitivity => SettingKey::DetectionSensitivity,
        CameraSettingKey::HumanDetection => SettingKey::HumanDetection,
        CameraSettingKey::VehicleDetection => SettingKey::VehicleDetection,
        CameraSettingKey::NightVision => SettingKey::NightVision,
        CameraSettingKey::DefenceMode => SettingKey::DefenceMode,
    }
}

fn to_wire_camera_setting(
    key: CameraSettingKey,
    value: CameraSettingValue,
) -> Result<SettingValue, Error> {
    match (key, value) {
        (CameraSettingKey::DetectionSensitivity, CameraSettingValue::Sensitivity(level)) => {
            if !(SENSITIVITY_MIN..=SENSITIVITY_MAX).contains(&level) {
                return Err(Error::Protocol(format!(
                    "sensitivity {level} out of range {SENSITIVITY_MIN}..={SENSITIVITY_MAX}"
                )));
            }
            Ok(SettingValue::Level(u32::from(level)))
        }
        (
            CameraSettingKey::HumanDetection | CameraSettingKey::VehicleDetection,
            CameraSettingValue::Switch(on),
        ) => Ok(SettingValue::Switch(on)),
        (CameraSettingKey::NightVision, CameraSettingValue::NightVision(mode)) => {
            Ok(SettingValue::Mode(mode.as_str().to_owned()))
        }
        (CameraSettingKey::DefenceMode, CameraSettingValue::DefenceMode(mode)) => {
            Ok(SettingValue::Mode(mode.as_str().to_owned()))
        }
        _ => Err(Error::Protocol(format!(
            "setting {key:?} does not accept {value:?}"
        ))),
    }
}

fn from_wire_camera_setting(
    key: CameraSettingKey,
    value: SettingValue,
) -> Result<CameraSettingValue, Error> {
    match (key, value) {
        (CameraSettingKey::DetectionSensitivity, SettingValue::Level(level)) => {
            let clamped = level.clamp(u32::from(SENSITIVITY_MIN), u32::from(SENSITIVITY_MAX)) as u8;
            Ok(CameraSettingValue::Sensitivity(clamped))
        }
        (
            CameraSettingKey::HumanDetection | CameraSettingKey::VehicleDetection,
            SettingValue::Switch(on),
        ) => Ok(CameraSettingValue::Switch(on)),
        (CameraSettingKey::NightVision, SettingValue::Mode(raw)) => {
            NightVisionMode::from_wire(&raw)
                .map(CameraSettingValue::NightVision)
                .ok_or_else(|| Error::Protocol(format!("unknown nightVision mode {raw:?}")))
        }
        (CameraSettingKey::DefenceMode, SettingValue::Mode(raw)) => DefenceMode::from_wire(&raw)
            .map(CameraSettingValue::DefenceMode)
            .ok_or_else(|| Error::Protocol(format!("unknown defence mode {raw:?}"))),
        (_, other) => Err(Error::Protocol(format!(
            "unexpected value {:?} for setting {key:?}",
            other.value_type()
        ))),
    }
}

fn as_switch(v: SettingValue) -> Result<bool, Error> {
    match v {
        SettingValue::Switch(on) => Ok(on),
        other => Err(Error::Protocol(format!(
            "expected an on/off value, got {:?}",
            other.value_type()
        ))),
    }
}

impl QuickControls for BridgeDevice {
    fn get(&self, control: QuickControl) -> BoxFuture<'_, Result<bool, Error>> {
        Box::pin(async move { as_switch(self.setting_get(setting_key(control)).await?) })
    }

    fn set(&self, control: QuickControl, on: bool) -> BoxFuture<'_, Result<bool, Error>> {
        Box::pin(async move {
            as_switch(
                self.setting_set(setting_key(control), SettingValue::Switch(on))
                    .await?,
            )
        })
    }
}

impl BridgeDevice {
    /// The `deviceSettings` flag `pick` selects, or `NotSupported`.
    fn check_device_setting(
        &self,
        pick: impl Fn(&m::DeviceSettingsCaps) -> bool,
    ) -> Result<(), Error> {
        if self.controls.device_settings.as_ref().is_some_and(pick) {
            Ok(())
        } else {
            Err(Error::NotSupported {
                capability: CapabilityKind::Other,
            })
        }
    }
}

fn map_storage_state(s: m::StorageState) -> StorageState {
    match s {
        m::StorageState::Normal => StorageState::Normal,
        m::StorageState::Unformatted => StorageState::Unformatted,
        m::StorageState::Formatting => StorageState::Formatting,
        m::StorageState::Absent => StorageState::Absent,
        m::StorageState::Error => StorageState::Error,
    }
}

fn map_storage_card(c: m::StorageCard) -> StorageCard {
    // A free size above the capacity is a vendor glitch; clamp it so the UI never shows
    // more than 100 % free.
    let free_bytes = match (c.free_bytes, c.total_bytes) {
        (Some(f), Some(t)) => Some(f.min(t)),
        (f, _) => f,
    };
    StorageCard {
        index: c.index,
        name: c.name,
        state: map_storage_state(c.state),
        total_bytes: c.total_bytes,
        free_bytes,
        format_progress: c.format_progress.map(|p| p.min(100)),
    }
}

impl Maintenance for BridgeDevice {
    fn reboot(&self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            self.check_device_setting(|d| d.reboot)?;
            let _: m::Empty = self.call(m::DEVICE_REBOOT, self.device_params()).await?;
            Ok(())
        })
    }

    fn storage(&self) -> BoxFuture<'_, Result<Vec<StorageCard>, Error>> {
        Box::pin(async move {
            self.check_device_setting(|d| d.storage)?;
            let r: StorageResult = self.call(m::DEVICE_STORAGE, self.device_params()).await?;
            Ok(r.cards.into_iter().map(map_storage_card).collect())
        })
    }
}

impl CameraSettings for BridgeDevice {
    fn get(&self, key: CameraSettingKey) -> BoxFuture<'_, Result<CameraSettingValue, Error>> {
        Box::pin(async move {
            let wire = self.setting_get(camera_setting_key(key)).await?;
            from_wire_camera_setting(key, wire)
        })
    }

    fn set(
        &self,
        key: CameraSettingKey,
        value: CameraSettingValue,
    ) -> BoxFuture<'_, Result<CameraSettingValue, Error>> {
        Box::pin(async move {
            let wire_in = to_wire_camera_setting(key, value)?;
            let wire_out = self.setting_set(camera_setting_key(key), wire_in).await?;
            from_wire_camera_setting(key, wire_out)
        })
    }
}

impl DetectionAreas for BridgeDevice {
    fn get(&self) -> BoxFuture<'_, Result<DetectionArea, Error>> {
        Box::pin(async move {
            let wire = self.setting_get(SettingKey::DetectionArea).await?;
            from_wire_area(wire)
        })
    }

    fn set(&self, area: DetectionArea) -> BoxFuture<'_, Result<DetectionArea, Error>> {
        Box::pin(async move {
            let wire = SettingValue::Area(to_wire_area(&area));
            let out = self.setting_set(SettingKey::DetectionArea, wire).await?;
            from_wire_area(out)
        })
    }
}

fn to_wire_area(a: &DetectionArea) -> DetectionAreaValue {
    DetectionAreaValue {
        kind: match a.zone() {
            DetectionZone::Motion => AreaKind::Motion,
            DetectionZone::Human => AreaKind::Human,
        },
        rows: a.rows(),
        cols: a.cols(),
        cells: a.cells_string(),
    }
}

/// A bridge reply that is not a well-formed area is a protocol error.
fn from_wire_area(v: SettingValue) -> Result<DetectionArea, Error> {
    let SettingValue::Area(v) = v else {
        return Err(Error::Protocol("detectionArea reply is not an area".into()));
    };
    let zone = match v.kind {
        AreaKind::Motion => DetectionZone::Motion,
        AreaKind::Human => DetectionZone::Human,
    };
    DetectionArea::from_cells(zone, v.rows, v.cols, &v.cells)
        .map_err(|e| Error::Protocol(format!("detectionArea reply: {e}")))
}

/// True if an absolute URL carries `user[:pass]@` before its host.
fn has_userinfo(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

/// A fresh pipe name `\\.\pipe\camdeck-<bridge>-<32 hex>` for one `stream.open`. The 128 random
/// bits come from the OS CSPRNG, so only the helper that was told the name can find the pipe.
fn new_pipe_name(bridge_id: &str) -> Result<String, Error> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| Error::Internal(format!("pipe name entropy: {e}")))?;
    Ok(pipe_name_from(bridge_id, random))
}

fn pipe_name_from(bridge_id: &str, random: [u8; 16]) -> String {
    use std::fmt::Write as _;
    let bridge: String = bridge_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut name = format!(r"\\.\pipe\camdeck-{bridge}-");
    for b in random {
        let _ = write!(name, "{b:02x}");
    }
    name
}

impl BridgeDevice {
    /// Reads the optional per-device encryption key / verification code from the secret store,
    /// registering it with the bridge redactor when present.
    async fn device_key(&self) -> Option<SecretValue> {
        let store = self.inner.store.clone();
        let cred_ref = device_key_ref(&self.id);
        let secret = tokio::task::spawn_blocking(move || store.get(&cred_ref))
            .await
            .ok()?
            .ok()?;
        self.inner.sup.redactor().add_secret(&secret);
        Some(SecretValue {
            secret: secret.expose_secret().to_owned(),
        })
    }

    /// True when `r` is a secret the core wrote for this device's account: under this
    /// bridge's prefix and listed in the account's saved refs. The bridge is untrusted, so any
    /// other ref (the MCP token, another bridge's or account's secret) must not be dereferenced.
    fn owns_credential_ref(&self, r: &str) -> bool {
        let bridge = &self.inner.bridge_id;
        r.strip_prefix("bridge/")
            .and_then(|rest| rest.strip_prefix(bridge.as_str()))
            .is_some_and(|rest| rest.starts_with('/'))
            && self.inner.accounts.accounts(bridge).iter().any(|a| {
                a.account_id == self.account_id && a.credential_refs.iter().any(|x| x == r)
            })
    }

    /// The URL credentials of a stream descriptor. An empty `auth` maps to `None`; a
    /// `credentialRef` the account does not own is a faulty bridge, restarted like one that
    /// puts userinfo in the URL.
    fn map_auth(&self, a: WireAuth) -> Result<Option<RtspAuth>, Error> {
        let secret = if let Some(r) = a.credential_ref {
            if !self.owns_credential_ref(&r) {
                // The ref text is the bridge's, so it stays out of the log.
                tracing::warn!(bridge = %self.inner.bridge_id, "stream open credential ref is not owned; restarting bridge");
                self.inner.sup.restart();
                return Err(Error::Internal(
                    "bridge returned a credential ref the account does not own".into(),
                ));
            }
            AuthSecret::Ref(CredentialRef::new(r))
        } else {
            let Some(secret) = a.secret else {
                return Ok(None);
            };
            let s = SecretString::from(secret.secret);
            self.inner.sup.redactor().add_secret(&s);
            AuthSecret::Ephemeral(s)
        };
        Ok(Some(RtspAuth {
            username: a.username,
            secret,
        }))
    }

    fn map_open_result(
        &self,
        res: StreamOpenResult,
        pipe_name: String,
        generation: u64,
        cap: CapabilityKind,
    ) -> Result<StreamSession, Error> {
        match res.kind {
            StreamKind::Rtsp => {}
            StreamKind::Pipe => {
                return Ok(StreamSession {
                    id: session_id(&res.session_id, generation),
                    source: SourceDescriptor::Pipe { name: pipe_name },
                });
            }
            _ => {
                return Err(Error::NotSupported { capability: cap });
            }
        }
        if has_userinfo(&res.url) {
            // Credentials in a URL break bp §6.4; treat the bridge as faulty.
            tracing::warn!(bridge = %self.inner.bridge_id, "stream open URL has userinfo; restarting bridge");
            self.inner.sup.restart();
            return Err(Error::Internal(
                "bridge returned an RTSP URL with credentials".into(),
            ));
        }
        let url = RtspUrl::parse(&res.url)?;
        let auth = match res.auth {
            Some(a) => self.map_auth(a)?,
            None => None,
        };
        let expires_at = match res.expires_at.as_deref() {
            Some(s) => Some(
                parse_rfc3339(s)
                    .ok_or_else(|| Error::Protocol(format!("invalid expiresAt {s:?}")))?,
            ),
            None => None,
        };
        Ok(StreamSession {
            id: session_id(&res.session_id, generation),
            source: SourceDescriptor::Rtsp {
                url,
                auth,
                codec_hint: map_codec(&res.codec),
                quirks: QuirkSet::default(),
                expires_at,
            },
        })
    }

    async fn close_session(&self, session: &SessionId) -> Result<(), Error> {
        let Some((wire, generation)) = split_session(session) else {
            return Ok(());
        };
        if generation != self.inner.sup.generation() {
            // Issued by a process that is gone; its sessions died with it.
            return Ok(());
        }
        let params = SessionParams {
            session_id: wire.to_owned(),
        };
        self.call::<_, Value>(m::STREAM_CLOSE, params).await?;
        Ok(())
    }
}

impl LiveStream for BridgeDevice {
    fn open(&self, stream: StreamId) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(async move {
            // Read before the call: a session is never tagged with a newer process than the
            // one that issued it, so a stale close is skipped rather than misdirected.
            let generation = self.inner.sup.generation();
            // The core owns the pipe (bp 7.3): the name is made here, never taken from the
            // bridge, and a fresh one per open keeps sessions apart.
            let pipe_name = new_pipe_name(&self.inner.bridge_id)?;
            let key = self.device_key().await;
            let params = StreamOpenParams {
                device_id: self.wire_id.clone(),
                stream: stream.as_str().to_owned(),
                prefer: vec![StreamKind::Rtsp, StreamKind::Pipe],
                pipe_name: Some(pipe_name.clone()),
                key,
            };
            let res: StreamOpenResult = self.call(m::STREAM_OPEN, params).await?;
            self.map_open_result(res, pipe_name, generation, CapabilityKind::Live)
        })
    }

    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move { self.close_session(session).await })
    }
}

fn playback_source_str(source: PlaybackSource) -> &'static str {
    match source {
        PlaybackSource::Sd => "sd",
        PlaybackSource::Cloud => "cloud",
    }
}

impl Playback for BridgeDevice {
    fn list(
        &self,
        from: SystemTime,
        to: SystemTime,
        source: PlaybackSource,
    ) -> BoxFuture<'_, Result<Vec<PlaybackSegment>, Error>> {
        Box::pin(async move {
            let params = PlaybackListParams {
                device_id: self.wire_id.clone(),
                from: format_rfc3339(from)?,
                to: format_rfc3339(to)?,
                source: Some(playback_source_str(source).to_owned()),
            };
            let res: PlaybackListResult = self.call(m::PLAYBACK_LIST, params).await?;
            let mut segments = Vec::with_capacity(res.segments.len());
            for seg in res.segments {
                let from = parse_rfc3339(&seg.from).ok_or_else(|| {
                    Error::Protocol(format!("invalid segment from {:?}", seg.from))
                })?;
                let to = parse_rfc3339(&seg.to)
                    .ok_or_else(|| Error::Protocol(format!("invalid segment to {:?}", seg.to)))?;
                if from < to {
                    segments.push(PlaybackSegment { from, to });
                }
            }
            segments.sort_by_key(|s| s.from);
            Ok(segments)
        })
    }

    fn open(
        &self,
        from: SystemTime,
        to: SystemTime,
        source: PlaybackSource,
    ) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(async move {
            let generation = self.inner.sup.generation();
            let pipe_name = new_pipe_name(&self.inner.bridge_id)?;
            let key = self.device_key().await;
            let params = PlaybackOpenParams {
                device_id: self.wire_id.clone(),
                from: format_rfc3339(from)?,
                to: format_rfc3339(to)?,
                source: Some(playback_source_str(source).to_owned()),
                prefer: vec![StreamKind::Rtsp, StreamKind::Pipe],
                pipe_name: Some(pipe_name.clone()),
                key,
            };
            let res: StreamOpenResult = self.call(m::PLAYBACK_OPEN, params).await?;
            self.map_open_result(res, pipe_name, generation, CapabilityKind::Playback)
        })
    }

    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move { self.close_session(session).await })
    }
}

impl Ptz for BridgeDevice {
    fn continuous_move(
        &self,
        v: PtzVelocity,
        timeout: Duration,
    ) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            let params = PtzMoveParams {
                device_id: self.wire_id.clone(),
                pan: f64::from(v.pan),
                tilt: f64::from(v.tilt),
                zoom: f64::from(v.zoom),
                timeout_ms: u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
            };
            self.call::<_, Value>(m::PTZ_MOVE, params).await?;
            Ok(())
        })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            self.call::<_, Value>(m::PTZ_STOP, self.device_params())
                .await?;
            Ok(())
        })
    }

    fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
        Box::pin(async move {
            let list: PresetsList = self.call(m::PTZ_PRESETS_LIST, self.device_params()).await?;
            Ok(list
                .presets
                .into_iter()
                .map(|p| Preset {
                    id: PresetId::new(p.id),
                    name: p.name,
                    position: None,
                })
                .collect())
        })
    }

    fn goto_preset<'a>(&'a self, id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let params = PresetGoto {
                device_id: self.wire_id.clone(),
                preset_id: id.as_str().to_owned(),
            };
            self.call::<_, Value>(m::PTZ_PRESETS_GOTO, params).await?;
            Ok(())
        })
    }

    fn set_preset<'a>(&'a self, name: Option<&'a str>) -> BoxFuture<'a, Result<PresetId, Error>> {
        Box::pin(async move {
            let params = PresetSetParams {
                device_id: self.wire_id.clone(),
                preset_id: None,
                name: name.map(str::to_owned),
            };
            let res: PresetSetResult = self.call(m::PTZ_PRESETS_SET, params).await?;
            Ok(PresetId::new(res.preset_id))
        })
    }

    fn remove_preset<'a>(&'a self, id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let params = PresetGoto {
                device_id: self.wire_id.clone(),
                preset_id: id.as_str().to_owned(),
            };
            self.call::<_, Value>(m::PTZ_PRESETS_REMOVE, params).await?;
            Ok(())
        })
    }

    fn rename_preset<'a>(
        &'a self,
        id: &'a PresetId,
        name: &'a str,
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let params = PresetRenameParams {
                device_id: self.wire_id.clone(),
                preset_id: id.as_str().to_owned(),
                name: name.to_owned(),
            };
            self.call::<_, Value>(m::PTZ_PRESETS_RENAME, params).await?;
            Ok(())
        })
    }

    fn point(&self, x: f32, y: f32) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            if !self.caps.ptz.is_some_and(|p| p.tap_to_point) {
                return Err(Error::NotSupported {
                    capability: CapabilityKind::Ptz,
                });
            }
            if !x.is_finite()
                || !y.is_finite()
                || !(0.0..=1.0).contains(&x)
                || !(0.0..=1.0).contains(&y)
            {
                return Err(Error::Protocol(
                    "ptz.point coordinates must be finite values in 0..=1".into(),
                ));
            }
            let params = PtzPointParams {
                device_id: self.wire_id.clone(),
                x: f64::from(x),
                y: f64::from(y),
            };
            self.call::<_, Value>(m::PTZ_POINT, params).await?;
            Ok(())
        })
    }
}

/// `Image::mime` is `&'static str`; unknown types are reported as JPEG.
fn static_mime(mime: &str) -> &'static str {
    const KNOWN: [&str; 4] = ["image/jpeg", "image/png", "image/webp", "image/gif"];
    KNOWN
        .into_iter()
        .find(|k| k.eq_ignore_ascii_case(mime))
        .unwrap_or("image/jpeg")
}

impl Snapshot for BridgeDevice {
    fn snapshot(&self, max_width: Option<u32>) -> BoxFuture<'_, Result<Image, Error>> {
        Box::pin(async move {
            let params = SnapshotGetParams {
                device_id: self.wire_id.clone(),
                max_width,
            };
            match self.call(m::SNAPSHOT_GET, params).await? {
                SnapshotGetResult::Inline { mime, data } => {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|e| Error::Protocol(format!("snapshot data: {e}")))?;
                    Ok(Image {
                        mime: static_mime(&mime),
                        bytes,
                    })
                }
                // Fetching over HTTP is not part of v1.
                SnapshotGetResult::Url { .. } => Err(Error::NotSupported {
                    capability: CapabilityKind::Snapshot,
                }),
            }
        })
    }
}

/// The alarms of an `events.list` reply that fall in `from <= at < to`, newest first, at most
/// `limit`. A bridge that ignores `after` answers from its cache, outside the range as well,
/// so the core trims the reply itself; a bridge that honoured it passes through unchanged.
fn range_reply(
    res: EventsListResult,
    map: impl Fn(&WireAlarm) -> Result<AlarmEvent, Error>,
    from: SystemTime,
    to: SystemTime,
    limit: u32,
) -> Result<Vec<AlarmEvent>, Error> {
    let mut out = res.alarms.iter().map(map).collect::<Result<Vec<_>, _>>()?;
    out.retain(|a| from <= a.at && a.at < to);
    out.sort_by_key(|a| std::cmp::Reverse(a.at));
    out.truncate(limit as usize);
    Ok(out)
}

impl Events for BridgeDevice {
    fn list(
        &self,
        limit: u32,
        before: Option<SystemTime>,
    ) -> BoxFuture<'_, Result<Vec<AlarmEvent>, Error>> {
        Box::pin(async move {
            let params = EventsListParams {
                device_id: self.wire_id.clone(),
                limit,
                before: before.map(format_rfc3339).transpose()?,
                after: None,
            };
            let res: EventsListResult = self.call(m::EVENTS_LIST, params).await?;
            res.alarms.iter().map(|a| self.inner.map_alarm(a)).collect()
        })
    }

    /// `events.list` with `after`: a bridge that reads the vendor's alarm list for the range
    /// answers it; one that ignores `after` answers with its cache, which the filter below
    /// trims to the range, so either kind of bridge gives the same shape.
    fn range(
        &self,
        from: SystemTime,
        to: SystemTime,
        limit: u32,
    ) -> BoxFuture<'_, Result<Vec<AlarmEvent>, Error>> {
        Box::pin(async move {
            let params = EventsListParams {
                device_id: self.wire_id.clone(),
                limit,
                before: Some(format_rfc3339(to)?),
                after: Some(format_rfc3339(from)?),
            };
            let res: EventsListResult = self.call(m::EVENTS_LIST, params).await?;
            range_reply(res, |a| self.inner.map_alarm(a), from, to, limit)
        })
    }

    fn picture<'a>(&'a self, id: &'a AlarmId) -> BoxFuture<'a, Result<Image, Error>> {
        Box::pin(async move {
            let key = self.device_key().await;
            let params = EventsPictureParams {
                device_id: self.wire_id.clone(),
                alarm_id: id.as_str().to_owned(),
                key,
            };
            match self.call(m::EVENTS_PICTURE, params).await? {
                SnapshotGetResult::Inline { mime, data } => {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|e| Error::Protocol(format!("alarm picture data: {e}")))?;
                    Ok(Image {
                        mime: static_mime(&mime),
                        bytes,
                    })
                }
                // Fetching over HTTP is not part of v1.
                SnapshotGetResult::Url { .. } => Err(Error::NotSupported {
                    capability: CapabilityKind::Events,
                }),
            }
        })
    }
}

// ---- RFC 3339 ---------------------------------------------------------------------------

/// Parses `YYYY-MM-DDTHH:MM:SS[.frac](Z|±HH:MM)`.
fn parse_rfc3339(s: &str) -> Option<SystemTime> {
    let b = s.as_bytes();
    let digits = |from: usize, to: usize| -> Option<i64> {
        let part = b.get(from..to)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(part).ok()?.parse().ok()
    };
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b't' | b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let (year, month, day) = (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?);
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut i = 19;
    let mut nanos: u32 = 0;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return None;
        }
        let mut scale = 100_000_000;
        for &d in &b[start..i.min(start + 9)] {
            nanos += u32::from(d - b'0') * scale;
            scale /= 10;
        }
    }
    let offset = match b.get(i..)? {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let (oh, om) = (digits(i + 1, i + 3)?, digits(i + 4, i + 6)?);
            if oh > 23 || om > 59 {
                return None;
            }
            let o = oh * 3600 + om * 60;
            if *sign == b'-' { -o } else { o }
        }
        _ => return None,
    };
    // A leap second is folded into the next second's start.
    let secs =
        days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second.min(59)
            - offset;
    let since_epoch = Duration::new(secs.unsigned_abs(), nanos);
    if secs >= 0 {
        SystemTime::UNIX_EPOCH.checked_add(since_epoch)
    } else {
        SystemTime::UNIX_EPOCH
            .checked_sub(Duration::from_secs(secs.unsigned_abs()))?
            .checked_add(Duration::from_nanos(u64::from(nanos)))
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Proleptic Gregorian `(year, month, day)` from days since 1970-01-01 (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// Formats a UTC `SystemTime` as `YYYY-MM-DDTHH:MM:SSZ` (RFC 3339).
fn format_rfc3339(t: SystemTime) -> Result<String, Error> {
    let secs: i64 = match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs())
            .map_err(|_| Error::Internal("timestamp out of range".into()))?,
        Err(e) => {
            let d = e.duration();
            let s = i64::try_from(d.as_secs())
                .map_err(|_| Error::Internal("timestamp out of range".into()))?;
            if d.subsec_nanos() > 0 { -s - 1 } else { -s }
        }
    };
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    if !(0..=9999).contains(&year) {
        return Err(Error::Internal("timestamp year out of range".into()));
    }
    let hour = sod / 3600;
    let minute = (sod % 3600) / 60;
    let second = sod % 60;
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_max_dim_matches_core() {
        assert_eq!(m::AREA_MAX_DIM, camdeck_core::area::AREA_MAX_DIM);
    }

    fn at(secs: u64, nanos: u32) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::new(secs, nanos)
    }

    /// A reply as an old bridge gives it: its whole cache, newest first, for a request whose
    /// `after` it ignored. `at` is seconds past the epoch of 2026-11-24T00:00:00Z.
    fn cache_reply() -> EventsListResult {
        let alarm = |id: &str, at: &str| {
            format!(
                r#"{{"id":"{id}","deviceId":"fake:CAM-0001","kind":"motion","at":"{at}","hasPicture":false}}"#
            )
        };
        let json = format!(
            r#"{{"alarms":[{},{},{},{},{}]}}"#,
            alarm("a5", "2026-11-25T00:00:00Z"),
            alarm("a4", "2026-11-24T23:59:59Z"),
            alarm("a3", "2026-11-24T12:00:00Z"),
            alarm("a2", "2026-11-24T00:00:00Z"),
            alarm("a1", "2026-11-23T23:59:59Z"),
        );
        serde_json::from_str(&json).unwrap()
    }

    fn map_for_test(a: &WireAlarm) -> Result<AlarmEvent, Error> {
        Ok(AlarmEvent {
            id: AlarmId::new(a.id.clone()),
            device_id: DeviceId::bridge("fake", "CAM-0001"),
            kind: EventKind::from(a.kind.as_str()),
            at: parse_rfc3339(&a.at).ok_or_else(|| Error::Protocol("time".into()))?,
            has_picture: a.has_picture,
        })
    }

    #[test]
    fn a_range_reply_from_a_bridge_that_ignores_after_is_trimmed_to_the_range() {
        let from = parse_rfc3339("2026-11-24T00:00:00Z").unwrap();
        let to = parse_rfc3339("2026-11-25T00:00:00Z").unwrap();
        let got = range_reply(cache_reply(), map_for_test, from, to, 100).unwrap();
        let ids: Vec<&str> = got.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["a4", "a3", "a2"], "[from, to) only, newest first");

        // The limit keeps the newest.
        let got = range_reply(cache_reply(), map_for_test, from, to, 2).unwrap();
        let ids: Vec<&str> = got.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["a4", "a3"]);
        assert!(
            range_reply(cache_reply(), map_for_test, from, to, 0)
                .unwrap()
                .is_empty()
        );

        // An empty range, and a bad alarm time, which is a protocol error, not a panic.
        assert!(
            range_reply(cache_reply(), map_for_test, to, from, 10)
                .unwrap()
                .is_empty()
        );
        let bad: EventsListResult = serde_json::from_str(
            r#"{"alarms":[{"id":"x","deviceId":"fake:CAM-0001","kind":"motion","at":"junk","hasPicture":false}]}"#,
        )
        .unwrap();
        assert!(matches!(
            range_reply(bad, map_for_test, from, to, 10),
            Err(Error::Protocol(_))
        ));
    }

    #[test]
    fn a_range_reply_from_a_bridge_that_honoured_after_passes_through() {
        let from = parse_rfc3339("2026-11-23T00:00:00Z").unwrap();
        let to = parse_rfc3339("2026-11-26T00:00:00Z").unwrap();
        let got = range_reply(cache_reply(), map_for_test, from, to, 100).unwrap();
        assert_eq!(got.len(), 5);
    }

    #[test]
    fn events_list_params_carry_after_only_when_set() {
        let p = EventsListParams {
            device_id: "fake:CAM-0001".into(),
            limit: 5,
            before: None,
            after: None,
        };
        let v = serde_json::to_value(&p).unwrap();
        assert!(
            v.get("after").is_none(),
            "an old bridge sees no new field: {v}"
        );
        let p = EventsListParams {
            after: Some("2026-11-24T00:00:00Z".into()),
            before: Some("2026-11-25T00:00:00Z".into()),
            ..p
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["after"], "2026-11-24T00:00:00Z");
        assert_eq!(v["before"], "2026-11-25T00:00:00Z");
        let back: EventsListParams = serde_json::from_value(v).unwrap();
        assert_eq!(back.after.as_deref(), Some("2026-11-24T00:00:00Z"));
    }

    #[test]
    fn stream_ended_carries_the_bridge_reason_to_the_core() {
        let id = SessionId::new("b:s1");
        let ended = |r| ended_event(id.clone(), r);
        assert!(matches!(
            ended(Some("auth")),
            ProviderEvent::StreamAuthFailed(_)
        ));
        for (wire, why) in [
            (Some("offline"), StreamEndReason::Offline),
            (Some("kicked"), StreamEndReason::Kicked),
            (Some("expired"), StreamEndReason::Other),
            (Some("error"), StreamEndReason::Other),
            (Some("brand-new"), StreamEndReason::Other),
            (None, StreamEndReason::Other),
        ] {
            match ended(wire) {
                ProviderEvent::StreamEnded(got, w) => {
                    assert_eq!(got, id);
                    assert_eq!(w, why, "{wire:?}");
                }
                other => panic!("{wire:?} -> {other:?}"),
            }
        }
    }

    #[test]
    fn login_values_send_only_secret_fields_as_secrets() {
        let values = BTreeMap::from([
            ("user".to_owned(), SecretString::from("alice")),
            ("password".to_owned(), SecretString::from("fake-pass")),
        ]);
        let secret_fields = HashSet::from(["password".to_owned()]);

        let got = login_values(values, &secret_fields);

        assert_eq!(got["user"], LoginValue::Text("alice".into()));
        assert_eq!(
            got["password"],
            LoginValue::Secret(SecretValue {
                secret: "fake-pass".into()
            })
        );
    }

    #[test]
    fn bridge_device_info_has_serial() {
        let wire = |extra: &str| -> WireDevice {
            serde_json::from_str(&format!(
                r#"{{"id":"b:1","accountId":"a","name":"Cam","online":true{extra}}}"#
            ))
            .unwrap()
        };
        let info = map_info(&wire(r#","serial":"FAKESN0001","model":"C6N""#));
        assert_eq!(info.serial.as_deref(), Some("FAKESN0001"));
        assert_eq!(info.model.as_deref(), Some("C6N"));
        assert_eq!(info.name, "Cam");
        assert!(info.online);
        assert_eq!(map_info(&wire("")).serial, None);
    }

    #[test]
    fn serial_rule_reads_the_vendor_id() {
        let rule = SerialRule {
            strip_prefix: "cam-".into(),
        };
        assert_eq!(
            vendor_serial("b", Some(&rule), "b:cam-FAKESN0001").as_deref(),
            Some("FAKESN0001")
        );
        assert_eq!(vendor_serial("b", Some(&rule), "b:FAKESN0001"), None);
        assert_eq!(vendor_serial("b", Some(&rule), "other:cam-X"), None);
        assert_eq!(vendor_serial("b", None, "b:cam-FAKESN0001"), None);
        let plain = SerialRule::default();
        assert_eq!(
            vendor_serial("b", Some(&plain), "b:FAKESN0001").as_deref(),
            Some("FAKESN0001")
        );
    }

    #[test]
    fn rfc3339_parses_utc_offsets_and_fractions() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(at(0, 0)));
        assert_eq!(
            parse_rfc3339("2026-11-23T10:20:30Z"),
            Some(at(1_795_429_230, 0))
        );
        assert_eq!(
            parse_rfc3339("2026-11-23T17:20:30+07:00"),
            Some(at(1_795_429_230, 0))
        );
        assert_eq!(
            parse_rfc3339("2026-11-23T10:20:30.123456789012Z"),
            Some(at(1_795_429_230, 123_456_789))
        );
        assert_eq!(
            parse_rfc3339("2000-02-29T00:00:00-00:30"),
            Some(at(951_784_200, 0))
        );
    }

    #[test]
    fn rfc3339_rejects_garbage() {
        for s in [
            "",
            "2026-11-23",
            "2026-11-23T10:20:30",
            "2026-13-01T00:00:00Z",
            "2026-11-23T24:00:00Z",
            "2026-11-23T10:20:30.Z",
            "2026-11-23T10:20:30+0700",
            "2026-11-23T1x:20:30Z",
        ] {
            assert_eq!(parse_rfc3339(s), None, "{s}");
        }
    }

    #[test]
    fn userinfo_is_detected_in_authority_only() {
        assert!(has_userinfo("rtsp://u:p@cam/x"));
        assert!(has_userinfo("rtsp://u@cam"));
        assert!(!has_userinfo("rtsp://cam/x@y"));
        assert!(!has_userinfo("rtsp://cam:554/a?b=c@d"));
    }

    #[test]
    fn pipe_names_are_per_bridge_and_unguessable() {
        let a = new_pipe_name("fake").unwrap();
        let b = new_pipe_name("fake").unwrap();
        assert_ne!(a, b);
        let hex = a.strip_prefix(r"\\.\pipe\camdeck-fake-").expect("prefix");
        assert_eq!(hex.len(), 32);
        assert!(hex.bytes().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn pipe_name_sanitises_the_bridge_id() {
        assert_eq!(
            pipe_name_from(r"a b\c.d-E_1", [0xab; 16]),
            format!(r"\\.\pipe\camdeck-a_b_c_d-E_1-{}", "ab".repeat(16))
        );
    }

    #[test]
    fn session_ids_round_trip_generation() {
        let id = session_id("s-1@x", 7);
        assert_eq!(split_session(&id), Some(("s-1@x", 7)));
        assert_eq!(split_session(&SessionId::new("plain")), None);
    }

    #[test]
    fn in_memory_accounts_replace_and_remove() {
        let store = InMemoryBridgeAccounts::new();
        let meta = |name: &str| BridgeAccountMeta {
            account_id: "a".into(),
            display_name: name.into(),
            credential_refs: vec![],
        };
        store.save_account("b", meta("one")).unwrap();
        store.save_account("b", meta("two")).unwrap();
        assert_eq!(store.accounts("b"), vec![meta("two")]);
        assert!(store.accounts("other").is_empty());
        store.remove_account("b", "a").unwrap();
        assert!(store.accounts("b").is_empty());
    }

    #[test]
    fn mime_maps_to_static() {
        assert_eq!(static_mime("IMAGE/PNG"), "image/png");
        assert_eq!(static_mime("application/x"), "image/jpeg");
    }

    #[test]
    fn format_rfc3339_round_trips_with_parse_rfc3339() {
        let cases = [
            "1970-01-01T00:00:00Z",
            "1969-12-31T23:59:59Z",
            "2000-02-29T12:34:56Z",
            "2024-12-31T23:59:59Z",
            "2025-01-01T00:00:00Z",
            "2026-11-23T10:20:30Z",
        ];
        for s in cases {
            let parsed = parse_rfc3339(s).expect(s);
            let formatted = format_rfc3339(parsed).expect(s);
            assert_eq!(formatted, s);
            assert_eq!(parse_rfc3339(&formatted), Some(parsed));
        }
    }

    #[test]
    fn device_key_ref_replaces_colons() {
        assert_eq!(
            device_key_ref(&DeviceId::bridge("ezviz", "CAM1")).as_str(),
            "device-key/bridge/ezviz/CAM1"
        );
        assert_eq!(
            device_key_ref(&DeviceId::lan("u1")).as_str(),
            "device-key/lan/u1"
        );
    }

    #[test]
    fn playback_caps_and_source_mapping() {
        assert_eq!(playback_source_str(PlaybackSource::Sd), "sd");
        assert_eq!(playback_source_str(PlaybackSource::Cloud), "cloud");
        let w: WireDevice = serde_json::from_str(
            r#"{"id":"ezviz:C1","accountId":"a","name":"Cam","online":true,"capabilities":{"playback":{"sd":true,"cloud":false}}}"#,
        )
        .unwrap();
        let caps = map_caps(&w);
        assert_eq!(
            caps.playback,
            Some(PlaybackCaps {
                sd: true,
                cloud: false,
                sd_card: None
            })
        );
    }

    #[test]
    fn playback_sd_card_is_carried_as_a_tri_state() {
        let parse = |playback: &str| {
            let text = format!(
                r#"{{"id":"ezviz:C1","accountId":"a","name":"Cam","online":true,"capabilities":{{"playback":{playback}}}}}"#
            );
            let wire: WireDevice = serde_json::from_str(&text).unwrap();
            map_caps(&wire).playback.unwrap().sd_card
        };
        assert_eq!(parse(r#"{"sd":true,"sdCard":true}"#), Some(true));
        assert_eq!(parse(r#"{"sd":true,"sdCard":false}"#), Some(false));
        assert_eq!(parse(r#"{"sd":true}"#), None);
    }

    #[test]
    fn audio_caps_are_mapped_and_an_old_bridge_has_none() {
        let w: WireDevice = serde_json::from_str(
            r#"{"id":"ezviz:C1","accountId":"a","name":"Cam","online":true,"capabilities":{"audio":{"listen":true,"talk":false}}}"#,
        )
        .unwrap();
        assert_eq!(
            map_caps(&w).audio,
            Some(AudioCaps {
                listen: true,
                talk: false
            })
        );
        // A 1.0 bridge sends no `audio` field at all.
        let old: WireDevice = serde_json::from_str(
            r#"{"id":"ezviz:C1","accountId":"a","name":"Cam","online":true,"capabilities":{"playback":{"sd":true,"cloud":false}}}"#,
        )
        .unwrap();
        assert_eq!(map_caps(&old).audio, None);
    }

    #[test]
    fn preset_names_flag_is_mapped_and_absent_stays_false() {
        let w: WireDevice = serde_json::from_str(
            r#"{"id":"x:C1","accountId":"a","name":"Cam","online":true,"capabilities":{"ptz":{"continuous":true,"presetNames":true}}}"#,
        )
        .unwrap();
        let ptz = map_caps(&w).ptz.unwrap();
        assert!(ptz.preset_names && !ptz.presets);
        let w: WireDevice = serde_json::from_str(
            r#"{"id":"x:C1","accountId":"a","name":"Cam","online":true,"capabilities":{"ptz":{"continuous":true,"presets":true}}}"#,
        )
        .unwrap();
        let ptz = map_caps(&w).ptz.unwrap();
        assert!(ptz.presets && !ptz.preset_names);
    }

    #[test]
    fn capability_v2_flags_are_mapped_and_absent_flags_stay_false() {
        let w: WireDevice = serde_json::from_str(
            r#"{"id":"x:C1","accountId":"a","name":"Cam","online":true,"capabilities":{"ptz":{"continuous":true,"tapToPoint":true},"siren":true,"tracking":true,"deviceSettings":{"statusLed":true},"clipExport":true}}"#,
        )
        .unwrap();
        let caps = map_caps(&w);
        assert!(caps.ptz.is_some_and(|p| p.tap_to_point));
        assert!(caps.controls.siren && caps.controls.tracking && caps.controls.clip_export);
        assert!(!caps.controls.privacy && !caps.controls.night_vision);
        assert_eq!(
            caps.controls.device_settings,
            Some(DeviceSettingsCaps {
                status_led: true,
                ..DeviceSettingsCaps::default()
            })
        );
        let old: WireDevice = serde_json::from_str(
            r#"{"id":"x:C1","accountId":"a","name":"Cam","online":true,"capabilities":{}}"#,
        )
        .unwrap();
        assert_eq!(map_caps(&old).controls, ControlCaps::default());
    }

    #[test]
    fn settings_are_checked_against_flags_and_value_type() {
        let controls = m::ControlCaps {
            privacy: true,
            detection_sensitivity: true,
            ..m::ControlCaps::default()
        };
        assert!(check_setting(&controls, SettingKey::Privacy, None).is_ok());
        assert!(
            check_setting(
                &controls,
                SettingKey::DetectionSensitivity,
                Some(&SettingValue::Level(2))
            )
            .is_ok()
        );
        assert!(matches!(
            check_setting(&controls, SettingKey::Siren, None),
            Err(Error::NotSupported { .. })
        ));
        assert!(matches!(
            check_setting(
                &controls,
                SettingKey::Privacy,
                Some(&SettingValue::Level(1))
            ),
            Err(Error::Protocol(_))
        ));
    }

    #[test]
    fn areas_round_trip_between_core_and_wire() {
        let core = DetectionArea::from_cells(DetectionZone::Human, 2, 3, "100011").unwrap();
        let wire = to_wire_area(&core);
        assert_eq!(wire.kind, AreaKind::Human);
        assert_eq!((wire.rows, wire.cols), (2, 3));
        assert_eq!(wire.cells, "100011");
        assert_eq!(from_wire_area(SettingValue::Area(wire)).unwrap(), core);
    }

    #[test]
    fn malformed_area_replies_are_protocol_errors() {
        assert!(matches!(
            from_wire_area(SettingValue::Switch(true)),
            Err(Error::Protocol(_))
        ));
        let short = DetectionAreaValue {
            kind: AreaKind::Motion,
            rows: 2,
            cols: 2,
            cells: "101".into(),
        };
        assert!(matches!(
            from_wire_area(SettingValue::Area(short)),
            Err(Error::Protocol(_))
        ));
    }

    #[test]
    fn invalid_areas_are_refused_before_reaching_the_bridge() {
        let controls = m::ControlCaps {
            detection_area: true,
            ..m::ControlCaps::default()
        };
        let ok = DetectionAreaValue {
            kind: AreaKind::Motion,
            rows: 1,
            cols: 2,
            cells: "10".into(),
        };
        let bad = DetectionAreaValue {
            cells: "1x".into(),
            ..ok.clone()
        };
        assert!(
            check_setting(
                &controls,
                SettingKey::DetectionArea,
                Some(&SettingValue::Area(ok))
            )
            .is_ok()
        );
        assert!(matches!(
            check_setting(
                &controls,
                SettingKey::DetectionArea,
                Some(&SettingValue::Area(bad))
            ),
            Err(Error::Protocol(_))
        ));
        assert!(matches!(
            check_setting(&m::ControlCaps::default(), SettingKey::DetectionArea, None),
            Err(Error::NotSupported { .. })
        ));
    }

    // ---- a scripted in-process bridge, for the tests that need a live `Inner` ----

    use crate::host::inproc::{InProcSpawner, ServeFn};
    use crate::host::manifest::{LoginKind, Manifest, ProtocolRange};
    use crate::host::supervisor::{Supervisor, SupervisorTuning};
    use crate::proto::framing::{read_frame, write_frame};
    use crate::proto::message::Message;

    /// A secret store that records what is asked of it and holds nothing.
    #[derive(Default)]
    struct RecordingStore {
        gets: Mutex<Vec<String>>,
        sets: Mutex<Vec<String>>,
        deletes: Mutex<Vec<String>>,
        present: Mutex<Vec<String>>,
        delete_failures: Mutex<Vec<String>>,
    }

    impl SecretStore for RecordingStore {
        fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
            self.gets.lock().unwrap().push(r.as_str().to_owned());
            if self
                .present
                .lock()
                .unwrap()
                .iter()
                .any(|key| key == r.as_str())
            {
                Ok(SecretString::from("FAKE-VERIFICATION-CODE"))
            } else {
                Err(SecretError::NotFound)
            }
        }

        fn set(&self, r: &CredentialRef, _s: &SecretString) -> Result<(), SecretError> {
            self.sets.lock().unwrap().push(r.as_str().to_owned());
            Ok(())
        }

        fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
            self.deletes.lock().unwrap().push(r.as_str().to_owned());
            if self
                .delete_failures
                .lock()
                .unwrap()
                .iter()
                .any(|key| key == r.as_str())
            {
                Err(SecretError::Unavailable("injected delete failure".into()))
            } else {
                Ok(())
            }
        }
    }

    /// Answers `initialize` and every other request with an empty result.
    fn scripted_bridge() -> ServeFn {
        scripted_bridge_with_failures(false, false)
    }

    fn scripted_bridge_with_logout_failure(fail_logout: bool) -> ServeFn {
        scripted_bridge_with_failures(fail_logout, false)
    }

    fn scripted_bridge_with_failures(fail_logout: bool, fail_device_list: bool) -> ServeFn {
        Arc::new(move |r, mut w, _dir| {
            Box::pin(async move {
                let mut r = tokio::io::BufReader::new(r);
                while let Ok(Some(body)) = read_frame(&mut r).await {
                    if let Ok(Message::Request { id, method, .. }) = Message::parse(&body) {
                        if fail_logout && method == m::ACCOUNT_LOGOUT
                            || fail_device_list && method == m::DEVICES_LIST
                        {
                            let reply = Message::ErrorResponse {
                                id,
                                error: crate::proto::message::RpcError::new(-32000, "offline"),
                            };
                            let _ = write_frame(&mut w, &reply.to_vec()).await;
                            continue;
                        }
                        let result = if method == m::DEVICES_LIST && fail_logout {
                            serde_json::json!({"devices": [{
                                "id": "fake:cam-1",
                                "accountId": "acc-1",
                                "name": "Cam",
                                "online": true
                            }]})
                        } else if method == m::DEVICES_LIST {
                            serde_json::json!({"devices": []})
                        } else if method == "initialize" {
                            serde_json::json!({
                                "protocolVersion": "1.0",
                                "bridge": {"id": "fake", "name": "F", "version": "1.0.0"},
                                "capabilities": {},
                                "features": []
                            })
                        } else {
                            serde_json::json!({})
                        };
                        let reply = Message::Response { id, result };
                        let _ = write_frame(&mut w, &reply.to_vec()).await;
                    }
                }
            })
        })
    }

    struct Rig {
        provider: BridgeProvider,
        store: Arc<RecordingStore>,
        accounts: Arc<InMemoryBridgeAccounts>,
        _dir: tempfile::TempDir,
    }

    fn rig() -> Rig {
        rig_with(scripted_bridge())
    }

    fn rig_with(bridge: ServeFn) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(RecordingStore::default());
        let accounts = Arc::new(InMemoryBridgeAccounts::new());
        let manifest = Manifest {
            id: "fake".into(),
            name: "Fake".into(),
            version: "1.0.0".into(),
            protocol: ProtocolRange {
                min: "1.0".into(),
                max: "1.0".into(),
            },
            exec: "camdeck-bridge-fake.exe".into(),
            brands: vec!["Fake".into()],
            memory_limit_mb: Some(128),
            display_name: "Fake".into(),
            i18n_key: None,
            serial: None,
            login: LoginKind::Password,
        };
        let sup = Supervisor::start(
            manifest,
            dir.path().join("data"),
            Arc::new(InProcSpawner::new().with_bridge("fake", bridge)),
            Arc::new(BridgeAccounts::new(
                "fake".into(),
                store.clone(),
                accounts.clone(),
            )),
            dir.path().join("logs"),
            SupervisorTuning::default(),
        );
        let provider =
            BridgeProvider::new(sup, "fake".into(), store.clone(), accounts.clone(), None);
        Rig {
            provider,
            store,
            accounts,
            _dir: dir,
        }
    }

    #[tokio::test]
    async fn logout_forgets_local_credentials_when_remote_logout_fails() {
        let rig = rig_with(scripted_bridge_with_logout_failure(true));
        save_account(&rig, "acc-1", &["bridge/fake/acc-1/token"]);
        let mut state = rig.provider.inner.sup.state();
        tokio::time::timeout(
            Duration::from_secs(5),
            state.wait_for(|s| *s == BridgeState::Running),
        )
        .await
        .expect("bridge starts")
        .unwrap();

        let result = rig.provider.account_logout("acc-1").await;

        assert!(result.is_err());
        assert_eq!(
            *rig.store.deletes.lock().unwrap(),
            vec!["bridge/fake/acc-1/token", "device-key/bridge/fake/cam-1"]
        );
        assert!(rig.accounts.accounts("fake").is_empty());
    }

    #[tokio::test]
    async fn logout_uses_persisted_device_key_index_when_bridge_and_cache_are_unavailable() {
        let rig = rig_with(scripted_bridge_with_failures(true, true));
        let account = BridgeAccountMeta {
            account_id: "acc-1".into(),
            display_name: "Fake user".into(),
            credential_refs: vec![
                "bridge/fake/acc-1/token".into(),
                "device-key/bridge/fake/cam-1".into(),
            ],
        };
        rig.accounts.save_account("fake", account).unwrap();
        let mut state = rig.provider.inner.sup.state();
        tokio::time::timeout(
            Duration::from_secs(5),
            state.wait_for(|s| *s == BridgeState::Running),
        )
        .await
        .expect("bridge starts")
        .unwrap();

        let result = rig.provider.account_logout("acc-1").await;

        assert!(result.is_err());
        assert_eq!(
            *rig.store.deletes.lock().unwrap(),
            vec!["bridge/fake/acc-1/token", "device-key/bridge/fake/cam-1"]
        );
        assert!(rig.accounts.accounts("fake").is_empty());
    }

    #[tokio::test]
    async fn logout_retains_refs_when_secret_deletion_fails() {
        let rig = rig_with(scripted_bridge_with_logout_failure(true));
        let failed_ref = "device-key/bridge/fake/cam-1";
        save_account(
            &rig,
            "acc-1",
            &["bridge/fake/acc-1/token", "device-key/bridge/fake/cam-1"],
        );
        rig.store
            .delete_failures
            .lock()
            .unwrap()
            .push(failed_ref.into());
        let mut state = rig.provider.inner.sup.state();
        tokio::time::timeout(
            Duration::from_secs(5),
            state.wait_for(|s| *s == BridgeState::Running),
        )
        .await
        .expect("bridge starts")
        .unwrap();

        let result = rig.provider.account_logout("acc-1").await;

        assert!(result.is_err());
        assert_eq!(
            *rig.store.deletes.lock().unwrap(),
            vec!["bridge/fake/acc-1/token", "device-key/bridge/fake/cam-1"]
        );
        assert_eq!(
            rig.accounts.accounts("fake")[0].credential_refs,
            vec![failed_ref]
        );
    }

    #[tokio::test]
    async fn verification_code_ref_is_persisted_on_its_account_for_offline_logout() {
        let rig = rig();
        save_account(&rig, "acc-1", &["bridge/fake/acc-1/token"]);
        let mut state = rig.provider.inner.sup.state();
        tokio::time::timeout(
            Duration::from_secs(5),
            state.wait_for(|s| *s == BridgeState::Running),
        )
        .await
        .expect("bridge starts")
        .unwrap();
        let id = DeviceId::bridge("fake", "cam-1");
        lock(&rig.provider.inner.account_devices).insert("acc-1".into(), vec![id.clone()]);

        rig.provider.track_device_key_ref(&id).unwrap();

        let account = rig.accounts.accounts("fake").remove(0);
        assert_eq!(
            account.credential_refs,
            vec!["bridge/fake/acc-1/token", "device-key/bridge/fake/cam-1"]
        );
        rig.store.gets.lock().unwrap().clear();
        assert!(read_credentials(rig.store.as_ref(), &account).is_none());
        assert_eq!(
            *rig.store.gets.lock().unwrap(),
            vec!["bridge/fake/acc-1/token"]
        );
    }

    #[tokio::test]
    async fn devices_list_backfills_existing_device_key_refs() {
        let rig = rig_with(scripted_bridge_with_logout_failure(true));
        save_account(&rig, "acc-1", &["bridge/fake/acc-1/token"]);
        rig.store
            .present
            .lock()
            .unwrap()
            .push("device-key/bridge/fake/cam-1".into());
        let mut state = rig.provider.inner.sup.state();
        tokio::time::timeout(
            Duration::from_secs(5),
            state.wait_for(|s| *s == BridgeState::Running),
        )
        .await
        .expect("bridge starts")
        .unwrap();

        rig.provider.devices().await.unwrap();

        assert!(
            rig.accounts.accounts("fake")[0]
                .credential_refs
                .contains(&"device-key/bridge/fake/cam-1".to_owned())
        );
    }

    fn creds(key: &str) -> BTreeMap<String, SecretValue> {
        BTreeMap::from([(
            key.to_owned(),
            SecretValue {
                secret: "fake-secret-value".into(),
            },
        )])
    }

    #[tokio::test]
    async fn store_credentials_rejects_unsafe_account_and_key() {
        let rig = rig();
        let inner = &rig.provider.inner;
        let long = "x".repeat(129);
        for bad in [
            "",
            "a/b",
            "a\\b",
            "a\0b",
            "a\nb",
            "a\u{7f}b",
            ".",
            "..",
            long.as_str(),
        ] {
            let r = inner.store_credentials(bad, creds("token")).await;
            assert!(
                matches!(r, Err(Error::Protocol(_))),
                "account {bad:?}: {r:?}"
            );
            let r = inner.store_credentials("acc-1", creds(bad)).await;
            assert!(matches!(r, Err(Error::Protocol(_))), "key {bad:?}: {r:?}");
        }
        // One bad key spoils the whole batch: nothing is written.
        let mut mixed = creds("token");
        mixed.extend(creds("a/b"));
        assert!(inner.store_credentials("acc-1", mixed).await.is_err());
        assert!(rig.store.sets.lock().unwrap().is_empty());

        let ok = "y".repeat(128);
        let refs = inner
            .store_credentials("acc-1", creds("token"))
            .await
            .unwrap();
        assert_eq!(refs, vec!["bridge/fake/acc-1/token".to_owned()]);
        assert!(inner.store_credentials(&ok, creds(&ok)).await.is_ok());
        assert!(
            inner
                .store_credentials("me@example.invalid", creds("token"))
                .await
                .is_ok()
        );
    }

    fn update(account: &str, credentials: BTreeMap<String, SecretValue>) -> CredentialsUpdated {
        CredentialsUpdated {
            account_id: account.to_owned(),
            credentials,
            r#ref: None,
        }
    }

    #[tokio::test]
    async fn credentials_updated_for_an_unknown_account_stores_nothing() {
        let rig = rig();
        let r = rig
            .provider
            .inner
            .credentials_updated(update("made-up", creds("token")))
            .await;
        assert!(matches!(r, Err(Error::Protocol(_))), "{r:?}");
        assert!(rig.store.sets.lock().unwrap().is_empty());
        assert!(rig.accounts.accounts("fake").is_empty());
    }

    #[tokio::test]
    async fn credentials_updated_with_too_many_keys_stores_nothing() {
        let rig = rig();
        save_account(&rig, "acc-1", &[]);
        let many: BTreeMap<String, SecretValue> = (0..=MAX_CREDENTIAL_KEYS)
            .map(|i| {
                (
                    format!("k{i}"),
                    SecretValue {
                        secret: "fake-secret-value".into(),
                    },
                )
            })
            .collect();
        let r = rig
            .provider
            .inner
            .credentials_updated(update("acc-1", many))
            .await;
        assert!(matches!(r, Err(Error::Protocol(_))), "{r:?}");
        assert!(rig.store.sets.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn credentials_updated_for_a_known_account_is_stored_and_tracked() {
        let rig = rig();
        save_account(&rig, "acc-1", &[]);
        rig.provider
            .inner
            .credentials_updated(update("acc-1", creds("token")))
            .await
            .unwrap();
        assert_eq!(
            *rig.store.sets.lock().unwrap(),
            vec!["bridge/fake/acc-1/token".to_owned()]
        );
        assert_eq!(
            rig.accounts.accounts("fake")[0].credential_refs,
            vec!["bridge/fake/acc-1/token".to_owned()]
        );
    }

    fn device(rig: &Rig, account: &str) -> BridgeDevice {
        let wire: WireDevice = serde_json::from_value(serde_json::json!({
            "id": "fake:cam-1",
            "accountId": account,
            "name": "Cam",
            "online": true
        }))
        .unwrap();
        BridgeDevice::new(rig.provider.inner.clone(), wire).unwrap()
    }

    fn open_result(credential_ref: &str) -> StreamOpenResult {
        serde_json::from_value(serde_json::json!({
            "sessionId": "s1",
            "kind": "rtsp",
            "url": "rtsp://192.0.2.10:554/live",
            "auth": {"username": "u", "credentialRef": credential_ref},
            "codec": "h264"
        }))
        .unwrap()
    }

    fn save_account(rig: &Rig, account: &str, refs: &[&str]) {
        rig.accounts
            .save_account(
                "fake",
                BridgeAccountMeta {
                    account_id: account.to_owned(),
                    display_name: account.to_owned(),
                    credential_refs: refs.iter().map(|r| (*r).to_owned()).collect(),
                },
            )
            .unwrap();
    }

    fn open(dev: &BridgeDevice, credential_ref: &str) -> Result<StreamSession, Error> {
        dev.map_open_result(
            open_result(credential_ref),
            "pipe".into(),
            1,
            CapabilityKind::Live,
        )
    }

    #[tokio::test]
    async fn stream_open_refuses_a_credential_ref_the_account_does_not_own() {
        let rig = rig();
        save_account(&rig, "acc-1", &["bridge/fake/acc-1/token"]);
        save_account(&rig, "acc-2", &["bridge/fake/acc-2/token"]);
        let dev = device(&rig, "acc-1");
        let mut state = rig.provider.inner.sup.state();
        tokio::time::timeout(
            Duration::from_secs(5),
            state.wait_for(|s| *s == BridgeState::Running),
        )
        .await
        .expect("bridge starts")
        .unwrap();

        // The first refusal also restarts the bridge, as the userinfo refusal does.
        let first = open(&dev, "mcp/http-token");
        assert!(matches!(first, Err(Error::Internal(_))), "{first:?}");
        tokio::time::timeout(
            Duration::from_secs(5),
            state.wait_for(|s| *s != BridgeState::Running),
        )
        .await
        .expect("bridge is restarted")
        .unwrap();

        for foreign in [
            "bridge/other/acc/x",
            // Right bridge but never written by the core.
            "bridge/fake/acc-1/other",
            // Another account's secret.
            "bridge/fake/acc-2/token",
            "",
        ] {
            let r = open(&dev, foreign);
            assert!(matches!(r, Err(Error::Internal(_))), "{foreign:?}: {r:?}");
        }
        // The supervisor replays the account's own refs after the restart; no other ref is read.
        let read = rig.store.gets.lock().unwrap().clone();
        assert!(
            read.iter()
                .all(|r| r == "bridge/fake/acc-1/token" || r == "bridge/fake/acc-2/token"),
            "{read:?}"
        );
    }

    #[tokio::test]
    async fn stream_open_keeps_a_credential_ref_the_account_owns() {
        let rig = rig();
        save_account(&rig, "acc-1", &["bridge/fake/acc-1/token"]);
        let dev = device(&rig, "acc-1");
        let session = open(&dev, "bridge/fake/acc-1/token").unwrap();
        let SourceDescriptor::Rtsp {
            auth:
                Some(RtspAuth {
                    secret: AuthSecret::Ref(r),
                    ..
                }),
            ..
        } = session.source
        else {
            panic!("expected an RTSP source with a credential ref");
        };
        assert_eq!(r.as_str(), "bridge/fake/acc-1/token");
        assert!(rig.store.gets.lock().unwrap().is_empty());
    }

    mod ptz_presets {
        use super::*;

        struct NullSecretStore;

        impl SecretStore for NullSecretStore {
            fn get(&self, _key: &CredentialRef) -> Result<SecretString, SecretError> {
                Err(SecretError::NotFound)
            }

            fn set(&self, _key: &CredentialRef, _value: &SecretString) -> Result<(), SecretError> {
                Ok(())
            }

            fn delete(&self, _key: &CredentialRef) -> Result<(), SecretError> {
                Ok(())
            }
        }

        struct NoAccounts;

        impl AccountReplay for NoAccounts {
            fn accounts(&self) -> Vec<(String, BTreeMap<String, SecretString>)> {
                Vec::new()
            }
        }

        async fn spawn_ptz_provider(
            handler: impl Fn(&str, &Value) -> Result<Value, crate::proto::message::RpcError>
            + Send
            + Sync
            + 'static,
        ) -> (
            BridgeProvider,
            SupervisorHandle,
            Arc<Mutex<Vec<(String, Value)>>>,
            tempfile::TempDir,
        ) {
            use crate::host::inproc::{InProcSpawner, ServeFn};
            use crate::host::manifest::{LoginKind, Manifest, ProtocolRange};
            use crate::host::supervisor::{Supervisor, SupervisorTuning};
            use crate::proto::framing::{read_frame, write_frame};
            use crate::proto::message::Message;
            use futures::FutureExt as _;
            use serde_json::json;
            use tokio::io::BufReader;

            let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
            let seen_bridge = Arc::clone(&seen);
            let handler = Arc::new(handler);

            let serve: ServeFn = Arc::new(move |r, mut w, _dir| {
                let seen = Arc::clone(&seen_bridge);
                let handler = Arc::clone(&handler);
                async move {
                    let mut r = BufReader::new(r);
                    while let Ok(Some(frame)) = read_frame(&mut r).await {
                        let Ok(msg) = Message::parse(&frame) else {
                            return;
                        };
                        match msg {
                            Message::Request { id, method, params } => {
                                let params = params.unwrap_or(Value::Null);
                                let reply = match method.as_str() {
                                    m::INITIALIZE => Ok(json!({
                                        "protocolVersion": "1.2",
                                        "bridge": {"id": "fake", "name": "Fake", "version": "1.0.0"},
                                        "capabilities": {
                                            "devices": {"list": true},
                                            "ptz": {"continuous": true, "presets": true}
                                        }
                                    })),
                                    m::DEVICES_LIST => Ok(json!({
                                        "devices": [{
                                            "id": "fake:CAM-1",
                                            "accountId": "acc-1",
                                            "name": "Front",
                                            "online": true,
                                            "capabilities": {
                                                "ptz": {"continuous": true, "presets": true}
                                            }
                                        }]
                                    })),
                                    m::PING => Ok(json!({})),
                                    m::SHUTDOWN => Ok(Value::Null),
                                    _ => {
                                        lock(&seen).push((method.clone(), params.clone()));
                                        handler(&method, &params)
                                    }
                                };
                                let out = match reply {
                                    Ok(result) => Message::Response { id, result },
                                    Err(error) => Message::ErrorResponse { id, error },
                                };
                                if write_frame(&mut w, &out.to_vec()).await.is_err() {
                                    return;
                                }
                            }
                            Message::Notification { method, .. } if method == m::EXIT => return,
                            _ => {}
                        }
                    }
                }
                .boxed()
            });

            let spawner = Arc::new(InProcSpawner::new().with_bridge("fake", serve));
            let manifest = Manifest {
                id: "fake".into(),
                name: "Fake".into(),
                version: "1.0.0".into(),
                protocol: ProtocolRange {
                    min: "1.0".into(),
                    max: "1.2".into(),
                },
                exec: "fake".into(),
                brands: vec![],
                memory_limit_mb: None,
                display_name: "Fake".into(),
                i18n_key: None,
                serial: None,
                login: LoginKind::Password,
            };
            let dir = tempfile::tempdir().unwrap();
            let sup = Supervisor::start(
                manifest,
                dir.path().to_path_buf(),
                spawner,
                Arc::new(NoAccounts),
                dir.path().to_path_buf(),
                SupervisorTuning::default(),
            );
            let mut state = sup.state();
            tokio::time::timeout(
                Duration::from_secs(5),
                state.wait_for(|s| *s == BridgeState::Running),
            )
            .await
            .expect("bridge reached Running")
            .unwrap();

            let provider = BridgeProvider::new(
                sup.clone(),
                "fake".into(),
                Arc::new(NullSecretStore),
                Arc::new(InMemoryBridgeAccounts::new()),
                None,
            );
            (provider, sup, seen, dir)
        }

        #[tokio::test]
        async fn bridge_ptz_set_remove_and_rename_preset_round_trip() {
            use crate::proto::codes;
            use crate::proto::message::RpcError;
            use serde_json::json;

            let (provider, sup, seen, _dir) = spawn_ptz_provider(|method, _params| match method {
                m::PTZ_PRESETS_SET => Ok(json!({"presetId": "7"})),
                m::PTZ_PRESETS_REMOVE | m::PTZ_PRESETS_RENAME => Ok(Value::Null),
                other => Err(RpcError::new(
                    codes::METHOD_NOT_FOUND,
                    format!("unexpected {other}"),
                )),
            })
            .await;

            let devices = provider.devices().await.unwrap();
            let ptz = devices[0].ptz().expect("device exposes PTZ");

            let created = ptz.set_preset(Some("Front gate")).await.unwrap();
            assert_eq!(created, PresetId::new("7"));
            let created_unnamed = ptz.set_preset(None).await.unwrap();
            assert_eq!(created_unnamed, PresetId::new("7"));
            ptz.rename_preset(&created, "Side door").await.unwrap();
            ptz.remove_preset(&created).await.unwrap();

            let recorded = lock(&seen).clone();
            assert_eq!(
                recorded,
                vec![
                    (
                        m::PTZ_PRESETS_SET.to_owned(),
                        json!({"deviceId": "fake:CAM-1", "name": "Front gate"}),
                    ),
                    (
                        m::PTZ_PRESETS_SET.to_owned(),
                        json!({"deviceId": "fake:CAM-1"}),
                    ),
                    (
                        m::PTZ_PRESETS_RENAME.to_owned(),
                        json!({"deviceId": "fake:CAM-1", "presetId": "7", "name": "Side door"}),
                    ),
                    (
                        m::PTZ_PRESETS_REMOVE.to_owned(),
                        json!({"deviceId": "fake:CAM-1", "presetId": "7"}),
                    ),
                ]
            );

            sup.shutdown().await;
        }

        #[tokio::test]
        async fn bridge_ptz_preset_errors_map_method_not_found_and_not_supported() {
            use crate::proto::codes;
            use crate::proto::message::RpcError;

            let (provider, sup, _seen, _dir) = spawn_ptz_provider(|method, _params| match method {
                m::PTZ_PRESETS_SET => Err(RpcError::new(codes::NOT_SUPPORTED, "unsupported")),
                m::PTZ_PRESETS_REMOVE => Err(RpcError::new(codes::METHOD_NOT_FOUND, "missing")),
                m::PTZ_PRESETS_RENAME => Err(RpcError::new(codes::NOT_SUPPORTED, "unsupported")),
                other => Err(RpcError::new(
                    codes::METHOD_NOT_FOUND,
                    format!("unexpected {other}"),
                )),
            })
            .await;

            let devices = provider.devices().await.unwrap();
            let ptz = devices[0].ptz().expect("device exposes PTZ");
            let id = PresetId::new("7");

            assert_eq!(
                ptz.set_preset(Some("Gate")).await,
                Err(Error::NotSupported {
                    capability: CapabilityKind::Ptz,
                })
            );
            assert_eq!(
                ptz.remove_preset(&id).await,
                Err(Error::NotSupported {
                    capability: CapabilityKind::Ptz,
                })
            );
            assert_eq!(
                ptz.rename_preset(&id, "Gate").await,
                Err(Error::NotSupported {
                    capability: CapabilityKind::Ptz,
                })
            );

            sup.shutdown().await;
        }
    }
}
