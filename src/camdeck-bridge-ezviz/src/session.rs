//! Accounts: sign-in, sessions, device lists and the calls that need a session.
//!
//! One [`Accounts`] value serves the whole bridge. It owns
//!
//! - the pending sign-ins (`login.start` .. `login.submit` .. complete),
//! - the connected accounts and their sessions,
//! - the [`DeviceBook`] with every account's cameras.
//!
//! Every authorised cloud call goes through [`Accounts::with_session`]: when the cloud
//! says the session expired the bridge refreshes it once, tells the core about the new
//! credentials (`account.credentialsUpdated`) and retries once. When the refresh itself
//! is refused the account becomes `BAD_CREDENTIALS` with `blockAutoReconnect`, so the core
//! asks the user to sign in again instead of retrying forever.
//!
//! No secret is ever logged here: log fields carry error kinds and counts only.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use camdeck_bridge::proto::codes;
use camdeck_bridge::proto::message::RpcError;
use camdeck_bridge::proto::methods::{
    self as m, AccountState, AccountStateKind, CredentialsUpdated, DevicesChanged, FieldKind,
    LoginField, LoginStep, LoginValue, SecretValue, WireDevice,
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::api::{
    ApiError, BoxFut, CloudApi, CloudPreset, LoginOutcome, LoginRequest, PtzAction, PtzDirection,
    Session, account_id_for, mask_account,
};
use crate::devices::{Delta, DeviceBook, FRESH_FOR, POLL_EVERY, device_id};
use crate::log::log;
use crate::ptz::PtzSink;

/// Shown when the cloud refuses the stored session for good.
const MSG_SESSION_EXPIRED: &str = "Phiên đăng nhập hết hạn, hãy đăng nhập lại";
/// Shown when the cloud cannot be reached.
const MSG_OFFLINE: &str = "Không kết nối được tới EZVIZ";
/// Sign-in form errors.
const ERR_WRONG_LOGIN: &str = "Sai tài khoản hoặc mật khẩu";
const ERR_MISSING_LOGIN: &str = "Nhập tài khoản và mật khẩu";
const ERR_WRONG_CODE: &str = "Mã xác minh không đúng";
const ERR_CAPTCHA_REQUIRED: &str = "EZVIZ yêu cầu xác thực CAPTCHA khi gửi mã xác minh (mã 1141). Hãy mở ứng dụng EZVIZ trên điện thoại để đăng nhập hoặc xác nhận một lần, hoặc đợi vài phút rồi bấm Gửi để thử lại.";

/// Where the account manager sends notifications. The RPC layer implements it by writing
/// the notification to stdout in order with the replies.
pub trait Notify: Send + Sync + 'static {
    /// Sends one notification.
    fn notify<'a>(&'a self, method: &'static str, params: Value) -> BoxFut<'a, ()>;
}

/// A pending sign-in that already passed the password step and waits for the code.
struct PendingCode {
    request: LoginRequest,
}

/// One `login.start`. `awaiting_code` is set once the cloud asked for a verification code.
struct Login {
    awaiting_code: Option<PendingCode>,
}

struct Account {
    id: String,
    session: tokio::sync::Mutex<Session>,
    state: Mutex<Option<AccountStateKind>>,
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
    feature_code: String,
    logins: Mutex<HashMap<String, Login>>,
    accounts: Mutex<HashMap<String, Arc<Account>>>,
    book: Mutex<DeviceBook>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The RPC error for a cloud error. The message never carries a secret.
pub fn rpc_err(e: &ApiError) -> RpcError {
    let mut err = RpcError::new(e.rpc_code(), e.to_string());
    if let ApiError::Vendor { code } = e {
        err.data = Some(json!({"vendorCode": code}));
    }
    err
}

fn invalid_params(msg: impl Into<String>) -> RpcError {
    RpcError::new(codes::INVALID_PARAMS, msg)
}

fn field(name: &str, label: &str, kind: FieldKind) -> LoginField {
    LoginField {
        name: name.to_string(),
        label: label.to_string(),
        kind,
    }
}

fn password_form(login_id: &str, error: Option<&str>) -> LoginStep {
    LoginStep::UserInput {
        login_id: login_id.to_string(),
        fields: vec![
            field("account", "Email hoặc số điện thoại", FieldKind::Text),
            field("password", "Mật khẩu", FieldKind::Secret),
            field("region", "Khu vực (để trống nếu không rõ)", FieldKind::Text),
        ],
        error: error.map(str::to_string),
    }
}

fn code_form(login_id: &str, error: Option<&str>) -> LoginStep {
    LoginStep::UserInput {
        login_id: login_id.to_string(),
        fields: vec![field(
            "smsCode",
            "Mã xác minh (SMS/email)",
            FieldKind::Secret,
        )],
        error: error.map(str::to_string),
    }
}

/// A submitted value as text, whether it came as plain text or as a secret.
fn text<'a>(values: &'a BTreeMap<String, LoginValue>, name: &str) -> Option<&'a str> {
    match values.get(name)? {
        LoginValue::Text(t) => Some(t),
        LoginValue::Secret(s) => Some(&s.secret),
    }
}

fn step_value(step: &LoginStep) -> Value {
    serde_json::to_value(step).expect("a login step always serializes")
}

impl Accounts {
    /// A manager sending cloud calls to `api` and notifications to `notify`. A fresh
    /// feature code is generated for every process; signed-in sessions keep the one they
    /// were created with.
    pub fn new(api: Arc<dyn CloudApi>, notify: Arc<dyn Notify>) -> Arc<Self> {
        Arc::new(Accounts {
            api,
            notify,
            feature_code: Uuid::new_v4().to_string(),
            logins: Mutex::new(HashMap::new()),
            accounts: Mutex::new(HashMap::new()),
            book: Mutex::new(DeviceBook::new()),
        })
    }

    // ---- sign-in -------------------------------------------------------------------

    /// `login.start`: the first form.
    pub fn login_start(&self) -> Value {
        let id = Uuid::new_v4().to_string();
        lock(&self.logins).insert(
            id.clone(),
            Login {
                awaiting_code: None,
            },
        );
        step_value(&password_form(&id, None))
    }

    /// `login.cancel`: forgets the sign-in, dropping the password it holds.
    pub fn login_cancel(&self, login_id: &str) {
        lock(&self.logins).remove(login_id);
    }

    /// `login.submit`: runs one step of the sign-in.
    pub async fn login_submit(
        &self,
        login_id: &str,
        values: &BTreeMap<String, LoginValue>,
    ) -> Result<Value, RpcError> {
        // Take the entry out so no lock is held across the cloud call; put it back when
        // the sign-in is not finished.
        let login = lock(&self.logins)
            .remove(login_id)
            .ok_or_else(|| invalid_params("unknown loginId"))?;
        let (step, keep) = match login.awaiting_code {
            None => self.submit_password(login_id, values).await,
            Some(pending) => self.submit_code(login_id, values, pending).await,
        }?;
        if let Some(login) = keep {
            lock(&self.logins).insert(login_id.to_string(), login);
        }
        Ok(step_value(&step))
    }

    async fn submit_password(
        &self,
        login_id: &str,
        values: &BTreeMap<String, LoginValue>,
    ) -> Result<(LoginStep, Option<Login>), RpcError> {
        let again = |error: &str| {
            Ok((
                password_form(login_id, Some(error)),
                Some(Login {
                    awaiting_code: None,
                }),
            ))
        };
        let account = text(values, "account").map(str::trim).unwrap_or_default();
        let password = text(values, "password").unwrap_or_default();
        if account.is_empty() || password.is_empty() {
            return again(ERR_MISSING_LOGIN);
        }
        let request = LoginRequest {
            account: account.to_string(),
            password: SecretString::from(password.to_string()),
            region: text(values, "region")
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .map(str::to_string),
            sms_code: None,
            feature_code: self.feature_code.clone(),
        };
        match self.api.login(&request).await {
            Ok(LoginOutcome::Session(session)) => {
                Ok((complete(login_id, &request.account, &session), None))
            }
            Ok(LoginOutcome::MfaRequired) => {
                if let Err(e) = self.api.send_mfa_code(&request).await {
                    if let ApiError::Vendor { code } = &e
                        && code == "1141"
                    {
                        log(
                            "warn",
                            "verification code request requires captcha",
                            json!({"code": "1141"}),
                        );
                        return again(ERR_CAPTCHA_REQUIRED);
                    }
                    log(
                        "warn",
                        "verification code request failed",
                        json!({"error": e.to_string()}),
                    );
                    return Err(self.keep_login_after(login_id, None, e));
                }
                Ok((
                    code_form(login_id, None),
                    Some(Login {
                        awaiting_code: Some(PendingCode { request }),
                    }),
                ))
            }
            Err(ApiError::Auth) => again(ERR_WRONG_LOGIN),
            Err(ApiError::Vendor { code }) if code == "1141" => {
                log("warn", "login requires captcha", json!({"code": "1141"}));
                again(ERR_CAPTCHA_REQUIRED)
            }
            Err(e) => Err(self.keep_login_after(login_id, None, e)),
        }
    }

    async fn submit_code(
        &self,
        login_id: &str,
        values: &BTreeMap<String, LoginValue>,
        mut pending: PendingCode,
    ) -> Result<(LoginStep, Option<Login>), RpcError> {
        let code = text(values, "smsCode").map(str::trim).unwrap_or_default();
        let ask_again = |pending: PendingCode| {
            Ok((
                code_form(login_id, Some(ERR_WRONG_CODE)),
                Some(Login {
                    awaiting_code: Some(pending),
                }),
            ))
        };
        if code.is_empty() {
            return ask_again(pending);
        }
        pending.request.sms_code = Some(SecretString::from(code.to_string()));
        match self.api.login(&pending.request).await {
            Ok(LoginOutcome::Session(session)) => {
                Ok((complete(login_id, &pending.request.account, &session), None))
            }
            Ok(LoginOutcome::MfaRequired) | Err(ApiError::MfaWrong) => {
                pending.request.sms_code = None;
                ask_again(pending)
            }
            Err(ApiError::Auth) => Ok((
                password_form(login_id, Some(ERR_WRONG_LOGIN)),
                Some(Login {
                    awaiting_code: None,
                }),
            )),
            Err(e) => {
                pending.request.sms_code = None;
                Err(self.keep_login_after(login_id, Some(pending), e))
            }
        }
    }

    /// A cloud failure during sign-in (offline, rate limit, ...): the user may retry the
    /// same step, so the sign-in stays open.
    fn keep_login_after(
        &self,
        login_id: &str,
        awaiting_code: Option<PendingCode>,
        e: ApiError,
    ) -> RpcError {
        lock(&self.logins).insert(login_id.to_string(), Login { awaiting_code });
        rpc_err(&e)
    }

    // ---- connecting ----------------------------------------------------------------

    /// `account.connect`, first half: registers the account so later requests find it.
    /// The returned future is the second half (state notifications and the first device
    /// fetch); the caller runs it after the reply is written.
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
                state: Mutex::new(None),
            });
            lock(&self.accounts).insert(account_id.clone(), account.clone());
            lock(&self.book).connect(&account_id);
            account
        });
        Box::pin(async move {
            let Some(account) = account else {
                // Unusable credentials: nothing to retry, the user must sign in again.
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
                }
                Err(ApiError::Auth | ApiError::SessionExpired) => {
                    // with_session already reported BAD_CREDENTIALS.
                }
                Err(e) => {
                    log(
                        "warn",
                        "first device fetch failed",
                        json!({"error": e.to_string()}),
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

    /// `account.disconnect`: forgets the account's session; does nothing if unknown.
    pub async fn disconnect(&self, account_id: &str) {
        self.forget(account_id).await;
    }

    /// `account.logout`: ends the cloud session (a failure is only logged), then forgets
    /// the account.
    pub async fn logout(&self, account_id: &str) {
        let account = lock(&self.accounts).get(account_id).cloned();
        if let Some(account) = account {
            let session = account.session.lock().await.clone();
            if let Err(e) = self.api.logout(&session).await {
                log(
                    "info",
                    "cloud logout failed",
                    json!({"error": e.to_string()}),
                );
            }
        }
        self.forget(account_id).await;
    }

    async fn forget(&self, account_id: &str) {
        lock(&self.accounts).remove(account_id);
        let deltas = lock(&self.book).remove_account(account_id);
        self.emit_deltas(deltas).await;
    }

    // ---- state ---------------------------------------------------------------------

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
        let params = serde_json::to_value(state).expect("account state serializes");
        self.notify.notify(m::ACCOUNT_STATE, params).await;
    }

    /// Notifies a state change, once per change, and only for the account that is still
    /// registered.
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

    async fn emit_deltas(&self, deltas: Vec<Delta>) {
        for d in deltas {
            let params = serde_json::to_value(DevicesChanged {
                account_id: Some(d.account_id),
                added: d.added,
                updated: d.updated,
                removed: d.removed,
            })
            .expect("devices.changed serializes");
            self.notify.notify(m::DEVICES_CHANGED, params).await;
        }
    }

    // ---- authorised calls ----------------------------------------------------------

    /// Runs `op` with the account's session. On `SessionExpired` the session is refreshed
    /// once (shared with concurrent callers), `account.credentialsUpdated` is sent and
    /// `op` runs once more. A refused refresh marks the account `BAD_CREDENTIALS` and
    /// returns [`ApiError::Auth`].
    async fn with_session<T, F>(&self, account: &Arc<Account>, op: F) -> Result<T, ApiError>
    where
        F: Fn(Arc<dyn CloudApi>, Session) -> BoxFut<'static, Result<T, ApiError>>,
    {
        if account.state() == Some(AccountStateKind::BadCredentials) {
            return Err(ApiError::Auth);
        }
        let used = account.session.lock().await.clone();
        let used_id = used.session_id.expose_secret().to_string();
        match op(self.api.clone(), used).await {
            Err(ApiError::SessionExpired) => {}
            other => return other,
        }
        let fresh = self.refresh(account, &used_id).await?;
        op(self.api.clone(), fresh).await
    }

    /// Replaces the session that was seen expiring (`used_id`). If another caller already
    /// replaced it, that newer session is returned without a second cloud call.
    async fn refresh(&self, account: &Arc<Account>, used_id: &str) -> Result<Session, ApiError> {
        let mut stored = account.session.lock().await;
        if stored.session_id.expose_secret() != used_id {
            return Ok(stored.clone());
        }
        match self.api.refresh(&stored).await {
            Ok(fresh) => {
                *stored = fresh.clone();
                drop(stored);
                let update = CredentialsUpdated {
                    account_id: account.id.clone(),
                    credentials: fresh.to_credentials(),
                    r#ref: None,
                };
                let params = serde_json::to_value(update).expect("credentials update serializes");
                self.notify
                    .notify(m::ACCOUNT_CREDENTIALS_UPDATED, params)
                    .await;
                Ok(fresh)
            }
            Err(ApiError::Auth | ApiError::SessionExpired) => {
                drop(stored);
                log("warn", "session refresh refused", json!({}));
                self.mark_bad(account).await;
                Err(ApiError::Auth)
            }
            Err(e) => Err(e),
        }
    }

    // ---- devices -------------------------------------------------------------------

    async fn refresh_account(&self, account: &Arc<Account>) -> Result<Vec<Delta>, ApiError> {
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

    /// `devices.list`. Accounts whose list is older than 30 s are refetched. A failed
    /// refetch is returned when one account was asked for, and otherwise logged and
    /// answered from the cache.
    pub async fn list_devices(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<WireDevice>, RpcError> {
        for account in self.snapshot() {
            if account_id.is_some_and(|a| a != account.id) {
                continue;
            }
            if lock(&self.book).is_fresh(&account.id, FRESH_FOR) {
                continue;
            }
            if let Err(e) = self.refresh_account(&account).await {
                if account_id.is_some() {
                    return Err(rpc_err(&e));
                }
                log(
                    "warn",
                    "device refresh failed, using the cached list",
                    json!({"error": e.to_string()}),
                );
            }
        }
        Ok(lock(&self.book).list(account_id))
    }

    /// Looks a device up by its id. Loads the lists first when the book does not know it.
    pub async fn device(&self, device_id_str: &str) -> Result<WireDevice, RpcError> {
        let find = |devices: Vec<WireDevice>| devices.into_iter().find(|d| d.id == device_id_str);
        if let Some(d) = find(lock(&self.book).list(None)) {
            return Ok(d);
        }
        find(self.list_devices(None).await?)
            .ok_or_else(|| invalid_params(format!("unknown device {device_id_str}")))
    }

    /// Refetches every connected account and sends `devices.changed` for what differs.
    /// An account that cannot be reached is announced `TRANSIENT_DISCONNECT` once, and
    /// `CONNECTED` again when it answers.
    pub async fn poll_once(&self) {
        for account in self.snapshot() {
            if account.state() == Some(AccountStateKind::BadCredentials) {
                continue;
            }
            match self.refresh_account(&account).await {
                Ok(deltas) => {
                    self.emit_deltas(deltas).await;
                    if account.state() == Some(AccountStateKind::TransientDisconnect) {
                        self.set_state(&account, AccountStateKind::Connected, None, false)
                            .await;
                    }
                }
                Err(ApiError::Auth | ApiError::SessionExpired) => {}
                Err(e) => {
                    log(
                        "warn",
                        "device poll failed",
                        json!({"error": e.to_string()}),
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

    /// Calls [`Accounts::poll_once`] every two minutes, forever. The caller aborts it.
    pub async fn poll_forever(self: Arc<Self>) {
        loop {
            tokio::time::sleep(POLL_EVERY).await;
            self.poll_once().await;
        }
    }

    // ---- per-camera calls ----------------------------------------------------------

    fn account_for_serial(&self, serial: &str) -> Result<Arc<Account>, ApiError> {
        let owner = lock(&self.book).owner(serial);
        owner
            .and_then(|id| lock(&self.accounts).get(&id).cloned())
            .ok_or_else(|| ApiError::Offline("account not connected".into()))
    }

    /// A camera's presets.
    pub async fn presets(&self, serial: &str) -> Result<Vec<CloudPreset>, ApiError> {
        let account = self.account_for_serial(serial)?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            Box::pin(async move { api.presets(&s, &serial).await })
        })
        .await
    }

    /// A session that the cloud accepts right now for the account owning `serial`: the
    /// stored one is checked with a cheap device list call and refreshed once if it expired
    /// (so a respawned media helper never starts with a stale id).
    pub async fn session_for(&self, serial: &str) -> Result<Session, ApiError> {
        let account = self.account_for_serial(serial)?;
        self.with_session(&account, |api, s| {
            Box::pin(async move { api.devices(&s).await.map(|_| s) })
        })
        .await
    }

    /// Moves a camera to a preset.
    pub async fn goto_preset(&self, serial: &str, index: u32) -> Result<(), ApiError> {
        let account = self.account_for_serial(serial)?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| {
            let serial = serial.clone();
            Box::pin(async move { api.goto_preset(&s, &serial, index).await })
        })
        .await
    }
}

impl PtzSink for Accounts {
    fn send<'a>(
        &'a self,
        serial: &'a str,
        dir: PtzDirection,
        action: PtzAction,
        speed: u8,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let account = self.account_for_serial(serial)?;
            let serial = serial.to_string();
            self.with_session(&account, move |api, s| {
                let serial = serial.clone();
                Box::pin(async move { api.ptz(&s, &serial, dir, action, speed).await })
            })
            .await
        })
    }
}

/// The `complete` step for a finished sign-in.
fn complete(login_id: &str, account: &str, session: &Session) -> LoginStep {
    LoginStep::Complete {
        login_id: login_id.to_string(),
        account_id: account_id_for(account),
        display_name: Some(mask_account(account)),
        credentials: session.to_credentials(),
    }
}

/// The device id of a serial, for callers that only have the cloud view.
pub fn wire_id(serial: &str) -> String {
    device_id(serial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::fake::{FakeApi, FakeCall, FakeFixture};
    use tokio::sync::Mutex as AsyncMutex;

    #[derive(Default)]
    struct Recorder {
        sent: AsyncMutex<Vec<(&'static str, Value)>>,
    }

    impl Notify for Recorder {
        fn notify<'a>(&'a self, method: &'static str, params: Value) -> BoxFut<'a, ()> {
            Box::pin(async move { self.sent.lock().await.push((method, params)) })
        }
    }

    impl Recorder {
        async fn methods(&self) -> Vec<&'static str> {
            self.sent.lock().await.iter().map(|(m, _)| *m).collect()
        }
        async fn states(&self) -> Vec<String> {
            self.sent
                .lock()
                .await
                .iter()
                .filter(|(m, _)| *m == m::ACCOUNT_STATE)
                .map(|(_, p)| p["state"].as_str().unwrap().to_string())
                .collect()
        }
    }

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, LoginValue> {
        pairs
            .iter()
            .map(|(k, v)| {
                let value = if *k == "password" || *k == "smsCode" {
                    LoginValue::Secret(SecretValue {
                        secret: (*v).to_string(),
                    })
                } else {
                    LoginValue::Text((*v).to_string())
                };
                ((*k).to_string(), value)
            })
            .collect()
    }

    fn setup(fixture: FakeFixture) -> (Arc<Accounts>, Arc<FakeApi>, Arc<Recorder>) {
        let api = Arc::new(FakeApi::from_fixture(fixture));
        let rec = Arc::new(Recorder::default());
        (Accounts::new(api.clone(), rec.clone()), api, rec)
    }

    async fn sign_in(accounts: &Arc<Accounts>) -> BTreeMap<String, SecretValue> {
        let start = accounts.login_start();
        let id = start["loginId"].as_str().unwrap().to_string();
        let done = accounts
            .login_submit(
                &id,
                &values(&[("account", "fake-user"), ("password", "FAKE-PASSWORD")]),
            )
            .await
            .unwrap();
        assert_eq!(done["step"], "complete");
        serde_json::from_value(done["credentials"].clone()).unwrap()
    }

    #[tokio::test]
    async fn first_form_has_three_fields() {
        let (accounts, _, _) = setup(FakeFixture::standard());
        let step = accounts.login_start();
        assert_eq!(step["step"], "user_input");
        let names: Vec<&str> = step["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["account", "password", "region"]);
        assert_eq!(step["fields"][1]["kind"], "secret");
    }

    #[tokio::test]
    async fn unknown_login_id_is_invalid_params() {
        let (accounts, _, _) = setup(FakeFixture::standard());
        let err = accounts
            .login_submit("nope", &values(&[]))
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::INVALID_PARAMS);
    }

    #[tokio::test]
    async fn complete_carries_ids_and_credentials() {
        let (accounts, _, _) = setup(FakeFixture::standard());
        let start = accounts.login_start();
        let id = start["loginId"].as_str().unwrap();
        let done = accounts
            .login_submit(
                id,
                &values(&[("account", "fake-user"), ("password", "FAKE-PASSWORD")]),
            )
            .await
            .unwrap();
        assert_eq!(done["accountId"], "ezv-12b2ace6cd5e");
        assert_eq!(done["displayName"], "f***");
        assert!(done["credentials"]["sessionId"]["secret"].is_string());
        // The login is finished: submitting again fails.
        assert!(accounts.login_submit(id, &values(&[])).await.is_err());
    }

    #[tokio::test]
    async fn mfa_asks_for_the_code_and_sends_it() {
        let (accounts, api, _) = setup(FakeFixture::with_mfa());
        let start = accounts.login_start();
        let id = start["loginId"].as_str().unwrap().to_string();
        let step = accounts
            .login_submit(
                &id,
                &values(&[("account", "fake-user"), ("password", "FAKE-PASSWORD")]),
            )
            .await
            .unwrap();
        assert_eq!(step["step"], "user_input");
        assert_eq!(step["fields"][0]["name"], "smsCode");
        assert!(api.calls().contains(&FakeCall::SendMfaCode));

        let wrong = accounts
            .login_submit(&id, &values(&[("smsCode", "000000")]))
            .await
            .unwrap();
        assert_eq!(wrong["error"], "Mã xác minh không đúng");
        assert_eq!(wrong["fields"][0]["name"], "smsCode");

        let done = accounts
            .login_submit(&id, &values(&[("smsCode", "123456")]))
            .await
            .unwrap();
        assert_eq!(done["step"], "complete");
    }

    #[tokio::test]
    async fn wrong_password_shows_the_first_form_again() {
        let (accounts, _, _) = setup(FakeFixture::standard());
        let start = accounts.login_start();
        let id = start["loginId"].as_str().unwrap();
        let step = accounts
            .login_submit(
                id,
                &values(&[("account", "fake-user"), ("password", "nope")]),
            )
            .await
            .unwrap();
        assert_eq!(step["error"], "Sai tài khoản hoặc mật khẩu");
        assert_eq!(step["fields"][0]["name"], "account");
        // The same login id still works.
        let done = accounts
            .login_submit(
                id,
                &values(&[("account", "fake-user"), ("password", "FAKE-PASSWORD")]),
            )
            .await
            .unwrap();
        assert_eq!(done["step"], "complete");
    }

    #[tokio::test]
    async fn cancel_forgets_the_login() {
        let (accounts, _, _) = setup(FakeFixture::standard());
        let start = accounts.login_start();
        let id = start["loginId"].as_str().unwrap();
        accounts.login_cancel(id);
        assert!(accounts.login_submit(id, &values(&[])).await.is_err());
    }

    #[tokio::test]
    async fn connect_announces_connecting_then_connected_and_lists_devices() {
        let (accounts, _, rec) = setup(FakeFixture::standard());
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        assert_eq!(rec.states().await, ["CONNECTING", "CONNECTED"]);
        let devices = accounts.list_devices(None).await.unwrap();
        assert_eq!(devices.len(), 2);
        assert!(devices.iter().all(|d| d.id.starts_with("ezviz:")));
        assert!(devices.iter().all(|d| d.account_id == "ezv-12b2ace6cd5e"));
    }

    #[tokio::test]
    async fn unusable_credentials_are_bad_credentials() {
        let (accounts, _, rec) = setup(FakeFixture::standard());
        accounts.connect("ezv-x", &BTreeMap::new()).await;
        let sent = rec.sent.lock().await;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1["state"], "BAD_CREDENTIALS");
        assert_eq!(sent[0].1["blockAutoReconnect"], true);
    }

    #[tokio::test]
    async fn expired_session_is_refreshed_once_and_reported() {
        let (accounts, api, rec) = setup(FakeFixture::standard());
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        api.expire_session();
        // Force a refetch by asking for one account explicitly after the cache expires.
        accounts.poll_once().await;
        let refreshes = api
            .calls()
            .iter()
            .filter(|c| **c == FakeCall::Refresh)
            .count();
        assert_eq!(refreshes, 1);
        assert!(
            rec.methods()
                .await
                .contains(&m::ACCOUNT_CREDENTIALS_UPDATED)
        );
        let sent = rec.sent.lock().await;
        let update = sent
            .iter()
            .find(|(m, _)| *m == m::ACCOUNT_CREDENTIALS_UPDATED)
            .unwrap();
        assert_eq!(update.1["accountId"], "ezv-12b2ace6cd5e");
        assert!(update.1["credentials"]["sessionId"]["secret"].is_string());
    }

    #[tokio::test]
    async fn refused_refresh_blocks_auto_reconnect_once() {
        let (accounts, api, rec) = setup(FakeFixture::standard());
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        api.expire_session();
        api.reject_refresh();
        accounts.poll_once().await;
        accounts.poll_once().await;
        let bad: Vec<Value> = rec
            .sent
            .lock()
            .await
            .iter()
            .filter(|(m, p)| *m == m::ACCOUNT_STATE && p["state"] == "BAD_CREDENTIALS")
            .map(|(_, p)| p.clone())
            .collect();
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0]["blockAutoReconnect"], true);
        assert_eq!(
            bad[0]["message"],
            "Phiên đăng nhập hết hạn, hãy đăng nhập lại"
        );
        // Later calls fail fast with an auth error and make no more cloud calls.
        let before = api.calls().len();
        assert!(matches!(
            accounts.presets("FAKE0000001").await,
            Err(ApiError::Auth)
        ));
        assert_eq!(api.calls().len(), before);
    }

    #[tokio::test]
    async fn disconnect_removes_devices_and_announces_it() {
        let (accounts, _, rec) = setup(FakeFixture::standard());
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        accounts.disconnect("ezv-12b2ace6cd5e").await;
        assert!(accounts.list_devices(None).await.unwrap().is_empty());
        let sent = rec.sent.lock().await;
        let changed = sent
            .iter()
            .find(|(m, _)| *m == m::DEVICES_CHANGED)
            .expect("devices.changed");
        assert_eq!(changed.1["removed"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn logout_calls_the_cloud() {
        let (accounts, api, _) = setup(FakeFixture::standard());
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        accounts.logout("ezv-12b2ace6cd5e").await;
        assert!(api.calls().contains(&FakeCall::Logout));
        assert!(accounts.list_devices(None).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn presets_and_goto_use_the_owning_account() {
        let (accounts, _, _) = setup(FakeFixture::standard());
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        let presets = accounts.presets("FAKE0000001").await.unwrap();
        assert_eq!(presets.len(), 2);
        accounts.goto_preset("FAKE0000001", 1).await.unwrap();
        assert!(matches!(
            accounts.presets("UNKNOWN").await,
            Err(ApiError::Offline(_))
        ));
    }

    #[tokio::test]
    async fn device_lookup_loads_lists_on_demand() {
        let (accounts, _, _) = setup(FakeFixture::standard());
        let creds = sign_in(&accounts).await;
        drop(accounts.connect("ezv-12b2ace6cd5e", &creds));
        // The follow-up was not awaited, so nothing is cached yet.
        let d = accounts.device("ezviz:FAKE0000001").await.unwrap();
        assert_eq!(d.serial.as_deref(), Some("FAKE0000001"));
        assert_eq!(
            accounts.device("ezviz:NOPE").await.unwrap_err().code,
            codes::INVALID_PARAMS
        );
    }

    #[test]
    fn rpc_err_includes_vendor_code_in_data() {
        let err = rpc_err(&ApiError::Vendor {
            code: "1141".into(),
        });
        assert_eq!(err.code, codes::VENDOR);
        assert_eq!(err.data, Some(json!({"vendorCode": "1141"})));
        assert_eq!(rpc_err(&ApiError::Timeout).data, None);
    }

    struct CaptchaApi {
        login_1141: bool,
    }

    impl CloudApi for CaptchaApi {
        fn login<'a>(
            &'a self,
            _req: &'a LoginRequest,
        ) -> BoxFut<'a, Result<LoginOutcome, ApiError>> {
            let fail = self.login_1141;
            Box::pin(async move {
                if fail {
                    Err(ApiError::Vendor {
                        code: "1141".into(),
                    })
                } else {
                    Ok(LoginOutcome::MfaRequired)
                }
            })
        }

        fn send_mfa_code<'a>(&'a self, _req: &'a LoginRequest) -> BoxFut<'a, Result<(), ApiError>> {
            Box::pin(async move {
                Err(ApiError::Vendor {
                    code: "1141".into(),
                })
            })
        }

        fn refresh<'a>(&'a self, _s: &'a Session) -> BoxFut<'a, Result<Session, ApiError>> {
            Box::pin(async { Err(ApiError::NotSupported) })
        }

        fn logout<'a>(&'a self, _s: &'a Session) -> BoxFut<'a, Result<(), ApiError>> {
            Box::pin(async { Ok(()) })
        }

        fn devices<'a>(
            &'a self,
            _s: &'a Session,
        ) -> BoxFut<'a, Result<Vec<crate::api::CloudDevice>, ApiError>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn ptz<'a>(
            &'a self,
            _s: &'a Session,
            _serial: &'a str,
            _dir: PtzDirection,
            _action: PtzAction,
            _speed: u8,
        ) -> BoxFut<'a, Result<(), ApiError>> {
            Box::pin(async { Err(ApiError::NotSupported) })
        }

        fn presets<'a>(
            &'a self,
            _s: &'a Session,
            _serial: &'a str,
        ) -> BoxFut<'a, Result<Vec<CloudPreset>, ApiError>> {
            Box::pin(async { Err(ApiError::NotSupported) })
        }

        fn goto_preset<'a>(
            &'a self,
            _s: &'a Session,
            _serial: &'a str,
            _index: u32,
        ) -> BoxFut<'a, Result<(), ApiError>> {
            Box::pin(async { Err(ApiError::NotSupported) })
        }
    }

    #[tokio::test]
    async fn send_mfa_code_1141_keeps_form_with_captcha_guidance() {
        for login_1141 in [false, true] {
            let api = Arc::new(CaptchaApi { login_1141 });
            let rec = Arc::new(Recorder::default());
            let accounts = Accounts::new(api, rec);

            let start = accounts.login_start();
            let id = start["loginId"].as_str().unwrap().to_string();
            let step = accounts
                .login_submit(
                    &id,
                    &values(&[("account", "fake-user"), ("password", "FAKE-PASSWORD")]),
                )
                .await
                .unwrap();
            assert_eq!(step["step"], "user_input");
            assert_eq!(step["fields"][0]["name"], "account");
            assert_eq!(step["error"], ERR_CAPTCHA_REQUIRED);

            // Submitting again keeps working with the same login id (session stayed open).
            let again = accounts
                .login_submit(
                    &id,
                    &values(&[("account", "fake-user"), ("password", "FAKE-PASSWORD")]),
                )
                .await
                .unwrap();
            assert_eq!(again["error"], ERR_CAPTCHA_REQUIRED);
        }
    }
}
