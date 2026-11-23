# EZVIZ account bridge (step 1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship `camdeck-bridge-ezviz`, an out-of-process camdeck-bridge/1 bridge that signs in to an EZVIZ account (with MFA), keeps the session alive, lists cameras and drives cloud PTZ, plus the app changes that put cloud cameras in the grid and merge them with LAN cameras by serial.

**Architecture:** A new binary crate speaks camdeck-bridge/1 over stdio. All cloud traffic goes through one `CloudApi` trait with two implementations: `HttpApi` (reqwest + rustls/ring, the only TLS in the workspace) and `FakeApi` (used by `--fake`, so conformance exercises the real rpc/session/ptz code). The app gains a `serial` on `DeviceInfo`, a cloud-device list in the Bridges screen, and a PTZ fallback that routes a LAN tile's PTZ to the matching cloud device.

**Tech Stack:** Rust 2024 workspace, tokio, reqwest 0.13 (`rustls-no-provider` + `rustls` 0.23 with `ring`), serde_json, secrecy, md-5, wiremock 0.6 (tests), egui (app).

**Spec:** `docs/superpowers/specs/2026-11-24-ezviz-account-design.md` (step 1: §3 goals 1–6, §7, §8). Wire protocol: `docs/bridge-protocol.md`.

## Global Constraints

- Never log in to a real EZVIZ account; never call the real EZVIZ cloud with credentials. Every test uses `FakeApi` or a wiremock server with fake data. Never move a real camera.
- No secret in logs, errors, panics, fixtures or git: password, `sessionId`, `refreshSessionId`, MFA/SMS code, verification code. Secrets live in `secrecy::SecretString` inside the bridge and cross the wire only as `{"secret": ...}`.
- TLS (rustls + ring) only in `camdeck-bridge-ezviz`. `camdeck-app`'s normal dependency tree must stay TLS-free (`check-deps` enforces).
- The bridge depends on `camdeck-bridge` with `default-features = false` (wire types only); `host` only as a dev-dependency.
- camdeck-bridge/1 unchanged on the wire: step 1 needs no new method or field (no schema regeneration). Bridge exits within 3 s of stdin EOF.
- PTZ safety: the bridge sends a cloud STOP when `timeoutMs` (default 1000) passes without a new `ptz.move`, on `ptz.stop`, on `shutdown` and on stdin EOF.
- All UI text Vietnamese.
- Subagents do not run `cargo build/test/check/clippy` (one cargo at a time; the integrator runs them). They may run `rustfmt --edition 2024 <own files>`.
- Credit pyezvizapi (Apache-2.0) in `THIRD_PARTY_NOTICES.md` for the ported endpoint knowledge.

## Review Focus

1. Core re-sends `ptz.move` every 500 ms: the bridge must not issue a new cloud START per re-send (same direction and speed only re-arms the timer), or the cloud rate-limits PTZ. Test `repeated_move_same_direction_sends_one_start` (Task 1).
2. Direction change mid-move (left → up): STOP the old direction before START of the new one. Test `direction_change_stops_old_direction_first` (Task 1).
3. Session expires during a PTZ press or `devices.list`: refresh once, emit `account.credentialsUpdated`, retry; refresh rejected → `account.state BAD_CREDENTIALS` with `blockAutoReconnect: true`, call fails with AUTH. Tests `expired_session_refreshes_and_emits_credentials_updated`, `refresh_rejected_marks_bad_credentials` (Task 1).
4. Wrong MFA code: the login stays open and returns the code form again with a Vietnamese error, not a dead login. Test `wrong_mfa_code_reprompts` (Task 1), `login_wrong_sms_code_maps_to_mfa_wrong` (Task 2).
5. A cloud camera whose serial matches a LAN camera already in the grid must not produce a second tile, and serial matching ignores case and surrounding whitespace. Tests `match_cloud_by_serial_ignores_case_and_space`, `cloud_device_matching_lan_is_not_addable` (Task 3).

---

## File Structure

```
src/camdeck-bridge-ezviz/
  Cargo.toml
  bridge.toml                 manifest shipped next to the exe (bp §2.1)
  fixtures/fake.json          conformance + --fake fixture (fake data only)
  src/main.rs                 args, logger, runtime, serve(), exit on EOF
  src/lib.rs                  module list
  src/log.rs                  stderr JSON log lines {"ts","level","msg","fields"}
  src/api/mod.rs              CloudApi trait, Session, LoginRequest, CloudDevice, ApiError
  src/api/fake.rs             FakeApi (deterministic, fixture driven)
  src/api/http.rs             HttpApi (reqwest + rustls/ring)
  src/api/wire.rs             serde shapes of the EZVIZ JSON responses
  src/api/region.rs           region → API host, redirect handling
  src/session.rs              login flows (incl. MFA), accounts, refresh, state notifications
  src/devices.rs              CloudDevice → WireDevice, caching, devices.changed diff
  src/ptz.rs                  PtzController: direction/speed mapping, safety timer, stop-all
  src/rpc.rs                  camdeck-bridge/1 dispatch loop
  tests/rpc_flow.rs           in-process rpc tests over duplex pipes with FakeApi
  tests/ptz_safety.rs         timeout stop, stop on EOF/shutdown
  tests/redaction.rs          *_does_not_leak_secret
  tests/http_api.rs           HttpApi against wiremock
  tests/manifest.rs           bridge.toml is found by discover()
  tests/conformance.rs        runs camdeck-bridge-conformance against the built exe
```

App/core side (Task 3): `src/camdeck-core/src/caps.rs`, `src/camdeck-lan/src/device.rs`, `src/camdeck-bridge/src/host/provider.rs`, `src/camdeck-app/src/{wiring.rs,state.rs,i18n.rs,ui/bridges.rs,ui/grid.rs,ui/ptz.rs}` (+ any test file under `tests/` it needs).
Infra/docs (Task 4): `Cargo.toml` (workspace member + deps), `deny.toml`, `scripts/{check.ps1,check-deps.ps1,package.ps1}`, `docs/adr/0012-*.md`, `docs/adr/0011-*.md`, `docs/{architecture.md,bridge-protocol.md}`, `README.md`, `AGENTS.md`, `THIRD_PARTY_NOTICES.md`.
Recon (Task 2): `docs/recon/ezviz-protocols.md`.

Tasks 1–4 have disjoint files and run in parallel; they meet only at the interfaces below. Task 5 is integration by the controller.

---

### Task 1: Bridge crate core (rpc, session, devices, ptz, FakeApi)

**Files:**
- Create: `src/camdeck-bridge-ezviz/Cargo.toml`, `bridge.toml`, `fixtures/fake.json`, `src/{main.rs,lib.rs,log.rs,session.rs,devices.rs,ptz.rs,rpc.rs}`, `src/api/{mod.rs,fake.rs}`
- Test: `src/camdeck-bridge-ezviz/tests/{rpc_flow.rs,ptz_safety.rs,redaction.rs,manifest.rs,conformance.rs}` + unit tests in each module

**Interfaces:**
- Consumes: `camdeck_bridge::proto::{framing::{read_frame, write_frame}, message::{Message, parse, to_vec, RpcError}, methods::*, codes}`. Model the loop on `src/camdeck-bridge-testkit/src/fake/mod.rs` (spawned request tasks, one out-lock for reply + follow-up notifications, generation-counted PTZ timer, version negotiation in `initialize`).
- Consumes from Task 2: `ezviz::api::http::{HttpApi, install_crypto_provider}` — `HttpApi::new() -> Result<HttpApi, ApiError>`, `install_crypto_provider()` (idempotent). Used only in `main.rs` real mode.
- Produces (`src/api/mod.rs`, used by Task 2):

```rust
pub type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// A signed-in EZVIZ session. Debug prints no secret.
#[derive(Clone)]
pub struct Session {
    pub session_id: SecretString,
    pub refresh_session_id: SecretString,
    /// API host for this account, e.g. "apiieu.ezvizlife.com" (no scheme).
    pub api_domain: String,
    /// Per-install client id sent as featureCode; persisted so refresh works after restart.
    pub feature_code: String,
}
impl Session {
    /// Keys: "sessionId", "refreshSessionId", "apiDomain", "featureCode" (all SecretValue).
    pub fn to_credentials(&self) -> BTreeMap<String, SecretValue>;
    /// ApiError::Auth when a key is missing.
    pub fn from_credentials(c: &BTreeMap<String, SecretValue>) -> Result<Session, ApiError>;
}

pub struct LoginRequest {
    pub account: String,               // email or phone
    pub password: SecretString,
    pub region: Option<String>,        // None/empty = default host + follow redirect
    pub sms_code: Option<SecretString>,
    pub feature_code: String,
}
pub enum LoginOutcome { Session(Session), MfaRequired }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudDevice {
    pub serial: String, pub name: String, pub model: Option<String>,
    pub firmware: Option<String>, pub online: bool,
    pub ptz: bool, pub presets: bool, pub local_ip: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum PtzDirection { Up, Down, Left, Right }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum PtzAction { Start, Stop }
#[derive(Clone, Debug, PartialEq, Eq)] pub struct CloudPreset { pub index: u32, pub name: String }

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("account or password rejected")] Auth,
    #[error("verification code required")] MfaRequired,
    #[error("verification code rejected")] MfaWrong,
    #[error("session expired")] SessionExpired,
    #[error("cloud unreachable: {0}")] Offline(String),   // never contains a URL query or body
    #[error("cloud timed out")] Timeout,
    #[error("rate limited by cloud")] RateLimited,
    #[error("camera offline")] DeviceOffline,
    #[error("not supported by this camera")] NotSupported,
    #[error("cloud error {code}")] Vendor { code: String },
    #[error("unexpected cloud response: {0}")] Protocol(String),
}
impl ApiError { pub fn rpc_code(&self) -> i32; } // Auth/MfaWrong/MfaRequired/SessionExpired→AUTH,
// Offline/DeviceOffline→OFFLINE, Timeout→TIMEOUT, RateLimited→RATE_LIMITED,
// NotSupported→NOT_SUPPORTED, Vendor/Protocol→VENDOR

pub trait CloudApi: Send + Sync + 'static {
    fn login<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<LoginOutcome, ApiError>>;
    /// Ask the cloud to send the MFA code after login returned MfaRequired.
    fn send_mfa_code<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<(), ApiError>>;
    fn refresh<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Session, ApiError>>;
    fn logout<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<(), ApiError>>;
    fn devices<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Vec<CloudDevice>, ApiError>>;
    fn ptz<'a>(&'a self, s: &'a Session, serial: &'a str, dir: PtzDirection,
               action: PtzAction, speed: u8) -> BoxFut<'a, Result<(), ApiError>>;
    fn presets<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<Vec<CloudPreset>, ApiError>>;
    fn goto_preset<'a>(&'a self, s: &'a Session, serial: &'a str, index: u32) -> BoxFut<'a, Result<(), ApiError>>;
}
pub const PTZ_SPEED_MIN: u8 = 1;
pub const PTZ_SPEED_MAX: u8 = 7; // Task 2 corrects from recon if pyezvizapi says otherwise
```

- Produces (lib): `ezviz::rpc::serve<R, W>(reader: R, writer: W, api: Arc<dyn CloudApi>, opts: ServeOpts) -> impl Future<Output = ()>` returning on EOF after stopping all PTZ; `ServeOpts { fake: bool, data_dir: Option<PathBuf> }`. `ezviz::api::fake::FakeApi::from_fixture(f: FakeFixture)`; `FakeFixture` (serde, camelCase) `{ accountId, fields: {account, password, region}, mfa: bool = false, smsCode: Option<String>, devices: Option<Vec<FakeDevice>> }`; `FakeApi::calls() -> Vec<FakeCall>` records every `ptz`/`refresh`/`login` call for tests; `FakeApi::expire_session()` makes the next authorised call return `SessionExpired`; `FakeApi::reject_refresh()`.
- Produces (ids): device id `ezviz:<SERIAL>`; account id `account_id_for(account: &str) -> String` = `"ezv-"` + first 12 hex chars of MD5 of the trimmed, lowercased account. Display name: masked account (`t***@example.com`, `09****78`).

Behaviour pinned by the spec and this plan:
- `initialize` capabilities: `account {loginFlows: ["user_input"], multiAccount: true}`, `devices {list: true, changeNotifications: true}`, `ptz {continuous: true, presets: true}`, `snapshot: false`, no `live`.
- Login step 1 (`login.start {"flow":"user_input"}`): fields `account` text "Email hoặc số điện thoại", `password` secret "Mật khẩu", `region` text "Khu vực (để trống nếu không rõ)". On `MfaRequired`: call `send_mfa_code`, return `user_input` with one field `smsCode` secret "Mã xác minh (SMS/email)". On `MfaWrong`: same form with error "Mã xác minh không đúng". On `Auth`: step-1 form again with error "Sai tài khoản hoặc mật khẩu". Success → `complete {accountId, displayName, credentials: Session::to_credentials()}`. The pending password lives in the login map only until complete/cancel.
- `account.connect`: `Session::from_credentials`, send `account.state CONNECTING`, fetch devices (proves the session; refresh path applies), then `CONNECTED`. Auth failure → `BAD_CREDENTIALS` with `blockAutoReconnect: true`, message "Phiên đăng nhập hết hạn, hãy đăng nhập lại". Offline → `TRANSIENT_DISCONNECT`.
- Any authorised call goes through `Accounts::call(account_id, |session| ...)`: on `SessionExpired` → `api.refresh` once → store new session → notify `account.credentialsUpdated {accountId, credentials}` → retry once. Refresh error `Auth`/`SessionExpired` → BAD_CREDENTIALS + AUTH error.
- Devices: refreshed on `devices.list` (cache ≤ 30 s) and polled every 120 s per connected account; differences go out as `devices.changed {accountId, added, updated, removed}`. A serial seen under two accounts is reported once (first connected account). `WireDevice.serial = Some(serial)`, `manufacturer = Some("EZVIZ")`, caps `ptz: Some({continuous: true, presets: d.presets})` only when `d.ptz`.
- PTZ mapping (`ptz.rs`): dominant axis wins (`|pan| >= |tilt|` → Left (pan<0)/Right; else Up (tilt>0)/Down); all of pan, tilt = 0 (zoom ignored) → stop. `speed = PTZ_SPEED_MIN + round(|v| * (PTZ_SPEED_MAX - PTZ_SPEED_MIN))` with `v` the dominant value clamped to [-1,1]. Same (direction, speed) as the running move → only re-arm the timer. Different → STOP old, START new. Timer `timeoutMs` clamped to 100..=10000. In fake mode emit `$/fake.ptzState {deviceId, moving, at}` on every START/STOP transition. `ptz.move` on a device without PTZ → NOT_SUPPORTED; `snapshot.get` → NOT_SUPPORTED; `stream.open` → NOT_SUPPORTED.
- EOF / `shutdown`: `PtzController::stop_all()` with a 2 s overall deadline, then return; `main` calls `std::process::exit(0)`.
- Logging (`log.rs`): one JSON line per event on stderr; never formats `Session`, `LoginRequest` or `SecretValue` contents; account appears only as account id.
- `main.rs` args: `--stdio` (required), `--fake`, `--fixture <path>` (fake requires it), `--data-dir <path>` ignored. Real mode: `install_crypto_provider()` then `HttpApi::new()`.
- `bridge.toml`: `id = "ezviz"`, `name = "EZVIZ"`, `version` = crate version, `exec = "camdeck-bridge-ezviz.exe"`, `brands = ["EZVIZ"]`, `[protocol] min/max` in the format the existing manifest tests use.
- `fixtures/fake.json`: `{"accountId": account_id_for("fake-user"), "fields": {"account": "fake-user", "password": "FAKE-PASSWORD", "region": ""}}` (literal computed value). Default fake devices: `FAKE0000001` "Phòng khách" (ptz + presets 1 "Cửa", 2 "Sân"), `FAKE0000002` "Cổng" (no ptz), both online. Fake session values are `fake-session-<n>` / `fake-refresh-<n>`.

- [ ] **Step 1: Write failing tests** (names and assertions):
  - `rpc_flow.rs`: `login_without_mfa_completes` (complete.accountId == account_id_for("fake-user"), credentials keys exactly the four), `login_with_mfa_asks_for_code_then_completes` (fixture `mfa: true, smsCode: "123456"`; second step has field `smsCode` of kind secret; FakeApi recorded `send_mfa_code`), `wrong_mfa_code_reprompts` (error == "Mã xác minh không đúng", same login id still usable), `wrong_password_reprompts_step_one`, `connect_lists_devices` (`ezviz:FAKE0000001` has ptz caps, `ezviz:FAKE0000002` none), `expired_session_refreshes_and_emits_credentials_updated`, `refresh_rejected_marks_bad_credentials` (state BAD_CREDENTIALS, blockAutoReconnect true, call error code AUTH), `presets_list_and_goto`, `snapshot_and_stream_not_supported`.
  - `ptz_safety.rs`: `move_then_timeout_sends_stop` (timeoutMs 300 → FakeApi calls `[Start(Right), Stop(Right)]` within 600 ms), `repeated_move_same_direction_sends_one_start`, `direction_change_stops_old_direction_first`, `stop_on_eof` (drop writer while moving → Stop recorded and `serve` returns < 3 s), `stop_on_shutdown`, `speed_mapping` (unit: 0.01→1, 0.5→4, 1.0→7, -1.0 pan → Left).
  - `redaction.rs`: `login_flow_does_not_leak_secret` (password `SENTINEL-PW-…`, sms code, issued session ids absent from captured stderr log buffer and from every frame except inside `{"secret":…}`), `session_debug_does_not_leak_secret`, `api_error_display_does_not_leak_secret`.
  - `manifest.rs`: `bridge_manifest_is_discovered` (copy `bridge.toml` + a dummy `camdeck-bridge-ezviz.exe` into `<tmp>/bridges/ezviz/`; `discover(root, &|_| true)` returns id "ezviz").
  - `conformance.rs`: `passes_conformance` runs `camdeck-bridge-conformance --bridge <CARGO_BIN_EXE_camdeck-bridge-ezviz> --fixture fixtures/fake.json`, exit 0; skipped with a message when the conformance exe is not built (locate it next to the test exe's target dir).
- [ ] **Step 2: Implement the modules to those tests** (integrator compiles and runs).
- [ ] **Step 3: Controller runs** `cargo nextest run -p camdeck-bridge-ezviz` → all pass, then the conformance runner → "all checks passed".
- [ ] **Step 4: Commit** `feat(ezviz): bridge crate with session, devices, cloud PTZ and fake API`.

### Task 2: HttpApi and protocol recon

**Files:**
- Create: `src/camdeck-bridge-ezviz/src/api/{http.rs,wire.rs,region.rs}`, `src/camdeck-bridge-ezviz/tests/http_api.rs`
- Modify: `docs/recon/ezviz-protocols.md` (new section "Cloud API used by camdeck-bridge-ezviz")

**Interfaces:**
- Consumes: Task 1's `api/mod.rs` types exactly as above (do not edit `mod.rs`; report needed changes, e.g. the speed range, to the controller).
- Produces: `pub fn install_crypto_provider()` (installs `rustls::crypto::ring::default_provider()`, ignores "already installed"); `HttpApi::new() -> Result<HttpApi, ApiError>` (production hosts); `HttpApi::with_base_url(base: &str) -> Result<HttpApi, ApiError>` (all requests, including the post-login api domain, go to `base`; for wiremock); `impl CloudApi for HttpApi`. Client: 10 s request timeout, 5 s connect timeout, user agent "camdeck-bridge-ezviz/<ver>", no cookies, no redirect following for POSTs.

- [ ] **Step 1: Record the endpoints** in the recon doc from the pyezvizapi report the controller gives you: login (password hashing, form fields, MFA code values and the send-code endpoint), region hosts and redirect code, refresh, logout, device list (paging; where serial, name, model, firmware, online, PTZ support, presets support, local IP live), PTZ start/stop (command names, speed range), presets list/goto, error codes → `ApiError`. Credit pyezvizapi (Apache-2.0) with repo URL and the commit/tag read. Note the owner decision of 2026-11-23 (design §2, option B).
- [ ] **Step 2: Write failing wiremock tests**: `login_success_returns_session` (password sent MD5-hashed, never plain — assert on the received body), `login_mfa_required`, `login_wrong_sms_code_maps_to_mfa_wrong`, `login_wrong_password_maps_to_auth`, `login_follows_region_redirect`, `send_mfa_code_posts_account`, `refresh_returns_new_session`, `expired_session_maps_to_session_expired`, `devices_parse_serial_ptz_and_local_ip` (fake JSON shaped like the real response, fake serials), `devices_follow_paging`, `ptz_start_and_stop_send_direction_and_speed`, `presets_list_and_goto`, `rate_limit_maps_to_rate_limited`, `server_timeout_maps_to_timeout`, `errors_do_not_leak_secret` (format every error from a run with sentinel password/session; no sentinel).
- [ ] **Step 3: Implement** `http.rs` (requests + error mapping), `wire.rs` (serde response shapes, `#[serde(default)]` everywhere tolerant of missing fields), `region.rs` (`fn host_for(region: Option<&str>) -> &'static str`, unknown → default host).
- [ ] **Step 4: Controller runs** `cargo nextest run -p camdeck-bridge-ezviz -E 'binary(http_api)'` → pass.
- [ ] **Step 5: Commit** `feat(ezviz): HTTP client for the EZVIZ cloud API` + `docs(recon): EZVIZ cloud endpoints used by the bridge`.

### Task 3: App integration — serial, cloud cameras in the grid, LAN merge with cloud PTZ fallback

**Files:**
- Modify: `src/camdeck-core/src/caps.rs` (`DeviceInfo`), `src/camdeck-lan/src/device.rs`, `src/camdeck-bridge/src/host/provider.rs`, `src/camdeck-app/src/{wiring.rs,state.rs,i18n.rs,ui/bridges.rs,ui/grid.rs,ui/ptz.rs,ui/tile.rs}`; every other `DeviceInfo { .. }` literal (`grep -rn "DeviceInfo {" src tests`).
- Test: unit tests in the touched modules; `tests/bridge_provider.rs` for the serial mapping.

**Interfaces:**
- Produces: `DeviceInfo { pub serial: Option<String>, .. }` (vendor serial, used only for LAN↔cloud matching); `camdeck_app::wiring::match_cloud_by_serial(serial: &str, cloud: &[CloudCandidate]) -> Option<DeviceId>` where `CloudCandidate { id: DeviceId, serial: Option<String>, ptz: bool }` returns the first candidate with `ptz` whose serial equals `serial` after trim + ASCII-uppercase.
- Consumes: bridge devices through the existing `BridgeProvider::devices()`; the wire device id format `ezviz:<SERIAL>` is not parsed — use `DeviceInfo.serial`.

Decisions (the "cleanest variant", documented by Task 4 in architecture.md):
- LAN probe copies ONVIF `GetDeviceInformation` `SerialNumber` into `DeviceInfo.serial`; bridge devices copy `WireDevice.serial`. Serials are runtime-only, not written to config.
- Bridges screen, under each connected account: list its cloud cameras (name, model, "Trực tuyến"/"Ngoại tuyến", "Có PTZ" when supported). Per row exactly one of: button "Thêm vào lưới" (writes a `[[camera]]` with provider `bridge:<id>` and `DeviceId::bridge(<id>, <vendor id>)` through the existing config-save path), label "Đã có trên lưới", or — when its serial matches a LAN camera in the grid — label "Trùng camera LAN «<tên>»: dùng video LAN, PTZ qua đám mây khi cần" and no add button.
- Grid: a bridge camera whose runtime serial matches a LAN camera in the grid is not rendered as its own tile (one tile).
- PTZ fallback: a LAN tile whose ONVIF PTZ is unavailable (`capabilities.ptz` none or `ptz_probe_failed`) and whose serial matches a cloud device with PTZ shows the PTZ overlay; its move/stop/preset commands go to that cloud device (`continuous_move(v, PTZ_TIMEOUT)` re-sent as today, so the bridge timer protects it). When ONVIF PTZ works, LAN PTZ wins. The tile tooltip says "PTZ qua đám mây EZVIZ" when the fallback is active. Re-evaluate after each LAN probe and on bridge `devices.changed`.

- [ ] **Step 1: Write failing tests**: `match_cloud_by_serial_ignores_case_and_space`, `match_cloud_by_serial_skips_devices_without_ptz`, `cloud_device_matching_lan_is_not_addable` (pure row-state fn in bridges.rs: `cloud_row_state(..) -> CloudRowState::{Addable, InGrid, MatchesLan(String)}`), `bridge_tile_hidden_when_serial_matches_lan`, `ptz_routes_to_cloud_when_onvif_ptz_missing`, `ptz_stays_on_lan_when_onvif_ptz_works`, `lan_probe_fills_serial` (camdeck-lan, with the existing ONVIF fixture server), `bridge_device_info_has_serial` (tests/bridge_provider.rs), `cloud_labels_are_vietnamese`.
- [ ] **Step 2: Implement.**
- [ ] **Step 3: Controller runs** `cargo nextest run -p camdeck-core -p camdeck-lan -p camdeck-bridge -p camdeck-app -p tests` → pass.
- [ ] **Step 4: Commit** `feat(app): EZVIZ cloud cameras in the grid with LAN merge and cloud PTZ fallback`.

### Task 4: TLS policy, checks, packaging and docs

**Files:**
- Modify: `Cargo.toml` (member `src/camdeck-bridge-ezviz`; workspace deps `rustls = { version = "0.23", default-features = false, features = ["ring", "std", "tls12"] }`, `md-5 = "0.10"`; comment "No TLS stack anywhere" becomes "TLS only in camdeck-bridge-ezviz (ADR-0012)"), `deny.toml`, `scripts/check.ps1`, `scripts/check-deps.ps1`, `docs/adr/0011-bridge-crate-consolidation-and-yagni.md`, `docs/architecture.md`, `docs/bridge-protocol.md`, `README.md`, `AGENTS.md`, `THIRD_PARTY_NOTICES.md`
- Create: `docs/adr/0012-tls-in-ezviz-bridge.md`, `scripts/package.ps1`

The crate's own `Cargo.toml` (Task 1) uses: `camdeck-bridge = { workspace = true, default-features = false }`, `reqwest = { workspace = true, features = ["rustls-no-provider", "json", "form"] }`, `rustls`, `tokio` (rt-multi-thread, macros, io-std, io-util, time, sync), `serde`, `serde_json`, `secrecy`, `thiserror`, `md-5`, `uuid` (v4), `time`; dev: `wiremock`, `tempfile`, `camdeck-bridge` with `host`.

- [ ] **Step 1: deny.toml**: replace the `rustls` ban with `{ crate = "rustls", wrappers = ["camdeck-bridge-ezviz", "reqwest", "hyper-rustls", "tokio-rustls", "rustls-platform-verifier"] }`; keep native-tls/openssl bans; add `aws-lc-rs`/`aws-lc-sys` bans (ring only). Add any licence the new tree needs only after `cargo deny check` names it (controller runs it).
- [ ] **Step 2: check-deps.ps1** check 4: `cargo tree -p camdeck-app -e normal --prefix none` has no line matching `^(rustls|ring|aws-lc|native-tls|openssl|hyper-rustls|tokio-rustls|rustls-platform-verifier|webpki)[ -]` → throw "camdeck-app pulls in a TLS crate: …". Check 5: `camdeck-bridge-ezviz` tree has no `camdeck-` crate other than itself and `camdeck-bridge`.
- [ ] **Step 3: package.ps1** `-Profile release|debug` (default release): `cargo build --profile <p> -p camdeck-app -p camdeck-bridge-ezviz` unless `-NoBuild`; creates `<target>\<dir>\bridges\ezviz\` and copies `bridge.toml` + `camdeck-bridge-ezviz.exe` there (exe dir = where `camdeck.exe` is; the app discovers `<exe dir>\bridges`). Prints the layout. Exit non-zero if a file is missing.
- [ ] **Step 4: check.ps1**: add `-p camdeck-bridge-ezviz` to "build test binaries"; new step "package layout (debug)" → `package.ps1 -Profile debug -NoBuild`; new step "ezviz conformance" → `<target>\debug\camdeck-bridge-conformance.exe --bridge <target>\debug\bridges\ezviz\camdeck-bridge-ezviz.exe --fixture src\camdeck-bridge-ezviz\fixtures\fake.json`.
- [ ] **Step 5: ADR-0012** (Accepted, 2026-11-24): context (EZVIZ cloud is HTTPS-only; design §7), decision (rustls 0.23 + ring through reqwest `rustls-no-provider`, Windows trust store via rustls-platform-verifier, only in the bridge crate; why not aws-lc (cmake/NASM build deps) or native-tls (SChannel, but a second TLS policy surface)), enforcement (deny wrappers + check-deps 4), consequences. Amend ADR-0011 with an "Amended by ADR-0012" note where it says no TLS.
- [ ] **Step 6: Docs**: architecture.md — the ezviz bridge box, module split, LAN merge/cloud PTZ fallback rules from Task 3; bridge-protocol.md — appendix "Reference bridge: EZVIZ" (login fields, credential names, device ids `ezviz:<serial>`, no wire change in 1.x so no schema regeneration); README — "Cài bridge EZVIZ" install steps (copy `bridges\ezviz\` next to `camdeck.exe`, or run `scripts\package.ps1`; enable in the Bridges screen; sign in; MFA); AGENTS.md — one line noting the owner decision (design §2 option B) that allows the EZVIZ private API for this bridge only; THIRD_PARTY_NOTICES — pyezvizapi (Apache-2.0, URL, what was ported: endpoint names/parameters), rustls/ring/webpki licences.
- [ ] **Step 7: Commit** `build: TLS only in the EZVIZ bridge, packaging and checks` + `docs: ADR-0012 and EZVIZ bridge docs`.

### Task 5: Integration and verification (controller)

- [ ] Merge the four file sets, `cargo fmt --all`, fix compile errors, run the per-task test commands.
- [ ] Run `scripts/package.ps1 -Profile release` once; confirm `bridges\ezviz\` next to `camdeck.exe`.
- [ ] Run full `scripts/check.ps1` → "All checks passed."
- [ ] Whole-branch review (quality-control), fix findings, re-run check.
- [ ] Delete scratch files; commit; do not merge or push.
