//! Accounts: sign-in, sessions, device lists, settings, and alarms.
//!
//! One [`Accounts`] instance serves the whole bridge. It manages:
//! - pending sign-ins (`login.start` -> `login.submit`),
//! - connected accounts and sessions,
//! - device inventory and caching (`DeviceBook`),
//! - alarm caching, kind mapping, and quota-aware polling (`AlarmBook`).
//!
//! Authorised cloud calls go through [`Accounts::with_session`]. When the cloud indicates
//! `TK1002`/`TK1003` (token expired), the bridge refreshes the token, sends
//! `account.credentialsUpdated` to the host, and retries once.
//!
//! No secrets are ever printed or logged.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camdeck_bridge::proto::methods::{
    self as m, AccountState, AccountStateKind, CredentialsUpdated, DevicesChanged, EventAlarm,
    FieldKind, LoginField, LoginStep, LoginValue, SecretValue, SettingKey, SettingValue,
    SnapshotGetResult, StorageCard, SubscriptionParams, WireAlarm, WireDevice,
};
pub use camdeck_bridge_sdk::Notify;
use camdeck_bridge_sdk::{RpcError, invalid_params, lock, wire};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use tokio::time::Instant;
use uuid::Uuid;

use crate::alarms::{AlarmBook, AlarmRecord, POLL_INITIAL, next_interval};
use crate::api::{ApiError, BoxFut, CloudApi, CloudPreset, CloudRecord, Session, mask_app_id};
use crate::devices::{Delta, DeviceBook, FRESH_FOR, POLL_EVERY, device_id, serial_of};
use crate::log::log;
use crate::maintenance::sd_card_known;
use crate::ptz::PtzSink;

const MSG_SESSION_EXPIRED: &str = "Phiên đăng nhập hết hạn, hãy đăng nhập lại";
const MSG_OFFLINE: &str = "Không kết nối được tới Imou cloud";
const ERR_WRONG_LOGIN: &str = "Sai App ID hoặc App Secret";
const ERR_MISSING_LOGIN: &str = "Vui lòng nhập App ID và App Secret";

struct Account {
    id: String,
    session: tokio::sync::Mutex<Session>,
    state: StdMutex<Option<AccountStateKind>>,
    /// Serialises list refreshes started by a miss in `account_for_serial`, and remembers
    /// the last failure so a broken cloud is not asked again for [`FRESH_FOR`].
    refresh: tokio::sync::Mutex<Option<(Instant, ApiError)>>,
}

impl Account {
    fn state(&self) -> Option<AccountStateKind> {
        *lock(&self.state)
    }
}

/// The account manager.
pub struct Accounts {
    api: Arc<dyn CloudApi>,
    notify: Arc<dyn Notify>,
    logins: StdMutex<HashMap<String, ()>>,
    accounts: StdMutex<HashMap<String, Arc<Account>>>,
    book: StdMutex<DeviceBook>,
    alarms: StdMutex<AlarmBook>,
    subscription_id: StdMutex<Option<String>>,
    alarm_poll_interval: StdMutex<Duration>,
}

/// Map an `ApiError` to an `RpcError`.
#[must_use]
pub fn rpc_err(e: &ApiError) -> RpcError {
    let mut err = RpcError::new(e.rpc_code(), e.to_string());
    if let ApiError::Vendor { code, .. } = e {
        err.data = Some(json!({ "vendorCode": code }));
    }
    err
}

fn field(name: &str, label: &str, kind: FieldKind) -> LoginField {
    LoginField {
        name: name.to_string(),
        label: label.to_string(),
        kind,
        image: None,
    }
}

fn input_form(login_id: &str, error: Option<&str>) -> LoginStep {
    LoginStep::UserInput {
        login_id: login_id.to_string(),
        fields: vec![
            field("appId", "App ID", FieldKind::Text),
            field("appSecret", "App Secret", FieldKind::Secret),
        ],
        error: error.map(str::to_string),
    }
}

fn text<'a>(values: &'a BTreeMap<String, LoginValue>, name: &str) -> Option<&'a str> {
    match values.get(name)? {
        LoginValue::Text(t) => Some(t),
        LoginValue::Secret(s) => Some(&s.secret),
    }
}

impl Accounts {
    #[must_use]
    pub fn new(api: Arc<dyn CloudApi>, notify: Arc<dyn Notify>) -> Arc<Self> {
        Arc::new(Self {
            api,
            notify,
            logins: StdMutex::new(HashMap::new()),
            accounts: StdMutex::new(HashMap::new()),
            book: StdMutex::new(DeviceBook::new()),
            alarms: StdMutex::new(AlarmBook::new()),
            subscription_id: StdMutex::new(None),
            alarm_poll_interval: StdMutex::new(POLL_INITIAL),
        })
    }

    /// Access to the underlying device book.
    #[must_use]
    pub fn device_book(&self) -> &StdMutex<DeviceBook> {
        &self.book
    }

    // ---- Sign-in -------------------------------------------------------------------

    pub fn login_start(&self) -> Value {
        let id = Uuid::new_v4().to_string();
        lock(&self.logins).insert(id.clone(), ());
        wire(input_form(&id, None))
    }

    pub fn login_cancel(&self, login_id: &str) {
        lock(&self.logins).remove(login_id);
    }

    pub async fn login_submit(
        &self,
        login_id: &str,
        values: &BTreeMap<String, LoginValue>,
    ) -> Result<Value, RpcError> {
        if lock(&self.logins).remove(login_id).is_none() {
            return Err(invalid_params("unknown loginId"));
        }

        let app_id = text(values, "appId")
            .or_else(|| text(values, "account"))
            .map(str::trim)
            .unwrap_or_default();
        let app_secret = text(values, "appSecret")
            .or_else(|| text(values, "password"))
            .map(str::trim)
            .unwrap_or_default();

        if app_id.is_empty() || app_secret.is_empty() {
            lock(&self.logins).insert(login_id.to_string(), ());
            return Ok(wire(input_form(login_id, Some(ERR_MISSING_LOGIN))));
        }

        let secret = SecretString::from(app_secret.to_string());
        match self.api.login(app_id, &secret).await {
            Ok(session) => {
                let step = LoginStep::Complete {
                    login_id: login_id.to_string(),
                    account_id: session.account_id.clone(),
                    display_name: Some(mask_app_id(app_id)),
                    credentials: session.to_credentials(),
                };
                Ok(wire(step))
            }
            Err(ApiError::Auth) => {
                lock(&self.logins).insert(login_id.to_string(), ());
                Ok(wire(input_form(login_id, Some(ERR_WRONG_LOGIN))))
            }
            Err(e) => {
                lock(&self.logins).insert(login_id.to_string(), ());
                Err(rpc_err(&e))
            }
        }
    }

    // ---- Connection ----------------------------------------------------------------

    pub fn connect(
        self: &Arc<Self>,
        account_id: &str,
        credentials: &BTreeMap<String, SecretValue>,
    ) -> BoxFut<'static, ()> {
        let this = self.clone();
        let account_id = account_id.to_string();
        let session = Session::from_credentials(credentials);
        let account = session.ok().map(|session| {
            let account = Arc::new(Account {
                id: account_id.clone(),
                session: tokio::sync::Mutex::new(session),
                state: StdMutex::new(None),
                refresh: tokio::sync::Mutex::new(None),
            });
            lock(&self.accounts).insert(account_id.clone(), account.clone());
            lock(&self.book).connect(&account_id);
            account
        });

        Box::pin(async move {
            let Some(account) = account else {
                this.send_state(
                    &account_id,
                    AccountStateKind::BadCredentials,
                    Some(MSG_SESSION_EXPIRED),
                    true,
                )
                .await;
                return;
            };

            this.set_state(&account, AccountStateKind::Connecting, None, false)
                .await;
            match this.refresh_account(&account).await {
                Ok(_) => {
                    this.set_state(&account, AccountStateKind::Connected, None, false)
                        .await;
                    this.poll_alarms_once().await;
                }
                Err(ApiError::Auth | ApiError::TokenExpired | ApiError::TokenRateLimit) => {
                    // Already marked bad credentials in with_session
                }
                Err(e) => {
                    log(
                        "warn",
                        "first device fetch failed",
                        json!({ "error": e.to_string() }),
                    );
                    this.set_state(
                        &account,
                        AccountStateKind::TransientDisconnect,
                        Some(MSG_OFFLINE),
                        false,
                    )
                    .await;
                }
            }
        })
    }

    /// Drops an account's session, devices and alarms. Serves both `account.disconnect` and
    /// `account.logout`, which do the same on this bridge.
    pub async fn disconnect(&self, account_id: &str) {
        lock(&self.accounts).remove(account_id);
        let delta = lock(&self.book).disconnect(account_id);
        lock(&self.alarms).remove_account(account_id);
        if let Some(d) = delta {
            self.emit_delta(d).await;
        }
    }

    // ---- State ---------------------------------------------------------------------

    fn is_current(&self, account: &Arc<Account>) -> bool {
        lock(&self.accounts)
            .get(&account.id)
            .is_some_and(|a| Arc::ptr_eq(a, account))
    }

    async fn send_state(
        &self,
        account_id: &str,
        kind: AccountStateKind,
        message: Option<&str>,
        block_auto_reconnect: bool,
    ) {
        let state = AccountState {
            account_id: account_id.to_string(),
            state: kind,
            message: message.map(str::to_string),
            block_auto_reconnect,
        };
        self.notify.notify(m::ACCOUNT_STATE, wire(state)).await;
    }

    async fn set_state(
        &self,
        account: &Arc<Account>,
        kind: AccountStateKind,
        message: Option<&str>,
        block_auto_reconnect: bool,
    ) {
        if !self.is_current(account) {
            return;
        }
        {
            let mut state = lock(&account.state);
            if *state == Some(kind) {
                return;
            }
            *state = Some(kind);
        }
        self.send_state(&account.id, kind, message, block_auto_reconnect)
            .await;
    }

    async fn mark_bad(&self, account: &Arc<Account>) {
        self.set_state(
            account,
            AccountStateKind::BadCredentials,
            Some(MSG_SESSION_EXPIRED),
            true,
        )
        .await;
    }

    async fn emit_delta(&self, d: Delta) {
        if d.added.is_empty() && d.updated.is_empty() && d.removed.is_empty() {
            return;
        }
        let params = wire(DevicesChanged {
            account_id: Some(d.account_id),
            added: d.added,
            updated: d.updated,
            removed: d.removed,
        });
        self.notify.notify(m::DEVICES_CHANGED, params).await;
    }

    // ---- Session management & Retries ----------------------------------------------

    async fn with_session<T, F>(&self, account: &Arc<Account>, op: F) -> Result<T, ApiError>
    where
        F: Fn(Arc<dyn CloudApi>, Session) -> BoxFut<'static, Result<T, ApiError>>,
    {
        if account.state() == Some(AccountStateKind::BadCredentials) {
            return Err(ApiError::Auth);
        }
        let used = account.session.lock().await.clone();
        let used_token = used.access_token.expose_secret().to_string();
        match op(self.api.clone(), used).await {
            Err(ApiError::TokenExpired) => {}
            other => return other,
        }

        let fresh = self.refresh(account, &used_token).await?;
        op(self.api.clone(), fresh).await
    }

    async fn refresh(&self, account: &Arc<Account>, used_token: &str) -> Result<Session, ApiError> {
        let mut stored = account.session.lock().await;
        if stored.access_token.expose_secret() != used_token {
            return Ok(stored.clone());
        }

        match self.api.refresh_token(&stored).await {
            Ok(fresh) => {
                *stored = fresh.clone();
                drop(stored);
                let update = CredentialsUpdated {
                    account_id: account.id.clone(),
                    credentials: fresh.to_credentials(),
                    r#ref: None,
                };
                self.notify
                    .notify(m::ACCOUNT_CREDENTIALS_UPDATED, wire(update))
                    .await;
                Ok(fresh)
            }
            Err(ApiError::Auth | ApiError::TokenExpired | ApiError::TokenRateLimit) => {
                drop(stored);
                log("warn", "session refresh refused", json!({}));
                self.mark_bad(account).await;
                Err(ApiError::Auth)
            }
            Err(e) => Err(e),
        }
    }

    // ---- Devices -------------------------------------------------------------------

    async fn refresh_account(&self, account: &Arc<Account>) -> Result<Delta, ApiError> {
        let devices = self
            .with_session(account, |api, s| {
                Box::pin(async move { api.devices(&s).await })
            })
            .await?;
        Ok(lock(&self.book).update(&account.id, devices))
    }

    fn snapshot(&self) -> Vec<Arc<Account>> {
        let mut all: Vec<Arc<Account>> = lock(&self.accounts).values().cloned().collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }

    pub async fn list_devices(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<WireDevice>, RpcError> {
        for account in self.snapshot() {
            if account_id.is_some_and(|a| a != account.id) {
                continue;
            }
            if !lock(&self.book).is_stale(&account.id) {
                continue;
            }
            if let Err(e) = self.refresh_account(&account).await {
                if account_id.is_some() {
                    return Err(rpc_err(&e));
                }
                log(
                    "warn",
                    "device refresh failed, using cached list",
                    json!({ "error": e.to_string() }),
                );
            }
        }
        Ok(lock(&self.book).list(account_id))
    }

    pub async fn device(&self, device_id_str: &str) -> Result<WireDevice, RpcError> {
        if let Some(d) = lock(&self.book).find(device_id_str) {
            return Ok(d);
        }
        let list = self.list_devices(None).await?;
        list.into_iter()
            .find(|d| d.id == device_id_str)
            .ok_or_else(|| invalid_params(format!("unknown device {device_id_str}")))
    }

    pub async fn poll_once(&self) {
        for account in self.snapshot() {
            if account.state() == Some(AccountStateKind::BadCredentials) {
                continue;
            }
            match self.refresh_account(&account).await {
                Ok(delta) => {
                    self.emit_delta(delta).await;
                    if account.state() == Some(AccountStateKind::TransientDisconnect) {
                        self.set_state(&account, AccountStateKind::Connected, None, false)
                            .await;
                    }
                }
                Err(ApiError::Auth | ApiError::TokenExpired | ApiError::TokenRateLimit) => {}
                Err(e) => {
                    log(
                        "warn",
                        "device poll failed",
                        json!({ "error": e.to_string() }),
                    );
                    self.set_state(
                        &account,
                        AccountStateKind::TransientDisconnect,
                        Some(MSG_OFFLINE),
                        false,
                    )
                    .await;
                }
            }
        }
    }

    pub async fn poll_forever(self: Arc<Self>) {
        loop {
            tokio::time::sleep(POLL_EVERY).await;
            self.poll_once().await;
        }
    }

    // ---- Events & Alarms -----------------------------------------------------------

    pub fn subscribe_events(&self) -> Value {
        let mut id = lock(&self.subscription_id);
        let sid = id.get_or_insert_with(|| Uuid::new_v4().to_string()).clone();
        wire(SubscriptionParams {
            subscription_id: sid,
        })
    }

    pub fn unsubscribe_events(&self) {
        *lock(&self.subscription_id) = None;
    }

    #[must_use]
    pub fn list_alarms(
        &self,
        device_id_str: &str,
        limit: Option<usize>,
        before: Option<&str>,
    ) -> Vec<WireAlarm> {
        lock(&self.alarms).list(device_id_str, limit, before)
    }

    pub async fn alarm_picture(
        &self,
        device_id_str: &str,
        alarm_id: &str,
    ) -> Result<Value, ApiError> {
        let url = lock(&self.alarms)
            .picture_url(device_id_str, alarm_id)
            .ok_or(ApiError::NotSupported)?;
        let serial = serial_of(device_id_str).ok_or(ApiError::NotSupported)?;
        let account = self.account_for_serial(serial).await?;

        let pic = self
            .with_session(&account, move |api, s| {
                let url = url.clone();
                Box::pin(async move { api.alarm_picture(&s, &url).await })
            })
            .await?;

        let result = SnapshotGetResult::Inline {
            mime: pic.mime.to_string(),
            data: B64.encode(&pic.bytes),
        };
        Ok(wire(result))
    }

    pub async fn poll_alarms_once(&self) {
        let mut had_alarms = false;
        for account in self.snapshot() {
            if account.state() == Some(AccountStateKind::BadCredentials) {
                continue;
            }
            let cursor = lock(&self.alarms).cursor(&account.id);
            let result = self
                .with_session(&account, move |api, s| {
                    Box::pin(async move { api.alarms(&s, None, cursor).await })
                })
                .await;

            match result {
                Ok(alarms) => {
                    if !alarms.is_empty() {
                        had_alarms = true;
                    }
                    let fresh = lock(&self.alarms).ingest(&account.id, alarms);
                    self.emit_alarms(fresh).await;
                }
                Err(ApiError::Auth | ApiError::TokenExpired | ApiError::TokenRateLimit) => {}
                Err(e) => {
                    log(
                        "warn",
                        "alarm poll failed",
                        json!({ "error": e.to_string() }),
                    );
                }
            }
        }
        let mut interval = lock(&self.alarm_poll_interval);
        *interval = next_interval(*interval, had_alarms);
    }

    async fn emit_alarms(&self, fresh: Vec<AlarmRecord>) {
        let Some(sid) = lock(&self.subscription_id).clone() else {
            return;
        };
        for record in fresh {
            let note = EventAlarm {
                subscription_id: sid.clone(),
                alarm: record.wire,
            };
            self.notify.notify(m::EVENT_ALARM, wire(note)).await;
        }
    }

    pub async fn poll_alarms_forever(self: Arc<Self>) {
        loop {
            let wait = *lock(&self.alarm_poll_interval);
            tokio::time::sleep(wait).await;
            self.poll_alarms_once().await;
        }
    }

    // ---- Settings & Presets --------------------------------------------------------

    /// The account whose device list holds `serial`. It is never sent through some other
    /// account's session:
    /// - no account connected is [`ApiError::Offline`], as before;
    /// - accounts connected but none lists the serial is [`ApiError::UnknownDevice`].
    ///
    /// A freshly connected account lists its devices only after its first fetch, which may
    /// still be running, and a camera added in the cloud shows up only on the next fetch. So
    /// before giving up, every account whose list is stale is refreshed once. If one of those
    /// refreshes fails the list may be incomplete, so its error is returned, not
    /// `UnknownDevice`.
    /// Refreshes the account's device list if it is stale, one caller at a time: callers
    /// that arrive while a refresh runs wait for it and then see a fresh list. A failed
    /// refresh is remembered for [`FRESH_FOR`] and returned to later callers without
    /// asking the cloud again. A refresh that changes the list is announced to the host.
    async fn refresh_if_stale(&self, account: &Arc<Account>) -> Result<(), ApiError> {
        let mut gate = account.refresh.lock().await;
        if !lock(&self.book).is_stale(&account.id) {
            return Ok(());
        }
        if let Some((at, err)) = gate.as_ref()
            && at.elapsed() < FRESH_FOR
        {
            return Err(err.clone());
        }
        match self.refresh_account(account).await {
            Ok(delta) => {
                *gate = None;
                drop(gate);
                self.emit_delta(delta).await;
                Ok(())
            }
            Err(e) => {
                *gate = Some((Instant::now(), e.clone()));
                Err(e)
            }
        }
    }

    async fn account_for_serial(&self, serial: &str) -> Result<Arc<Account>, ApiError> {
        let id = device_id(serial);
        let accounts = self.snapshot();
        if accounts.is_empty() {
            return Err(ApiError::Offline("no account connected".into()));
        }
        let listing = |accounts: &[Arc<Account>]| {
            let book = lock(&self.book);
            accounts
                .iter()
                .find(|acc| book.list(Some(&acc.id)).iter().any(|d| d.id == id))
                .cloned()
        };
        if let Some(acc) = listing(&accounts) {
            return Ok(acc);
        }
        let mut refresh_error = None;
        for acc in &accounts {
            if let Err(e) = self.refresh_if_stale(acc).await {
                refresh_error.get_or_insert(e);
            }
            // Stop at the first account that turns out to list the camera.
            if let Some(found) = listing(&accounts) {
                return Ok(found);
            }
        }
        Err(refresh_error.unwrap_or(ApiError::UnknownDevice))
    }

    pub async fn presets(&self, serial: &str) -> Result<Vec<CloudPreset>, ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            Box::pin(async move { api.collections(&s, &serial).await })
        })
        .await
    }

    pub async fn goto_preset(&self, serial: &str, collection_id: u32) -> Result<(), ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            Box::pin(async move { api.turn_collection(&s, &serial, collection_id).await })
        })
        .await
    }

    pub async fn set_preset(&self, serial: &str, name: &str) -> Result<u32, ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        let name = name.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            let name = name.clone();
            Box::pin(async move { api.set_collection(&s, &serial, &name).await })
        })
        .await
    }

    pub async fn rename_preset(
        &self,
        serial: &str,
        collection_id: u32,
        name: &str,
    ) -> Result<(), ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        let name = name.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            let name = name.clone();
            Box::pin(async move {
                api.rename_collection(&s, &serial, collection_id, &name)
                    .await
            })
        })
        .await
    }

    pub async fn remove_preset(&self, serial: &str, collection_id: u32) -> Result<(), ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            Box::pin(async move { api.delete_collection(&s, &serial, collection_id).await })
        })
        .await
    }

    pub async fn reboot(&self, serial: &str) -> Result<(), ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            Box::pin(async move { api.reboot(&s, &serial).await })
        })
        .await
    }

    pub async fn storage(&self, serial: &str) -> Result<Vec<StorageCard>, ApiError> {
        let account = self.account_for_serial(serial).await?;
        let owned_serial = serial.to_string();
        let read = self
            .with_session(&account, move |api, s| {
                let serial = owned_serial.clone();
                Box::pin(async move { api.storage(&s, &serial).await })
            })
            .await;
        let known = match &read {
            Ok(cards) => Some(sd_card_known(cards)),
            Err(ApiError::Protocol(_)) => Some(None),
            Err(_) => None,
        };
        if let Some(sd_card) = known {
            let deltas = lock(&self.book).set_sd_card(serial, sd_card);
            for delta in deltas {
                self.emit_delta(delta).await;
            }
        }
        read
    }

    pub async fn cloud_records(
        &self,
        serial: &str,
        begin: i64,
        end: i64,
    ) -> Result<Vec<CloudRecord>, ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            Box::pin(async move { api.cloud_records(&s, &serial, begin, end).await })
        })
        .await
    }

    pub async fn get_setting(
        &self,
        serial: &str,
        key: SettingKey,
    ) -> Result<SettingValue, ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            Box::pin(async move { api.get_setting(&s, &serial, key).await })
        })
        .await
    }

    pub async fn set_setting(
        &self,
        serial: &str,
        key: SettingKey,
        value: &SettingValue,
    ) -> Result<SettingValue, ApiError> {
        let account = self.account_for_serial(serial).await?;
        let serial = serial.to_string();
        let value = value.clone();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            let value = value.clone();
            Box::pin(async move { api.set_setting(&s, &serial, key, &value).await })
        })
        .await
    }
}

impl PtzSink for Accounts {
    fn move_ptz<'a>(
        &'a self,
        serial: &'a str,
        operation: u8,
        duration_ms: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let account = self.account_for_serial(serial).await?;
            let serial = serial.to_string();
            self.with_session(&account, move |api, s| {
                let serial = serial.clone();
                Box::pin(async move { api.ptz_move(&s, &serial, operation, duration_ms).await })
            })
            .await
        })
    }
}
