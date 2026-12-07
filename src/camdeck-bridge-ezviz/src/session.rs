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
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camdeck_bridge::proto::methods::{
    self as m, AccountState, AccountStateKind, CredentialsUpdated, DevicesChanged, EventAlarm,
    FieldKind, LoginField, LoginImage, LoginStep, LoginValue, SecretValue, SnapshotGetResult,
    SubscriptionParams, WireAlarm, WireDevice,
};
pub use camdeck_bridge_sdk::Notify;
use camdeck_bridge_sdk::{RpcError, invalid_params, lock, wire};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::alarms::{
    AlarmBook, AlarmRecord, HISTORY_DAYS, MAX_HISTORY_PAGES, MAX_POLL_PAGES, MAX_RANGE_ALARMS,
    MAX_RANGE_DAYS, MAX_RANGE_PAGES, POLL_INITIAL, next_interval, to_wire,
};
use crate::api::{
    ApiError, BoxFut, CaptchaImage, CloudAlarm, CloudApi, CloudControls, CloudPreset, LoginOutcome,
    LoginRequest, PAGE_SIZE, PtzAction, PtzDirection, Session, account_id_for, mask_account,
};
use crate::devices::{Delta, DeviceBook, FRESH_FOR, POLL_EVERY};
use crate::errors::rpc_err;
use crate::ids::serial_of;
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
const ERR_WRONG_CAPTCHA: &str = "Mã trong ảnh không đúng, hãy nhập mã trong ảnh mới";
/// Shown when the cloud asks for an image challenge but its image cannot be loaded.
const ERR_CAPTCHA_UNAVAILABLE: &str = "EZVIZ yêu cầu nhập mã trong ảnh nhưng không tải được ảnh. Hãy đợi vài phút rồi bấm Gửi để thử lại.";
/// Name of the image challenge answer field.
const CAPTCHA_FIELD: &str = "imageCode";

/// One `login.start`, by the form the user sees next.
enum Login {
    Password,
    /// The password was accepted and a verification code was sent.
    Code(LoginRequest),
    /// The cloud wants an image challenge answered before `retry` runs again.
    Captcha {
        request: LoginRequest,
        retry: CaptchaFor,
    },
}

/// The call an image challenge answer is attached to.
#[derive(Clone, Copy)]
enum CaptchaFor {
    SendCode,
    Login,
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
    alarms: Mutex<AlarmBook>,
    /// Set by the first `events.subscribe` (ADR-0016: one subscription covers every
    /// device and kind); `event.alarm` notifications carry this id.
    subscription_id: Mutex<Option<String>>,
    /// The alarm poller's current interval: doubled on a failed poll, reset to
    /// [`POLL_INITIAL`] on success (recon §3).
    alarm_poll_interval: Mutex<std::time::Duration>,
    /// Wakes the alarm poller early: after `events.subscribe` (so the history arrives
    /// right away) and after an account connects.
    alarm_wake: tokio::sync::Notify,
}

/// The local calendar day `back` days before today as `YYYYMMDD`, the `date` the
/// message list takes (pyEzvizApi sends the local date). Falls back to UTC when the
/// local offset is unknown.
fn local_day(back: i64) -> String {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    day_string(now.date() - time::Duration::days(back))
}

fn day_string(day: time::Date) -> String {
    format!(
        "{:04}{:02}{:02}",
        day.year(),
        u8::from(day.month()),
        day.day()
    )
}

/// The local UTC offset, UTC when it is unknown (the same fallback as [`local_day`]).
fn local_offset() -> time::UtcOffset {
    time::OffsetDateTime::now_local().map_or(time::UtcOffset::UTC, |n| n.offset())
}

/// The local days `YYYYMMDD` that `[after, before)` touches, newest first, at most
/// [`MAX_RANGE_DAYS`]. Empty for an empty range.
fn range_days(
    after: time::OffsetDateTime,
    before: time::OffsetDateTime,
    offset: time::UtcOffset,
) -> Vec<String> {
    if before <= after {
        return Vec::new();
    }
    let first = after.to_offset(offset).date();
    // A range shorter than a second must still read the day it sits in.
    let mut day = (before - time::Duration::SECOND)
        .to_offset(offset)
        .date()
        .max(first);
    let mut out = Vec::new();
    while day >= first && out.len() < MAX_RANGE_DAYS {
        out.push(day_string(day));
        let Some(prev) = day.previous_day() else {
            break;
        };
        day = prev;
    }
    out
}

/// `events.list` with `after` and no `before`: the range is the 24 h after `after`. An
/// unparsable `after` is returned as is (the range read then answers an empty list).
pub fn default_before(after: &str) -> String {
    use time::format_description::well_known::Rfc3339;
    time::OffsetDateTime::parse(after, &Rfc3339)
        .ok()
        .and_then(|t| t.checked_add(time::Duration::DAY))
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_else(|| after.to_string())
}

fn field(name: &str, label: &str, kind: FieldKind) -> LoginField {
    LoginField {
        name: name.to_string(),
        label: label.to_string(),
        kind,
        image: None,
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

fn captcha_form(login_id: &str, image: &CaptchaImage, error: Option<&str>) -> LoginStep {
    LoginStep::UserInput {
        login_id: login_id.to_string(),
        fields: vec![LoginField {
            image: Some(LoginImage {
                mime: image.mime.to_string(),
                data: B64.encode(&image.bytes),
            }),
            ..field(CAPTCHA_FIELD, "Nhập mã trong ảnh", FieldKind::Captcha)
        }],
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
    wire(step)
}

/// The next form and the sign-in state to keep (`None` once it is complete).
type Next = Result<(LoginStep, Option<Login>), RpcError>;

fn again_password(login_id: &str, error: &str) -> Next {
    Ok((password_form(login_id, Some(error)), Some(Login::Password)))
}

fn again_code(login_id: &str, request: LoginRequest) -> Next {
    Ok((
        code_form(login_id, Some(ERR_WRONG_CODE)),
        Some(Login::Code(request)),
    ))
}

/// The request without its one-time answers.
fn without_answers(mut request: LoginRequest) -> LoginRequest {
    request.sms_code = None;
    request.image_code = None;
    request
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
            alarms: Mutex::new(AlarmBook::new()),
            subscription_id: Mutex::new(None),
            alarm_poll_interval: Mutex::new(POLL_INITIAL),
            alarm_wake: tokio::sync::Notify::new(),
        })
    }

    // ---- sign-in -------------------------------------------------------------------

    /// `login.start`: the first form.
    pub fn login_start(&self) -> Value {
        let id = Uuid::new_v4().to_string();
        lock(&self.logins).insert(id.clone(), Login::Password);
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
        let (step, keep) = match login {
            Login::Password => self.submit_password(login_id, values).await,
            Login::Code(request) => self.submit_code(login_id, values, request).await,
            Login::Captcha { request, retry } => {
                self.submit_captcha(login_id, values, request, retry).await
            }
        }?;
        if let Some(login) = keep {
            lock(&self.logins).insert(login_id.to_string(), login);
        }
        Ok(step_value(&step))
    }

    async fn submit_password(&self, login_id: &str, values: &BTreeMap<String, LoginValue>) -> Next {
        let account = text(values, "account").map(str::trim).unwrap_or_default();
        let password = text(values, "password").unwrap_or_default();
        if account.is_empty() || password.is_empty() {
            return again_password(login_id, ERR_MISSING_LOGIN);
        }
        let request = LoginRequest {
            account: account.to_string(),
            password: SecretString::from(password.to_string()),
            region: text(values, "region")
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .map(str::to_string),
            sms_code: None,
            image_code: None,
            feature_code: self.feature_code.clone(),
        };
        self.try_login(login_id, request, Login::Password).await
    }

    async fn submit_code(
        &self,
        login_id: &str,
        values: &BTreeMap<String, LoginValue>,
        mut request: LoginRequest,
    ) -> Next {
        let code = text(values, "smsCode").map(str::trim).unwrap_or_default();
        if code.is_empty() {
            return again_code(login_id, request);
        }
        let on_failure = Login::Code(request.clone());
        request.sms_code = Some(SecretString::from(code.to_string()));
        self.try_login(login_id, request, on_failure).await
    }

    /// An empty answer asks for a new image; any other answer retries the call the
    /// challenge interrupted.
    async fn submit_captcha(
        &self,
        login_id: &str,
        values: &BTreeMap<String, LoginValue>,
        mut request: LoginRequest,
        retry: CaptchaFor,
    ) -> Next {
        let answer = text(values, CAPTCHA_FIELD)
            .map(str::trim)
            .unwrap_or_default();
        if answer.is_empty() {
            return self.ask_captcha(login_id, request, retry, None).await;
        }
        let on_failure = Login::Captcha {
            request: request.clone(),
            retry,
        };
        request.image_code = Some(SecretString::from(answer.to_string()));
        match retry {
            CaptchaFor::SendCode => self.send_code(login_id, request, on_failure).await,
            CaptchaFor::Login => self.try_login(login_id, request, on_failure).await,
        }
    }

    /// Runs `login` with `request`. `on_failure` is kept when the cloud cannot be
    /// reached, so the user may retry the same form.
    async fn try_login(&self, login_id: &str, request: LoginRequest, on_failure: Login) -> Next {
        match self.api.login(&request).await {
            Ok(LoginOutcome::Session(session)) => {
                Ok((complete(login_id, &request.account, &session), None))
            }
            Ok(LoginOutcome::MfaRequired) if request.sms_code.is_none() => {
                self.send_code(login_id, without_answers(request), Login::Password)
                    .await
            }
            Ok(LoginOutcome::MfaRequired) | Err(ApiError::MfaWrong) => {
                again_code(login_id, without_answers(request))
            }
            Err(ApiError::Auth) => again_password(login_id, ERR_WRONG_LOGIN),
            Err(ApiError::CaptchaRequired) => {
                let error = request.image_code.is_some().then_some(ERR_WRONG_CAPTCHA);
                self.ask_captcha(login_id, request, CaptchaFor::Login, error)
                    .await
            }
            Err(e) => Err(self.keep_login_after(login_id, on_failure, e)),
        }
    }

    /// Asks the cloud to send the verification code, then shows the code form.
    async fn send_code(&self, login_id: &str, request: LoginRequest, on_failure: Login) -> Next {
        match self.api.send_mfa_code(&request).await {
            Ok(()) => Ok((
                code_form(login_id, None),
                Some(Login::Code(without_answers(request))),
            )),
            Err(ApiError::CaptchaRequired) => {
                let error = request.image_code.is_some().then_some(ERR_WRONG_CAPTCHA);
                self.ask_captcha(login_id, request, CaptchaFor::SendCode, error)
                    .await
            }
            Err(e) => {
                log(
                    "warn",
                    "verification code request failed",
                    json!({"error": e.to_string()}),
                );
                Err(self.keep_login_after(login_id, on_failure, e))
            }
        }
    }

    /// Fetches a new image challenge and shows it. Without an image the user goes back to
    /// the password form with an explanation.
    async fn ask_captcha(
        &self,
        login_id: &str,
        mut request: LoginRequest,
        retry: CaptchaFor,
        error: Option<&str>,
    ) -> Next {
        request.image_code = None;
        match self.api.captcha(&request).await {
            Ok(image) => {
                log(
                    "info",
                    "cloud asked for an image challenge",
                    json!({"mime": image.mime}),
                );
                Ok((
                    captcha_form(login_id, &image, error),
                    Some(Login::Captcha { request, retry }),
                ))
            }
            Err(e) => {
                log(
                    "warn",
                    "image challenge could not be fetched",
                    json!({"error": e.to_string()}),
                );
                again_password(login_id, ERR_CAPTCHA_UNAVAILABLE)
            }
        }
    }

    /// A cloud failure during sign-in (offline, rate limit, ...): the user may retry the
    /// same step, so the sign-in stays open.
    fn keep_login_after(&self, login_id: &str, login: Login, e: ApiError) -> RpcError {
        lock(&self.logins).insert(login_id.to_string(), login);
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
                    this.alarm_wake.notify_one();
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
        lock(&self.alarms).remove_account(account_id);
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
        let params = wire(state);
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

    /// Records whether a camera has an SD card (`None`: unknown) and tells the host when
    /// its capabilities change.
    pub async fn set_sd_card(&self, serial: &str, sd_card: Option<bool>) {
        let deltas = lock(&self.book).set_sd_card(serial, sd_card);
        self.emit_deltas(deltas).await;
    }

    async fn emit_deltas(&self, deltas: Vec<Delta>) {
        for d in deltas {
            let params = wire(DevicesChanged {
                account_id: Some(d.account_id),
                added: d.added,
                updated: d.updated,
                removed: d.removed,
            });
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
                let params = wire(update);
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

    /// Cached cloud controls for a camera serial from the latest device sync.
    pub fn cloud_controls(&self, serial: &str) -> Option<CloudControls> {
        lock(&self.book).controls_of(serial)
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

    // ---- events (bp §8, ADR-0016, recon `ezviz-alarms.md`) --------------------------

    /// `events.subscribe`. One subscription covers every device and kind the core asked
    /// for (v1 only ever asks for all of them, right after `account.connect`); the
    /// subscription id is reused across repeat calls so a reconnecting core gets back the
    /// same id.
    pub fn subscribe_events(&self) -> Value {
        let mut id = lock(&self.subscription_id);
        let sid = id.get_or_insert_with(|| Uuid::new_v4().to_string()).clone();
        drop(id);
        self.alarm_wake.notify_one();
        wire(SubscriptionParams {
            subscription_id: sid,
        })
    }

    /// `events.unsubscribe`. Never called by this bridge's own core driver in v1 (ADR-0016);
    /// present so a differently-behaved core is answered correctly rather than with
    /// `METHOD_NOT_FOUND`.
    pub fn unsubscribe_events(&self) {
        *lock(&self.subscription_id) = None;
    }

    /// `events.list`: a camera's cached alarms, newest first.
    pub fn list_alarms(
        &self,
        device_id_str: &str,
        limit: u32,
        before: Option<&str>,
    ) -> Vec<WireAlarm> {
        let Some(serial) = serial_of(device_id_str) else {
            return Vec::new();
        };
        lock(&self.alarms).list(serial, limit, before)
    }

    /// `events.list` with `after` (ADR-0037): the camera's alarms with
    /// `after <= at < before` read from the cloud's own list, newest first, at most
    /// `limit` (and [`MAX_RANGE_ALARMS`]). It reads the account's day lists through
    /// [`Accounts::with_session`], so the session refresh and the rate-limit mapping are the
    /// poller's; it adds no host. At most [`MAX_RANGE_PAGES`] pages are read in all, and it
    /// stops as soon as a page reaches back past `after`. It does not touch the alarm book:
    /// the poller must still see a new alarm as new and notify it.
    pub async fn list_alarms_range(
        &self,
        device_id_str: &str,
        after: &str,
        before: &str,
        limit: u32,
    ) -> Result<Vec<WireAlarm>, ApiError> {
        use time::format_description::well_known::Rfc3339;
        let (Ok(t0), Ok(t1)) = (
            time::OffsetDateTime::parse(after, &Rfc3339),
            time::OffsetDateTime::parse(before, &Rfc3339),
        ) else {
            return Ok(Vec::new());
        };
        let serial = serial_of(device_id_str).ok_or(ApiError::NotSupported)?;
        let account = self.account_for_serial(serial)?;
        let cap = (limit as usize).min(MAX_RANGE_ALARMS);
        if cap == 0 {
            return Ok(Vec::new());
        }
        let mut found: Vec<(time::OffsetDateTime, WireAlarm)> = Vec::new();
        // Dedupe inside the loop so a page the cloud repeats cannot fill the cap.
        let mut seen = std::collections::HashSet::new();
        let mut pages = 0;
        'days: for day in range_days(t0, t1, local_offset()) {
            let mut end_time: Option<String> = None;
            while pages < MAX_RANGE_PAGES {
                pages += 1;
                let page = self.alarm_page(&account, &day, end_time.clone()).await?;
                let more = page.len() >= PAGE_SIZE;
                let next = page.last().and_then(CloudAlarm::page_cursor);
                let oldest = page
                    .last()
                    .and_then(|a| time::OffsetDateTime::parse(&a.at, &Rfc3339).ok());
                for a in page.iter().filter(|a| a.serial == serial) {
                    let Some(at) = time::OffsetDateTime::parse(&a.at, &Rfc3339).ok() else {
                        continue;
                    };
                    if t0 <= at && at < t1 && seen.insert(a.id.clone()) {
                        found.push((at, to_wire(a)));
                    }
                }
                if found.len() >= cap {
                    break 'days;
                }
                // A cursor that is missing or does not move would re-read the same page.
                let stuck = next.is_none() || next == end_time;
                if !more || stuck || oldest.is_some_and(|o| o < t0) {
                    break;
                }
                end_time = next;
            }
        }
        found.sort_by_key(|a| std::cmp::Reverse(a.0));
        found.truncate(cap);
        Ok(found.into_iter().map(|(_, w)| w).collect())
    }

    /// `events.picture`: fetches the still for one alarm through the owning account's
    /// session. `NotSupported` when the alarm has no picture or is not known.
    pub async fn alarm_picture(
        &self,
        device_id_str: &str,
        alarm_id: &str,
        key: Option<SecretValue>,
    ) -> Result<Value, ApiError> {
        let serial = serial_of(device_id_str).ok_or(ApiError::NotSupported)?;
        let url = lock(&self.alarms)
            .picture_url(serial, alarm_id)
            .ok_or(ApiError::NotSupported)?;
        let account = self.account_for_serial(serial)?;
        let pic = self
            .with_session(&account, move |api, s| {
                let url = url.clone();
                let key = key.clone();
                Box::pin(async move { api.alarm_picture(&s, &url, key).await })
            })
            .await?;
        let result = SnapshotGetResult::Inline {
            mime: pic.mime.to_string(),
            data: B64.encode(&pic.bytes),
        };
        Ok(wire(result))
    }

    /// One alarm poll of every connected account (recon `ezviz-alarms.md` §1.2).
    ///
    /// The first poll after `events.subscribe` reads the last [`HISTORY_DAYS`] days,
    /// paged, and sends all of it, so the notification centre shows past alarms; the app
    /// dedupes by id and toasts only alarms newer than its start. Later polls read the
    /// newest page of today (and of the previous poll's day after midnight) and page back
    /// while a full page holds no alarm seen before. Only unseen alarms are sent.
    /// A failure is logged and otherwise ignored (recon §3: the next poll tries again).
    pub async fn poll_alarms_once(&self) {
        let mut all_ok = true;
        let subscribed = lock(&self.subscription_id).is_some();
        for account in self.snapshot() {
            if account.state() == Some(AccountStateKind::BadCredentials) {
                continue;
            }
            let today = local_day(0);
            let history = subscribed && !lock(&self.alarms).history_sent(&account.id);
            let result = if history {
                self.poll_history(&account).await
            } else {
                let mut days = vec![today.clone()];
                if let Some(last) = lock(&self.alarms).last_day(&account.id)
                    && last != today
                {
                    days.push(last.to_string());
                }
                self.poll_days(&account, days).await
            };
            match result {
                Ok(()) => {
                    let mut book = lock(&self.alarms);
                    book.set_last_day(&account.id, &today);
                    if history {
                        book.set_history_sent(&account.id);
                    }
                }
                Err(ApiError::Auth | ApiError::SessionExpired) => {}
                Err(e) => {
                    all_ok = false;
                    log("warn", "alarm poll failed", json!({"error": e.to_string()}));
                }
            }
        }
        let mut interval = lock(&self.alarm_poll_interval);
        *interval = next_interval(*interval, all_ok);
    }

    /// One `unifiedmsg/list` page of an account: `date` is the local day `YYYYMMDD`,
    /// `end_time` the id to page back from (`None` = newest).
    async fn alarm_page(
        &self,
        account: &Arc<Account>,
        date: &str,
        end_time: Option<String>,
    ) -> Result<Vec<CloudAlarm>, ApiError> {
        let date = date.to_string();
        self.with_session(account, move |api, s| {
            let date = date.clone();
            let end_time = end_time.clone();
            Box::pin(async move { api.alarms(&s, &date, end_time.as_deref()).await })
        })
        .await
    }

    /// The regular poll: the newest pages of each day, sending only unseen alarms.
    async fn poll_days(&self, account: &Arc<Account>, days: Vec<String>) -> Result<(), ApiError> {
        for day in days {
            let mut end_time = None;
            for _ in 0..MAX_POLL_PAGES {
                let page = self.alarm_page(account, &day, end_time).await?;
                let more = page.len() >= PAGE_SIZE && !lock(&self.alarms).knows_any(&page);
                end_time = page.last().and_then(CloudAlarm::page_cursor);
                let fresh = lock(&self.alarms).ingest(&account.id, page);
                self.emit_alarms(fresh).await;
                if !more || end_time.is_none() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// The history fetch: up to [`HISTORY_DAYS`] days, newest first, at most
    /// [`MAX_HISTORY_PAGES`] pages in all. Every alarm is sent once, known or not.
    async fn poll_history(&self, account: &Arc<Account>) -> Result<(), ApiError> {
        let mut pages = 0;
        let mut sent = std::collections::HashSet::new();
        for back in 0..HISTORY_DAYS {
            let day = local_day(back);
            let mut end_time = None;
            while pages < MAX_HISTORY_PAGES {
                pages += 1;
                let page = self.alarm_page(account, &day, end_time).await?;
                let more = page.len() >= PAGE_SIZE;
                end_time = page.last().and_then(CloudAlarm::page_cursor);
                let mut all = lock(&self.alarms).ingest_history(&account.id, page);
                all.retain(|r| sent.insert(r.wire.id.clone()));
                self.emit_alarms(all).await;
                if !more || end_time.is_none() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Sends `event.alarm` for every fresh alarm, oldest first, when there is an active
    /// subscription. With no subscription the alarms stay in the book for `events.list`.
    async fn emit_alarms(&self, fresh: Vec<AlarmRecord>) {
        let Some(sid) = lock(&self.subscription_id).clone() else {
            return;
        };
        for record in fresh {
            let note = EventAlarm {
                subscription_id: sid.clone(),
                alarm: record.wire,
            };
            let params = wire(note);
            self.notify.notify(m::EVENT_ALARM, params).await;
        }
    }

    /// Calls [`Accounts::poll_alarms_once`] forever, waiting its own backoff interval
    /// between polls (recon §3: 30 s to 5 min, doubling on failure) or until
    /// `events.subscribe` or a connect wakes it. The caller aborts it.
    pub async fn poll_alarms_forever(self: Arc<Self>) {
        loop {
            let wait = *lock(&self.alarm_poll_interval);
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = self.alarm_wake.notified() => {}
            }
            self.poll_alarms_once().await;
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

    /// Saves the camera's current position as a preset and returns its index.
    pub async fn set_preset(&self, serial: &str, name: Option<&str>) -> Result<u32, ApiError> {
        let name = name.map(str::to_string);
        self.on_camera(serial, move |api, s, serial| {
            let name = name.clone();
            Box::pin(async move { api.set_preset(&s, &serial, name.as_deref()).await })
        })
        .await
    }

    /// Renames a preset.
    pub async fn rename_preset(
        &self,
        serial: &str,
        index: u32,
        name: &str,
    ) -> Result<(), ApiError> {
        let name = name.to_string();
        self.on_camera(serial, move |api, s, serial| {
            let name = name.clone();
            Box::pin(async move { api.rename_preset(&s, &serial, index, &name).await })
        })
        .await
    }

    /// Removes a preset.
    pub async fn remove_preset(&self, serial: &str, index: u32) -> Result<(), ApiError> {
        self.on_camera(serial, move |api, s, serial| {
            Box::pin(async move { api.remove_preset(&s, &serial, index).await })
        })
        .await
    }

    /// Centres a camera on normalized frame coordinates `(x, y)` in `0.0..=1.0`.
    pub async fn ptz_point(&self, serial: &str, x: f64, y: f64) -> Result<(), ApiError> {
        self.on_camera(serial, move |api, s, serial| {
            Box::pin(async move { api.ptz_point(&s, &serial, x, y).await })
        })
        .await
    }

    /// Runs one cloud call for a camera with its owner's session (refreshed once if it
    /// expired). `op` gets the api, the session and the serial.
    pub async fn on_camera<T, F>(&self, serial: &str, op: F) -> Result<T, ApiError>
    where
        F: Fn(Arc<dyn CloudApi>, Session, String) -> BoxFut<'static, Result<T, ApiError>>,
    {
        let account = self.account_for_serial(serial)?;
        let serial = serial.to_string();
        self.with_session(&account, move |api, s| op(api, s, serial.clone()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::fake::{FakeApi, FakeCall, FakeFixture};
    use camdeck_bridge::proto::codes;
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
                let value = if *k == "password" || *k == "smsCode" || *k == CAPTCHA_FIELD {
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

    fn many_alarms(n: usize) -> FakeFixture {
        let mut fixture = FakeFixture::standard();
        fixture.alarm_page_size = Some(PAGE_SIZE);
        // Oldest first, as fixtures list them.
        fixture.alarms = (0..n)
            .map(|i| crate::api::fake::FakeAlarm {
                // Numeric, as the cloud parses the `endTime` cursor as a number.
                id: format!("{}", 1000 + i),
                serial: "FAKE0001".into(),
                raw_kind: "motion".into(),
                at: format!("2026-11-24T08:{i:02}:00Z"),
                has_picture: false,
            })
            .collect();
        fixture
    }

    fn alarm_calls(api: &FakeApi) -> Vec<(String, Option<String>)> {
        api.calls()
            .into_iter()
            .filter_map(|c| match c {
                FakeCall::Alarms { date, end_time } => Some((date, end_time)),
                _ => None,
            })
            .collect()
    }

    async fn alarm_ids(rec: &Recorder) -> Vec<String> {
        rec.sent
            .lock()
            .await
            .iter()
            .filter(|(m, _)| *m == m::EVENT_ALARM)
            .map(|(_, p)| p["alarm"]["id"].as_str().unwrap().to_string())
            .collect()
    }

    #[tokio::test]
    async fn first_poll_after_subscribe_sends_paged_history_once() {
        let (accounts, api, rec) = setup(many_alarms(35));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;

        // Before anyone subscribes, a poll stores alarms but sends nothing.
        accounts.poll_alarms_once().await;
        assert!(alarm_ids(&rec).await.is_empty());

        accounts.subscribe_events();
        let before = alarm_calls(&api).len();
        accounts.poll_alarms_once().await;
        let calls = alarm_calls(&api)[before..].to_vec();
        let today = local_day(0);
        // Today's newest page, then back from its last id.
        assert_eq!(calls[0], (today.clone(), None));
        assert_eq!(calls[1], (today, Some("1005".to_string())));
        assert!(calls.len() <= MAX_HISTORY_PAGES);
        let days: std::collections::HashSet<_> = calls.iter().map(|(d, _)| d).collect();
        assert!(days.len() > 1, "history reads earlier days too");
        assert!(days.iter().all(|d| d.len() == 8));

        // Every alarm once, including those stored before the subscription.
        let mut ids = alarm_ids(&rec).await;
        assert_eq!(ids.len(), 35);
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 35);

        // The next poll reads only today's newest page: all known, nothing sent.
        let before = alarm_calls(&api).len();
        accounts.poll_alarms_once().await;
        assert_eq!(alarm_calls(&api)[before..], [(local_day(0), None)]);
        assert_eq!(alarm_ids(&rec).await.len(), 35);
    }

    #[tokio::test]
    async fn regular_poll_pages_back_while_every_alarm_is_new() {
        let (accounts, api, rec) = setup(many_alarms(65));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        // A poll before subscribing: today's pages back to the oldest alarm.
        accounts.poll_alarms_once().await;
        let ends: Vec<Option<String>> = alarm_calls(&api).into_iter().map(|(_, e)| e).collect();
        assert_eq!(
            ends,
            [None, Some("1035".to_string()), Some("1005".to_string())]
        );
        assert!(alarm_ids(&rec).await.is_empty());
        assert_eq!(accounts.list_alarms("ezviz:FAKE0001", 100, None).len(), 65);
    }

    /// `many_alarms` for a camera the standard fixture knows, so the range query finds its account.
    fn range_alarms(n: usize) -> FakeFixture {
        let mut fixture = many_alarms(n);
        for a in &mut fixture.alarms {
            a.serial = "FAKE0000001".into();
        }
        fixture
    }

    const DAY_FROM: &str = "2026-11-24T00:00:00Z";
    const DAY_TO: &str = "2026-11-25T00:00:00Z";

    #[tokio::test]
    async fn range_reads_the_cloud_list_in_pages_and_filters_by_time() {
        let (accounts, api, _) = setup(range_alarms(35));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;

        // Nothing was polled: the answer comes from the cloud list, not the cache.
        let got = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, 100)
            .await
            .unwrap();
        assert_eq!(got.len(), 35);
        assert!(got.windows(2).all(|w| w[0].at >= w[1].at), "newest first");
        let calls = alarm_calls(&api);
        assert_eq!(calls[0].1, None, "the first page has no cursor");
        assert_eq!(
            calls[1].1.as_deref(),
            Some("1005"),
            "then back from its last id"
        );
        assert!(calls.iter().all(|(d, _)| d.len() == 8));

        // A narrower range keeps only what falls inside it: 08:10 ..= 08:19.
        let got = accounts
            .list_alarms_range(
                "ezviz:FAKE0000001",
                "2026-11-24T08:10:00Z",
                "2026-11-24T08:20:00Z",
                100,
            )
            .await
            .unwrap();
        assert_eq!(got.len(), 10);
        assert!(
            got.iter().all(|a| a.at.as_str() >= "2026-11-24T08:10:00Z"
                && a.at.as_str() < "2026-11-24T08:20:00Z")
        );
    }

    #[tokio::test]
    async fn range_is_capped_by_the_limit_and_by_the_page_budget() {
        let (accounts, api, _) = setup(range_alarms(55));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;

        let got = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, 20)
            .await
            .unwrap();
        assert_eq!(got.len(), 20, "the limit wins");
        assert_eq!(
            alarm_calls(&api).len(),
            1,
            "and stops reading once it is met"
        );

        let before = alarm_calls(&api).len();
        accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, u32::MAX)
            .await
            .unwrap();
        assert!(alarm_calls(&api).len() - before <= MAX_RANGE_PAGES);
    }

    /// `n` alarms ten seconds apart on 2026-11-24 for a camera the standard fixture knows.
    fn dense_alarms(n: usize, page_size: usize) -> FakeFixture {
        let mut fixture = range_alarms(0);
        fixture.alarm_page_size = Some(page_size);
        fixture.alarms = (0..n)
            .map(|i| {
                let s = i * 10;
                crate::api::fake::FakeAlarm {
                    id: format!("{}", 1000 + i),
                    serial: "FAKE0000001".into(),
                    raw_kind: "motion".into(),
                    at: format!(
                        "2026-11-24T{:02}:{:02}:{:02}Z",
                        s / 3600,
                        s % 3600 / 60,
                        s % 60
                    ),
                    has_picture: false,
                }
            })
            .collect();
        fixture
    }

    #[tokio::test]
    async fn a_busy_day_stops_at_exactly_twelve_pages() {
        let (accounts, api, _) = setup(dense_alarms(400, PAGE_SIZE));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        let got = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, u32::MAX)
            .await
            .unwrap();
        assert_eq!(alarm_calls(&api).len(), MAX_RANGE_PAGES, "the page budget");
        assert_eq!(got.len(), MAX_RANGE_PAGES * PAGE_SIZE, "360 newest alarms");
        assert!(got.windows(2).all(|w| w[0].at >= w[1].at));
    }

    #[tokio::test]
    async fn the_alarm_cap_is_five_hundred_even_when_pages_are_big() {
        let (accounts, _, _) = setup(dense_alarms(600, 100));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        let got = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, u32::MAX)
            .await
            .unwrap();
        assert_eq!(got.len(), MAX_RANGE_ALARMS);
    }

    #[tokio::test]
    async fn a_cursor_that_does_not_move_ends_the_read() {
        // Non-numeric ids make the cursor an epoch time the fake does not know, so it
        // serves the newest page again: the cloud "repeats" itself.
        let mut fixture = range_alarms(0);
        fixture.alarm_page_size = Some(PAGE_SIZE);
        fixture.alarms = (0..40)
            .map(|i| crate::api::fake::FakeAlarm {
                id: format!("m{i:02}"),
                serial: "FAKE0000001".into(),
                raw_kind: "motion".into(),
                at: format!("2026-11-24T08:{i:02}:00Z"),
                has_picture: false,
            })
            .collect();
        let (accounts, api, _) = setup(fixture);
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        let got = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, 100)
            .await
            .unwrap();
        // Two reads per local day (the repeat is spotted on the second), never all 12.
        let days = range_days(
            time::macros::datetime!(2026-11-24 00:00 UTC),
            time::macros::datetime!(2026-11-25 00:00 UTC),
            local_offset(),
        )
        .len();
        assert!(
            alarm_calls(&api).len() <= 2 * days,
            "a repeated page is not read again and again: {}",
            alarm_calls(&api).len()
        );
        assert_eq!(
            got.len(),
            PAGE_SIZE,
            "and the repeats are not counted twice"
        );
    }

    #[tokio::test]
    async fn a_zero_limit_asks_the_cloud_nothing() {
        let (accounts, api, _) = setup(range_alarms(5));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        let got = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, 0)
            .await
            .unwrap();
        assert!(got.is_empty());
        assert!(alarm_calls(&api).is_empty());
    }

    #[tokio::test]
    async fn a_throttled_range_read_reports_rate_limited() {
        let (accounts, api, _) = setup(dense_alarms(100, PAGE_SIZE));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        api.throttle_alarms_after(1);
        let err = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, 500)
            .await
            .unwrap_err();
        assert!(matches!(err, ApiError::RateLimited), "{err:?}");
        assert_eq!(rpc_err(&err).code, codes::RATE_LIMITED);
    }

    #[tokio::test]
    async fn an_expired_session_is_refreshed_for_a_range_read_and_a_refused_refresh_is_an_error() {
        let (accounts, api, _) = setup(range_alarms(5));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        api.expire_session();
        let got = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, 100)
            .await
            .unwrap();
        assert_eq!(got.len(), 5, "the poller's refresh path served it");
        assert_eq!(
            api.calls()
                .iter()
                .filter(|c| **c == FakeCall::Refresh)
                .count(),
            1
        );

        api.expire_session();
        api.reject_refresh();
        let err = accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, 100)
            .await
            .unwrap_err();
        assert!(matches!(err, ApiError::Auth), "{err:?}");
    }

    #[test]
    fn no_before_means_the_day_after() {
        assert_eq!(
            default_before("2026-11-24T08:02:00Z"),
            "2026-11-25T08:02:00Z"
        );
        assert_eq!(default_before("junk"), "junk");
    }

    #[tokio::test]
    async fn range_leaves_the_alarm_book_alone_so_the_poller_still_notifies() {
        let (accounts, _, rec) = setup(range_alarms(5));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        accounts
            .list_alarms_range("ezviz:FAKE0000001", DAY_FROM, DAY_TO, 100)
            .await
            .unwrap();
        assert!(
            accounts
                .list_alarms("ezviz:FAKE0000001", 100, None)
                .is_empty()
        );
        accounts.subscribe_events();
        accounts.poll_alarms_once().await;
        assert_eq!(alarm_ids(&rec).await.len(), 5);
    }

    #[tokio::test]
    async fn range_for_an_unknown_camera_or_bad_times_is_quiet() {
        let (accounts, api, _) = setup(range_alarms(3));
        let creds = sign_in(&accounts).await;
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        assert!(
            accounts
                .list_alarms_range("ezviz:FAKE0000001", "not a time", DAY_TO, 10)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            accounts
                .list_alarms_range("ezviz:FAKE0000001", DAY_TO, DAY_FROM, 10)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            alarm_calls(&api).is_empty(),
            "no cloud call for an empty range"
        );
        assert!(
            accounts
                .list_alarms_range("ezviz:NOPE", DAY_FROM, DAY_TO, 10)
                .await
                .is_err()
        );
    }

    #[test]
    fn range_days_covers_the_local_days_of_the_range() {
        use time::macros::{datetime, offset};
        let d = |s: &str| s.to_string();
        // UTC: one day.
        assert_eq!(
            range_days(
                datetime!(2026-11-24 00:00 UTC),
                datetime!(2026-11-25 00:00 UTC),
                offset!(UTC)
            ),
            [d("20261124")]
        );
        // UTC+7: a local day (17:00 UTC to 17:00 UTC) is one local date.
        assert_eq!(
            range_days(
                datetime!(2026-11-23 17:00 UTC),
                datetime!(2026-11-24 17:00 UTC),
                offset!(+7)
            ),
            [d("20261124")]
        );
        // A range that straddles local midnight: newest day first.
        assert_eq!(
            range_days(
                datetime!(2026-11-24 00:00 UTC),
                datetime!(2026-11-25 00:00 UTC),
                offset!(+7)
            ),
            [d("20261125"), d("20261124")]
        );
        // A sub-second range reads its own day and does not underflow.
        assert_eq!(
            range_days(
                datetime!(2026-11-24 10:00:00 UTC),
                datetime!(2026-11-24 10:00:00.5 UTC),
                offset!(UTC)
            ),
            [d("20261124")]
        );
        assert_eq!(
            range_days(
                datetime!(2026-11-24 00:00:00 UTC),
                datetime!(2026-11-24 00:00:00.2 UTC),
                offset!(UTC)
            ),
            [d("20261124")]
        );
        // Empty and over-long ranges.
        assert!(
            range_days(
                datetime!(2026-11-24 00:00 UTC),
                datetime!(2026-11-24 00:00 UTC),
                offset!(UTC)
            )
            .is_empty()
        );
        assert_eq!(
            range_days(
                datetime!(2026-01-01 00:00 UTC),
                datetime!(2026-11-25 00:00 UTC),
                offset!(UTC)
            )
            .len(),
            MAX_RANGE_DAYS
        );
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

    /// The answer the scripted image challenge accepts.
    const FAKE_ANSWER: &str = "7K4P";

    /// A cloud whose login wants an image challenge answered before it asks for a code.
    struct CaptchaApi {
        fetch_fails: bool,
        fetches: std::sync::atomic::AtomicUsize,
    }

    impl CaptchaApi {
        fn new(fetch_fails: bool) -> Arc<Self> {
            Arc::new(CaptchaApi {
                fetch_fails,
                fetches: Default::default(),
            })
        }

        fn fetches(&self) -> usize {
            self.fetches.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl CloudApi for CaptchaApi {
        fn login<'a>(
            &'a self,
            req: &'a LoginRequest,
        ) -> BoxFut<'a, Result<LoginOutcome, ApiError>> {
            Box::pin(async move {
                match &req.image_code {
                    Some(answer) if answer.expose_secret() == FAKE_ANSWER => {
                        Ok(LoginOutcome::MfaRequired)
                    }
                    _ => Err(ApiError::CaptchaRequired),
                }
            })
        }

        fn send_mfa_code<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<(), ApiError>> {
            let leaked = req.image_code.is_some();
            Box::pin(async move {
                assert!(!leaked, "the login answer is not reused for the code");
                Ok(())
            })
        }

        fn captcha<'a>(
            &'a self,
            req: &'a LoginRequest,
        ) -> BoxFut<'a, Result<CaptchaImage, ApiError>> {
            assert!(req.image_code.is_none());
            self.fetches
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let fails = self.fetch_fails;
            Box::pin(async move {
                if fails {
                    Err(ApiError::Timeout)
                } else {
                    Ok(CaptchaImage {
                        mime: "image/png",
                        bytes: crate::api::fake::FAKE_CAPTCHA_PNG.to_vec(),
                    })
                }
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

        fn alarms<'a>(
            &'a self,
            _s: &'a Session,
            _date: &'a str,
            _end_time: Option<&'a str>,
        ) -> BoxFut<'a, Result<Vec<crate::api::CloudAlarm>, ApiError>> {
            Box::pin(async { Err(ApiError::NotSupported) })
        }

        fn alarm_picture<'a>(
            &'a self,
            _s: &'a Session,
            _url: &'a str,
            _key: Option<SecretValue>,
        ) -> BoxFut<'a, Result<crate::api::AlarmPicture, ApiError>> {
            Box::pin(async { Err(ApiError::NotSupported) })
        }
    }

    async fn submit_password(accounts: &Arc<Accounts>) -> (String, Value) {
        let start = accounts.login_start();
        let id = start["loginId"].as_str().unwrap().to_string();
        let step = accounts
            .login_submit(
                &id,
                &values(&[("account", "fake-user"), ("password", "FAKE-PASSWORD")]),
            )
            .await
            .unwrap();
        (id, step)
    }

    fn assert_captcha_step(step: &Value, error: Option<&str>) {
        assert_eq!(step["step"], "user_input");
        let field = &step["fields"][0];
        assert_eq!(field["name"], CAPTCHA_FIELD);
        assert_eq!(field["kind"], "captcha");
        assert_eq!(field["image"]["mime"], "image/png");
        assert_eq!(
            field["image"]["data"],
            B64.encode(crate::api::fake::FAKE_CAPTCHA_PNG)
        );
        assert_eq!(step["error"].as_str(), error);
    }

    fn with_send_code_captcha() -> FakeFixture {
        FakeFixture {
            captcha: Some(FAKE_ANSWER.to_string()),
            ..FakeFixture::with_mfa()
        }
    }

    #[tokio::test]
    async fn send_code_captcha_is_shown_and_the_right_answer_sends_the_code() {
        let (accounts, api, _) = setup(with_send_code_captcha());
        let (id, step) = submit_password(&accounts).await;
        assert_captcha_step(&step, None);
        assert!(api.calls().contains(&FakeCall::Captcha));

        let code_form = accounts
            .login_submit(&id, &values(&[(CAPTCHA_FIELD, "7k4p")]))
            .await
            .unwrap();
        assert_eq!(code_form["fields"][0]["name"], "smsCode");
        assert_eq!(code_form["error"], Value::Null);

        let done = accounts
            .login_submit(&id, &values(&[("smsCode", "123456")]))
            .await
            .unwrap();
        assert_eq!(done["step"], "complete");
    }

    #[tokio::test]
    async fn wrong_send_code_answer_shows_a_new_image_with_an_error() {
        let (accounts, api, _) = setup(with_send_code_captcha());
        let (id, _) = submit_password(&accounts).await;
        let again = accounts
            .login_submit(&id, &values(&[(CAPTCHA_FIELD, "WRONG")]))
            .await
            .unwrap();
        assert_captcha_step(&again, Some(ERR_WRONG_CAPTCHA));
        let fetches = api
            .calls()
            .iter()
            .filter(|c| **c == FakeCall::Captcha)
            .count();
        assert_eq!(fetches, 2);
    }

    #[tokio::test]
    async fn empty_answer_fetches_a_new_image() {
        let api = CaptchaApi::new(false);
        let accounts = Accounts::new(api.clone(), Arc::new(Recorder::default()));
        let (id, step) = submit_password(&accounts).await;
        assert_captcha_step(&step, None);
        let refreshed = accounts
            .login_submit(&id, &values(&[(CAPTCHA_FIELD, " ")]))
            .await
            .unwrap();
        assert_captcha_step(&refreshed, None);
        assert_eq!(api.fetches(), 2);
    }

    #[tokio::test]
    async fn login_captcha_answer_retries_the_login() {
        let api = CaptchaApi::new(false);
        let accounts = Accounts::new(api.clone(), Arc::new(Recorder::default()));
        let (id, _) = submit_password(&accounts).await;

        let wrong = accounts
            .login_submit(&id, &values(&[(CAPTCHA_FIELD, "NOPE")]))
            .await
            .unwrap();
        assert_captcha_step(&wrong, Some(ERR_WRONG_CAPTCHA));

        let code_form = accounts
            .login_submit(&id, &values(&[(CAPTCHA_FIELD, FAKE_ANSWER)]))
            .await
            .unwrap();
        assert_eq!(code_form["fields"][0]["name"], "smsCode");
    }

    #[tokio::test]
    async fn captcha_fetch_failure_falls_back_to_the_password_form() {
        let accounts = Accounts::new(CaptchaApi::new(true), Arc::new(Recorder::default()));
        let (id, step) = submit_password(&accounts).await;
        assert_eq!(step["fields"][0]["name"], "account");
        assert_eq!(step["error"], ERR_CAPTCHA_UNAVAILABLE);
        // The sign-in stays open for another try.
        let again = accounts
            .login_submit(
                &id,
                &values(&[("account", "fake-user"), ("password", "FAKE-PASSWORD")]),
            )
            .await
            .unwrap();
        assert_eq!(again["error"], ERR_CAPTCHA_UNAVAILABLE);
    }
}
