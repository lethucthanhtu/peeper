//! The bridge's JSON-RPC surface, driven in-process over `tokio::io::duplex` against the
//! fake cloud. Fake credentials only.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::sync::Arc;
use std::time::Duration;

use camdeck_bridge::proto::codes::{AUTH, INVALID_PARAMS, METHOD_NOT_FOUND, NOT_SUPPORTED, VENDOR};
use camdeck_bridge::proto::framing::{read_frame, write_frame};
use camdeck_bridge::proto::message::{Id, Message};
use camdeck_bridge::proto::methods as m;
use camdeck_bridge_ezviz::api::fake::{FakeApi, FakeCall, FakeFixture};
use camdeck_bridge_ezviz::api::{CloudApi, IotFeatureTarget};
use camdeck_bridge_ezviz::rpc::{ServeOpts, serve};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader, DuplexStream};
use tokio::task::JoinHandle;

const ACCOUNT_ID: &str = "ezv-12b2ace6cd5e";
const PTZ_CAM: &str = "ezviz:FAKE0000001";
const FIXED_CAM: &str = "ezviz:FAKE0000002";

struct Client {
    w: DuplexStream,
    r: BufReader<DuplexStream>,
    next: i64,
    notes: Vec<(String, Value)>,
}

type RpcResult = Result<Value, (i32, String)>;

fn start(api: &Arc<FakeApi>) -> (Client, JoinHandle<()>) {
    let (c2s_w, s_r) = tokio::io::duplex(1 << 16);
    let (s_w, s2c_r) = tokio::io::duplex(1 << 16);
    let dyn_api: Arc<dyn CloudApi> = api.clone();
    let handle = tokio::spawn(serve(s_r, s_w, dyn_api, ServeOpts::default()));
    let client = Client {
        w: c2s_w,
        r: BufReader::new(s2c_r),
        next: 0,
        notes: Vec::new(),
    };
    (client, handle)
}

impl Client {
    async fn send(&mut self, v: Value) {
        write_frame(&mut self.w, v.to_string().as_bytes())
            .await
            .expect("write to the bridge");
    }

    async fn read_msg(&mut self) -> Message {
        let frame = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut self.r))
            .await
            .expect("timed out waiting for the bridge")
            .expect("readable frame")
            .expect("the bridge closed its output");
        Message::parse(&frame).expect("the bridge sent a valid message")
    }

    async fn call(&mut self, method: &str, params: Value) -> RpcResult {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            match self.read_msg().await {
                Message::Response {
                    id: Id::Num(n),
                    result,
                } if n == id => return Ok(result),
                Message::ErrorResponse {
                    id: Id::Num(n),
                    error,
                } if n == id => return Err((error.code, error.message)),
                Message::Notification { method, params } => {
                    self.notes.push((method, params.unwrap_or(Value::Null)));
                }
                other => panic!("unexpected message: {other:?}"),
            }
        }
    }

    /// The next notification named `method`, waiting for it if it has not arrived.
    async fn note(&mut self, method: &str) -> Value {
        loop {
            if let Some(i) = self.notes.iter().position(|(n, _)| n == method) {
                return self.notes.remove(i).1;
            }
            match self.read_msg().await {
                Message::Notification { method, params } => {
                    self.notes.push((method, params.unwrap_or(Value::Null)));
                }
                other => panic!("unexpected message: {other:?}"),
            }
        }
    }

    async fn submit(&mut self, login_id: &Value, values: Value) -> Value {
        self.call(
            m::LOGIN_SUBMIT,
            json!({"loginId": login_id, "values": values}),
        )
        .await
        .expect("login.submit succeeds")
    }

    async fn login_start(&mut self) -> Value {
        self.call(m::LOGIN_START, json!({"flow": "user_input"}))
            .await
            .expect("login.start succeeds")
    }

    /// Signs in as `fake-user`, expecting no verification code.
    async fn sign_in(&mut self) -> Value {
        let start = self.login_start().await;
        self.submit(&start["loginId"], good_password()).await
    }

    /// Connects the account of a `complete` step and waits until it is CONNECTED.
    async fn connect(&mut self, done: &Value) {
        let reply = self
            .call(
                m::ACCOUNT_CONNECT,
                json!({"accountId": done["accountId"], "credentials": done["credentials"]}),
            )
            .await
            .expect("account.connect succeeds");
        assert!(reply.is_null());
        assert_eq!(self.note(m::ACCOUNT_STATE).await["state"], "CONNECTING");
        assert_eq!(self.note(m::ACCOUNT_STATE).await["state"], "CONNECTED");
    }
}

fn good_password() -> Value {
    json!({"account": "fake-user", "password": {"secret": "FAKE-PASSWORD"}, "region": ""})
}

fn field_names(step: &Value) -> Vec<&str> {
    step["fields"]
        .as_array()
        .expect("fields array")
        .iter()
        .map(|f| f["name"].as_str().expect("field name"))
        .collect()
}

#[tokio::test]
async fn login_without_mfa_completes() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);

    let first = c.login_start().await;
    assert_eq!(first["step"], "user_input");
    assert_eq!(field_names(&first), ["account", "password", "region"]);
    assert!(first.get("error").is_none_or(Value::is_null));

    let done = c.submit(&first["loginId"], good_password()).await;
    assert_eq!(done["step"], "complete");
    assert_eq!(done["loginId"], first["loginId"]);
    assert_eq!(done["accountId"], ACCOUNT_ID);
    assert_eq!(done["displayName"], "f***");
    let sid = done["credentials"]["sessionId"]["secret"].as_str().unwrap();
    assert!(sid.starts_with("fake-sid-"));
    assert!(done["credentials"]["refreshSessionId"]["secret"].is_string());
}

#[tokio::test]
async fn login_with_mfa_asks_for_code_then_completes() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::with_mfa()));
    let (mut c, _) = start(&api);

    let first = c.login_start().await;
    let ask = c.submit(&first["loginId"], good_password()).await;
    assert_eq!(ask["step"], "user_input");
    assert_eq!(ask["loginId"], first["loginId"]);
    assert_eq!(field_names(&ask), ["smsCode"]);
    assert!(api.calls().contains(&FakeCall::SendMfaCode));

    let done = c
        .submit(&first["loginId"], json!({"smsCode": {"secret": "123456"}}))
        .await;
    assert_eq!(done["step"], "complete");
    assert_eq!(done["accountId"], ACCOUNT_ID);
}

#[tokio::test]
async fn wrong_mfa_code_reprompts() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::with_mfa()));
    let (mut c, _) = start(&api);

    let first = c.login_start().await;
    c.submit(&first["loginId"], good_password()).await;
    let again = c
        .submit(&first["loginId"], json!({"smsCode": {"secret": "000000"}}))
        .await;
    assert_eq!(again["step"], "user_input");
    assert_eq!(again["error"], "Mã xác minh không đúng");
    assert_eq!(field_names(&again), ["smsCode"]);

    let done = c
        .submit(&first["loginId"], json!({"smsCode": {"secret": "123456"}}))
        .await;
    assert_eq!(done["step"], "complete");
}

#[tokio::test]
async fn wrong_password_reprompts_step_one() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);

    let first = c.login_start().await;
    let again = c
        .submit(
            &first["loginId"],
            json!({"account": "fake-user", "password": {"secret": "wrong"}, "region": ""}),
        )
        .await;
    assert_eq!(again["step"], "user_input");
    assert_eq!(again["error"], "Sai tài khoản hoặc mật khẩu");
    assert_eq!(field_names(&again), ["account", "password", "region"]);

    // The failed attempt did not consume the sign-in.
    let done = c.submit(&first["loginId"], good_password()).await;
    assert_eq!(done["step"], "complete");

    // Completing a sign-in consumes it.
    let gone = c
        .call(
            m::LOGIN_SUBMIT,
            json!({"loginId": first["loginId"], "values": good_password()}),
        )
        .await;
    assert_eq!(gone.unwrap_err().0, INVALID_PARAMS);
}

#[tokio::test]
async fn connect_lists_devices() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let list = c.call(m::DEVICES_LIST, json!({})).await.unwrap();
    let devices = list["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    let ptz = devices.iter().find(|d| d["id"] == PTZ_CAM).unwrap();
    assert_eq!(ptz["accountId"], ACCOUNT_ID);
    assert_eq!(ptz["name"], "Phòng khách");
    assert_eq!(ptz["manufacturer"], "EZVIZ");
    assert_eq!(ptz["online"], true);
    assert_eq!(ptz["capabilities"]["ptz"]["continuous"], true);
    assert_eq!(ptz["capabilities"]["ptz"]["presets"], true);
    let fixed = devices.iter().find(|d| d["id"] == FIXED_CAM).unwrap();
    assert!(fixed["capabilities"].get("ptz").is_none_or(|p| p.is_null()));

    // A second list inside 30 s is answered from the cache.
    let before = api.calls().len();
    c.call(m::DEVICES_LIST, json!({"accountId": ACCOUNT_ID}))
        .await
        .unwrap();
    assert_eq!(api.calls().len(), before);
}

#[tokio::test]
async fn expired_session_refreshes_and_emits_credentials_updated() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;
    let old_sid = done["credentials"]["sessionId"]["secret"]
        .as_str()
        .unwrap()
        .to_string();

    api.expire_session();
    let reply = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": PTZ_CAM}))
        .await
        .expect("the call succeeds after a refresh");
    assert_eq!(reply["presets"].as_array().unwrap().len(), 2);

    let update = c.note(m::ACCOUNT_CREDENTIALS_UPDATED).await;
    assert_eq!(update["accountId"], ACCOUNT_ID);
    let new_sid = update["credentials"]["sessionId"]["secret"]
        .as_str()
        .unwrap();
    assert!(new_sid.starts_with("fake-sid-"));
    assert_ne!(new_sid, old_sid);
    let refreshes = api
        .calls()
        .iter()
        .filter(|c| **c == FakeCall::Refresh)
        .count();
    assert_eq!(refreshes, 1);
}

#[tokio::test]
async fn refresh_rejected_marks_bad_credentials() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    api.expire_session();
    api.reject_refresh();
    let err = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": PTZ_CAM}))
        .await
        .unwrap_err();
    assert_eq!(err.0, AUTH);

    let state = c.note(m::ACCOUNT_STATE).await;
    assert_eq!(state["accountId"], ACCOUNT_ID);
    assert_eq!(state["state"], "BAD_CREDENTIALS");
    assert_eq!(state["blockAutoReconnect"], true);
    assert_eq!(
        state["message"],
        "Phiên đăng nhập hết hạn, hãy đăng nhập lại"
    );

    // No retry storm: the next call fails at once without another refresh.
    let refreshes = || {
        api.calls()
            .iter()
            .filter(|c| **c == FakeCall::Refresh)
            .count()
    };
    assert_eq!(refreshes(), 1);
    let err = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": PTZ_CAM}))
        .await
        .unwrap_err();
    assert_eq!(err.0, AUTH);
    assert_eq!(refreshes(), 1);
}

#[tokio::test]
async fn presets_list_and_goto() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let list = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": PTZ_CAM}))
        .await
        .unwrap();
    assert_eq!(
        list["presets"],
        json!([{"id": "1", "name": "Cửa"}, {"id": "2", "name": "Sân"}])
    );

    let ok = c
        .call(
            m::PTZ_PRESETS_GOTO,
            json!({"deviceId": PTZ_CAM, "presetId": "2"}),
        )
        .await
        .unwrap();
    assert!(ok.is_null());
    assert!(api.calls().contains(&FakeCall::GotoPreset {
        serial: "FAKE0000001".into(),
        index: 2
    }));

    let bad = c
        .call(
            m::PTZ_PRESETS_GOTO,
            json!({"deviceId": PTZ_CAM, "presetId": "not-a-number"}),
        )
        .await
        .unwrap_err();
    assert_eq!(bad.0, INVALID_PARAMS);

    // A camera without PTZ has no presets.
    let none = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": FIXED_CAM}))
        .await
        .unwrap_err();
    assert_eq!(none.0, NOT_SUPPORTED);

    // An id that is not ours is a parameter error.
    let unknown = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": "other:xyz"}))
        .await
        .unwrap_err();
    assert_eq!(unknown.0, INVALID_PARAMS);
}

#[tokio::test]
async fn preset_names_alone_allow_the_list_but_not_goto() {
    let mut fixture = FakeFixture::standard();
    let mut devices = camdeck_bridge_ezviz::api::fake::default_devices();
    devices[0].presets_read_only = true;
    fixture.devices = Some(devices);
    let api = Arc::new(FakeApi::from_fixture(fixture));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let list = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": PTZ_CAM}))
        .await
        .expect("the read-only list succeeds");
    assert!(
        api.calls().contains(&FakeCall::Presets {
            serial: "FAKE0000001".into()
        }),
        "the read-only list reaches the cloud"
    );
    let presets = list["presets"].as_array().expect("a preset array");
    assert!(!presets.is_empty(), "the list is not empty");
    for p in presets {
        assert!(p["id"].as_str().is_some_and(|id| !id.is_empty()));
        assert!(p["name"].as_str().is_some_and(|n| !n.is_empty()));
        assert!(p.get("position").is_none_or(serde_json::Value::is_null));
    }

    let goto = c
        .call(
            m::PTZ_PRESETS_GOTO,
            json!({"deviceId": PTZ_CAM, "presetId": "1"}),
        )
        .await
        .unwrap_err();
    assert_eq!(goto.0, NOT_SUPPORTED);
    assert!(
        !api.calls()
            .iter()
            .any(|c| matches!(c, FakeCall::GotoPreset { .. })),
        "goto is refused before any cloud call"
    );
}

#[tokio::test]
async fn presets_set_rename_and_remove_flow() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    // Save a new preset with an explicit name, and one with no name (auto-named).
    let created = c
        .call(
            m::PTZ_PRESETS_SET,
            json!({"deviceId": PTZ_CAM, "name": "  Vườn  "}),
        )
        .await
        .unwrap();
    assert_eq!(created, json!({"presetId": "3"}));
    assert!(api.calls().contains(&FakeCall::SetPreset {
        serial: "FAKE0000001".into(),
        name: Some("Vườn".into()),
    }));

    let auto_named = c
        .call(m::PTZ_PRESETS_SET, json!({"deviceId": PTZ_CAM}))
        .await
        .unwrap();
    assert_eq!(auto_named, json!({"presetId": "4"}));

    let list = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": PTZ_CAM}))
        .await
        .unwrap();
    assert_eq!(
        list["presets"],
        json!([
            {"id": "1", "name": "Cửa"},
            {"id": "2", "name": "Sân"},
            {"id": "3", "name": "Vườn"},
            {"id": "4", "name": "Preset 4"}
        ])
    );

    // Rename preset 3.
    let ok = c
        .call(
            m::PTZ_PRESETS_RENAME,
            json!({"deviceId": PTZ_CAM, "presetId": "3", "name": "Hành lang"}),
        )
        .await
        .unwrap();
    assert!(ok.is_null());
    assert!(api.calls().contains(&FakeCall::RenamePreset {
        serial: "FAKE0000001".into(),
        index: 3,
        name: "Hành lang".into(),
    }));

    // Remove preset 4.
    let ok = c
        .call(
            m::PTZ_PRESETS_REMOVE,
            json!({"deviceId": PTZ_CAM, "presetId": "4"}),
        )
        .await
        .unwrap();
    assert!(ok.is_null());
    assert!(api.calls().contains(&FakeCall::RemovePreset {
        serial: "FAKE0000001".into(),
        index: 4,
    }));

    let list = c
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": PTZ_CAM}))
        .await
        .unwrap();
    assert_eq!(
        list["presets"],
        json!([
            {"id": "1", "name": "Cửa"},
            {"id": "2", "name": "Sân"},
            {"id": "3", "name": "Hành lang"}
        ])
    );

    // Validation errors: bad presetId and empty name.
    assert_eq!(
        c.call(
            m::PTZ_PRESETS_RENAME,
            json!({"deviceId": PTZ_CAM, "presetId": "abc", "name": "X"}),
        )
        .await
        .unwrap_err()
        .0,
        INVALID_PARAMS
    );
    assert_eq!(
        c.call(
            m::PTZ_PRESETS_RENAME,
            json!({"deviceId": PTZ_CAM, "presetId": "1", "name": "   "}),
        )
        .await
        .unwrap_err()
        .0,
        INVALID_PARAMS
    );
    assert_eq!(
        c.call(
            m::PTZ_PRESETS_REMOVE,
            json!({"deviceId": PTZ_CAM, "presetId": "abc"}),
        )
        .await
        .unwrap_err()
        .0,
        INVALID_PARAMS
    );

    // Unknown preset index maps ApiError::NotSupported -> NOT_SUPPORTED.
    assert_eq!(
        c.call(
            m::PTZ_PRESETS_REMOVE,
            json!({"deviceId": PTZ_CAM, "presetId": "99"}),
        )
        .await
        .unwrap_err()
        .0,
        NOT_SUPPORTED
    );

    // A camera without presets returns NOT_SUPPORTED for set, rename, and remove.
    assert_eq!(
        c.call(
            m::PTZ_PRESETS_SET,
            json!({"deviceId": FIXED_CAM, "name": "Nope"}),
        )
        .await
        .unwrap_err()
        .0,
        NOT_SUPPORTED
    );
    assert_eq!(
        c.call(
            m::PTZ_PRESETS_RENAME,
            json!({"deviceId": FIXED_CAM, "presetId": "1", "name": "Nope"}),
        )
        .await
        .unwrap_err()
        .0,
        NOT_SUPPORTED
    );
    assert_eq!(
        c.call(
            m::PTZ_PRESETS_REMOVE,
            json!({"deviceId": FIXED_CAM, "presetId": "1"}),
        )
        .await
        .unwrap_err()
        .0,
        NOT_SUPPORTED
    );
}

#[tokio::test]
async fn snapshot_and_stream_not_supported() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    for method in [m::SNAPSHOT_GET, m::AUDIO_TALK_OPEN] {
        let err = c
            .call(method, json!({"deviceId": PTZ_CAM}))
            .await
            .unwrap_err();
        assert_eq!(err.0, NOT_SUPPORTED, "{method}");
    }

    let err = c.call("no.such.method", json!({})).await.unwrap_err();
    assert_eq!(err.0, METHOD_NOT_FOUND);

    // The bridge still answers afterwards.
    c.call(m::PING, json!({})).await.unwrap();
}

/// Hosts without the Windows media helper (mobile) get a clear "not supported", not an
/// internal error.
#[tokio::test]
async fn stream_open_without_a_helper_is_not_supported() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let err = c
        .call(
            m::STREAM_OPEN,
            json!({"deviceId": PTZ_CAM, "stream": "main", "prefer": ["rtsp"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.0, NOT_SUPPORTED);
    assert!(err.1.contains("not available on this platform"), "{err:?}");
}

#[tokio::test(start_paused = true)]
async fn events_list_with_a_range_reads_the_cloud_without_a_subscription() {
    let mut fixture = FakeFixture::standard();
    fixture.alarms = ["a1", "a2"]
        .iter()
        .zip(["08:00", "08:05"])
        .map(|(id, hm)| camdeck_bridge_ezviz::api::fake::FakeAlarm {
            id: (*id).into(),
            serial: "FAKE0000001".into(),
            raw_kind: "human".into(),
            at: format!("2026-11-24T{hm}:00Z"),
            has_picture: false,
        })
        .collect();
    let api = Arc::new(FakeApi::from_fixture(fixture));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let ranged = c
        .call(
            m::EVENTS_LIST,
            json!({
                "deviceId": PTZ_CAM,
                "limit": 10,
                "after": "2026-11-24T00:00:00Z",
                "before": "2026-11-25T00:00:00Z"
            }),
        )
        .await
        .unwrap();
    let alarms = ranged["alarms"].as_array().unwrap();
    assert_eq!(alarms.len(), 2);
    assert_eq!(alarms[0]["id"], "a2", "newest first");
    assert_eq!(alarms[0]["kind"], "person");
    assert_eq!(alarms[0]["at"], "2026-11-24T08:05:00Z");
    assert!(
        alarms[0].get("picUrl").is_none(),
        "no picture url on the wire"
    );

    // An id that is not ours is refused, not a hang.
    let other = c
        .call(
            m::EVENTS_LIST,
            json!({"deviceId": "other:x", "limit": 1,
                   "after": "2026-11-24T00:00:00Z", "before": "2026-11-25T00:00:00Z"}),
        )
        .await
        .unwrap_err();
    assert_eq!(other.0, NOT_SUPPORTED);

    // `after` alone means the 24 h after it, read from the cloud (the cache is empty here).
    let after_only = c
        .call(
            m::EVENTS_LIST,
            json!({"deviceId": PTZ_CAM, "limit": 10, "after": "2026-11-24T08:02:00Z"}),
        )
        .await
        .unwrap();
    let alarms = after_only["alarms"].as_array().unwrap();
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0]["id"], "a2");
    let past_window = c
        .call(
            m::EVENTS_LIST,
            json!({"deviceId": PTZ_CAM, "limit": 10, "after": "2026-11-25T08:02:00Z"}),
        )
        .await
        .unwrap();
    assert!(past_window["alarms"].as_array().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn events_subscribe_list_and_picture_round_trip() {
    use base64::Engine as _;

    let mut fixture = FakeFixture::standard();
    fixture.alarms = vec![camdeck_bridge_ezviz::api::fake::FakeAlarm {
        id: "a1".into(),
        serial: "FAKE0000001".into(),
        raw_kind: "human".into(),
        at: "2026-11-24T08:00:00Z".into(),
        has_picture: true,
    }];
    let api = Arc::new(FakeApi::from_fixture(fixture));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let sub = c
        .call(m::EVENTS_SUBSCRIBE, json!({"deviceIds": [], "kinds": []}))
        .await
        .unwrap();
    let subscription_id = sub["subscriptionId"].as_str().unwrap().to_string();
    assert!(!subscription_id.is_empty());

    // Advance past the alarm poller's first interval so it fetches the fixture alarm.
    tokio::time::advance(Duration::from_secs(31)).await;
    let note = c.note(m::EVENT_ALARM).await;
    assert_eq!(note["subscriptionId"], subscription_id);
    assert_eq!(note["alarm"]["deviceId"], PTZ_CAM);
    assert_eq!(note["alarm"]["kind"], "person");
    assert_eq!(note["alarm"]["hasPicture"], true);
    let alarm_id = note["alarm"]["id"].as_str().unwrap().to_string();

    let list = c
        .call(m::EVENTS_LIST, json!({"deviceId": PTZ_CAM, "limit": 10}))
        .await
        .unwrap();
    let alarms = list["alarms"].as_array().unwrap();
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0]["id"], alarm_id);

    let pic = c
        .call(
            m::EVENTS_PICTURE,
            json!({"deviceId": PTZ_CAM, "alarmId": alarm_id}),
        )
        .await
        .unwrap();
    let data = pic["data"].as_str().expect("inline picture data");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .unwrap();
    assert_eq!(
        bytes,
        camdeck_bridge_ezviz::api::fake::FAKE_ALARM_PICTURE_PNG
    );

    // A camera the fixture never alarmed has nothing to list or fetch.
    let empty = c
        .call(m::EVENTS_LIST, json!({"deviceId": FIXED_CAM, "limit": 10}))
        .await
        .unwrap();
    assert!(empty["alarms"].as_array().unwrap().is_empty());
    let missing = c
        .call(
            m::EVENTS_PICTURE,
            json!({"deviceId": FIXED_CAM, "alarmId": "nope"}),
        )
        .await
        .unwrap_err();
    assert_eq!(missing.0, NOT_SUPPORTED);

    // events.unsubscribe is accepted even though this core driver never calls it in v1.
    let unsub = c
        .call(
            m::EVENTS_UNSUBSCRIBE,
            json!({"subscriptionId": subscription_id}),
        )
        .await
        .unwrap();
    assert!(unsub.is_null());
}

#[tokio::test]
async fn initialize_then_exit_ends_serve() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, handle) = start(&api);
    let init = c
        .call(
            m::INITIALIZE,
            json!({"protocolVersions": ["1.0"], "core": {"name": "test", "version": "0"}}),
        )
        .await
        .unwrap();
    assert_eq!(init["protocolVersion"], "1.0");
    assert_eq!(init["bridge"]["id"], "ezviz");
    c.call(m::SHUTDOWN, json!({})).await.unwrap();
    c.send(json!({"jsonrpc": "2.0", "method": m::EXIT})).await;
    tokio::time::timeout(Duration::from_secs(3), handle)
        .await
        .expect("serve returns after exit")
        .expect("serve does not panic");
    let _ = c.w.shutdown().await;
}

#[tokio::test]
async fn switch_settings_round_trip_through_the_cloud() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let get = |key: &str, id: &str| json!({"deviceId": id, "key": key});
    let set = |key: &str, id: &str, v: Value| json!({"deviceId": id, "key": key, "value": v});

    assert_eq!(
        c.call(m::SETTINGS_GET, get("privacy", PTZ_CAM))
            .await
            .unwrap(),
        json!({"key": "privacy", "value": false})
    );
    assert_eq!(
        c.call(m::SETTINGS_SET, set("privacy", PTZ_CAM, json!(true)))
            .await
            .unwrap(),
        json!({"key": "privacy", "value": true})
    );
    assert_eq!(api.switch_state("FAKE0000001", 7), Some(true));
    assert_eq!(
        c.call(m::SETTINGS_GET, get("privacy", PTZ_CAM))
            .await
            .unwrap()["value"],
        true
    );

    assert_eq!(
        c.call(m::SETTINGS_GET, get("tracking", PTZ_CAM))
            .await
            .unwrap()["value"],
        true
    );
    c.call(m::SETTINGS_SET, set("tracking", PTZ_CAM, json!(false)))
        .await
        .unwrap();
    assert!(api.calls().contains(&FakeCall::SetSwitch {
        serial: "FAKE0000001".into(),
        kind: 650,
        on: false
    }));

    // A camera that only lists the sleep switch uses it for privacy.
    c.call(m::SETTINGS_SET, set("privacy", FIXED_CAM, json!(true)))
        .await
        .unwrap();
    assert_eq!(api.switch_state("FAKE0000002", 21), Some(true));
}

#[tokio::test]
async fn siren_and_flip_report_what_was_sent() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let set = |key: &str, v: bool| json!({"deviceId": PTZ_CAM, "key": key, "value": v});
    let get = |key: &str| json!({"deviceId": PTZ_CAM, "key": key});

    assert_eq!(
        c.call(m::SETTINGS_GET, get("siren")).await.unwrap()["value"],
        false
    );
    c.call(m::SETTINGS_SET, set("siren", true)).await.unwrap();
    assert_eq!(
        c.call(m::SETTINGS_GET, get("siren")).await.unwrap()["value"],
        true
    );
    c.call(m::SETTINGS_SET, set("siren", false)).await.unwrap();
    assert_eq!(
        c.call(m::SETTINGS_GET, get("siren")).await.unwrap()["value"],
        false
    );
    let sirens: Vec<_> = api
        .calls()
        .into_iter()
        .filter(|call| matches!(call, FakeCall::Siren { .. }))
        .collect();
    assert_eq!(
        sirens,
        vec![
            FakeCall::Siren {
                serial: "FAKE0000001".into(),
                on: true
            },
            FakeCall::Siren {
                serial: "FAKE0000001".into(),
                on: false
            },
        ]
    );

    // Legacy CENTER/mirror is a stateless toggle with no read-back: a best-effort latch skips
    // repeated identical writes so a duplicate set(true) does not un-flip the camera, while
    // on -> off sends a second toggle; unverified: true stays set.
    let first = c
        .call(m::SETTINGS_SET, set("imageFlip", true))
        .await
        .unwrap();
    assert_eq!(first["value"], true);
    assert_eq!(first["unverified"], true);
    let second = c
        .call(m::SETTINGS_SET, set("imageFlip", true))
        .await
        .unwrap();
    assert_eq!(second["value"], true);
    assert_eq!(second["unverified"], true);
    let flip = c.call(m::SETTINGS_GET, get("imageFlip")).await.unwrap();
    assert_eq!(flip["value"], true);
    assert_eq!(flip["unverified"], true);
    let flips_after_dup = api
        .calls()
        .iter()
        .filter(|call| matches!(call, FakeCall::Flip { .. }))
        .count();
    assert_eq!(flips_after_dup, 1, "two identical set(true) = 1 send");

    let off = c
        .call(m::SETTINGS_SET, set("imageFlip", false))
        .await
        .unwrap();
    assert_eq!(off["value"], false);
    assert_eq!(off["unverified"], true);
    let flips = api
        .calls()
        .iter()
        .filter(|call| matches!(call, FakeCall::Flip { .. }))
        .count();
    assert_eq!(flips, 2, "on -> off = 2 sends");
}

#[tokio::test]
async fn settings_are_gated_typed_and_report_vendor_failures() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    // The fixed camera has no siren: refused before anything is sent.
    let e = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": FIXED_CAM, "key": "siren", "value": true}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, NOT_SUPPORTED);
    assert!(
        !api.calls()
            .iter()
            .any(|call| matches!(call, FakeCall::Siren { .. }))
    );

    let e = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "privacy", "value": 3}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, INVALID_PARAMS);

    api.fail_controls("2003");
    let e = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "privacy", "value": true}),
        )
        .await
        .unwrap_err();
    assert!(e.0 != 0 && e.0 != NOT_SUPPORTED, "{e:?}");
    assert_eq!(api.switch_state("FAKE0000001", 7), Some(false));
}

#[tokio::test]
async fn detection_and_night_vision_settings_round_trip_and_gating() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    // Capability flags on standard fixture: H8c (PTZ) has sensitivity, human, night vision;
    // vehicle stays false (unconfirmed on H8c). Fixed cam has none.
    let list = c.call(m::DEVICES_LIST, json!({})).await.unwrap();
    let devices = list["devices"].as_array().unwrap();
    let ptz = devices.iter().find(|d| d["id"] == PTZ_CAM).unwrap();
    assert_eq!(ptz["capabilities"]["detectionSensitivity"], true);
    assert_eq!(ptz["capabilities"]["humanDetection"], true);
    assert!(
        !ptz["capabilities"]["vehicleDetection"]
            .as_bool()
            .unwrap_or(false)
    );
    assert_eq!(ptz["capabilities"]["nightVision"], true);
    assert_eq!(
        ptz["capabilities"]["nightVisionModes"],
        json!(["smart", "color", "ir", "off"])
    );
    let fixed = devices.iter().find(|d| d["id"] == FIXED_CAM).unwrap();
    for absent in [
        "detectionSensitivity",
        "humanDetection",
        "vehicleDetection",
        "nightVision",
    ] {
        assert!(
            !fixed["capabilities"][absent].as_bool().unwrap_or(false),
            "{absent}"
        );
    }

    let get = |key: &str, id: &str| json!({"deviceId": id, "key": key});
    let set = |key: &str, id: &str, v: Value| json!({"deviceId": id, "key": key, "value": v});

    // Motion detection sensitivity 1..=6.
    assert_eq!(
        c.call(m::SETTINGS_GET, get("detectionSensitivity", PTZ_CAM))
            .await
            .unwrap()["value"],
        3
    );
    assert_eq!(
        c.call(
            m::SETTINGS_SET,
            set("detectionSensitivity", PTZ_CAM, json!(5))
        )
        .await
        .unwrap()["value"],
        5
    );
    assert_eq!(
        c.call(m::SETTINGS_GET, get("detectionSensitivity", PTZ_CAM))
            .await
            .unwrap()["value"],
        5
    );
    assert_eq!(
        c.call(
            m::SETTINGS_SET,
            set("detectionSensitivity", PTZ_CAM, json!(7))
        )
        .await
        .unwrap_err()
        .0,
        INVALID_PARAMS
    );

    // Human detection via Alarm_DetectHumanCar.
    assert_eq!(
        c.call(m::SETTINGS_GET, get("humanDetection", PTZ_CAM))
            .await
            .unwrap()["value"],
        true
    );
    assert_eq!(
        c.call(
            m::SETTINGS_SET,
            set("humanDetection", PTZ_CAM, json!(false))
        )
        .await
        .unwrap()["value"],
        false
    );
    assert!(api.calls().contains(&FakeCall::SetKeyValue {
        serial: "FAKE0000001".into(),
        key: "Alarm_DetectHumanCar".into(),
        value: "{\"type\":3}".into(),
    }));

    // Vehicle detection is unflagged on H8c -> NOT_SUPPORTED.
    assert_eq!(
        c.call(m::SETTINGS_GET, get("vehicleDetection", PTZ_CAM))
            .await
            .unwrap_err()
            .0,
        NOT_SUPPORTED
    );

    // Night vision mode: smart -> color -> off (IR switch 10 = false) -> smart.
    assert_eq!(
        c.call(m::SETTINGS_GET, get("nightVision", PTZ_CAM))
            .await
            .unwrap()["value"],
        "smart"
    );
    assert_eq!(
        c.call(m::SETTINGS_SET, set("nightVision", PTZ_CAM, json!("color")))
            .await
            .unwrap()["value"],
        "color"
    );
    assert_eq!(
        c.call(m::SETTINGS_GET, get("nightVision", PTZ_CAM))
            .await
            .unwrap()["value"],
        "color"
    );
    assert_eq!(
        c.call(m::SETTINGS_SET, set("nightVision", PTZ_CAM, json!("off")))
            .await
            .unwrap()["value"],
        "off"
    );
    assert_eq!(api.switch_state("FAKE0000001", 10), Some(false));
    assert_eq!(
        c.call(m::SETTINGS_GET, get("nightVision", PTZ_CAM))
            .await
            .unwrap()["value"],
        "off"
    );
    assert_eq!(
        c.call(m::SETTINGS_SET, set("nightVision", PTZ_CAM, json!("bogus")))
            .await
            .unwrap_err()
            .0,
        INVALID_PARAMS
    );

    // Fixed camera rejects all detection & night-vision settings.
    for key in [
        "detectionSensitivity",
        "humanDetection",
        "vehicleDetection",
        "nightVision",
    ] {
        assert_eq!(
            c.call(m::SETTINGS_GET, get(key, FIXED_CAM))
                .await
                .unwrap_err()
                .0,
            NOT_SUPPORTED,
            "{key}"
        );
    }
}

#[tokio::test]
async fn vehicle_smart_fill_light_and_iot_image_flip_work_when_reported() {
    let mut fixture = FakeFixture::standard();
    let mut devices = camdeck_bridge_ezviz::api::fake::default_devices();
    let cam = &mut devices[0];
    cam.switches.retain(|s| s.kind != 10);
    cam.vehicle_detection = Some(false);
    cam.night_vision_model = None;
    cam.night_vision_off = false;
    cam.smart_fill_light = Some(true);
    cam.image_flip_iot = Some(true);
    fixture.devices = Some(devices);

    let api = Arc::new(FakeApi::from_fixture(fixture));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let get = |key: &str| json!({"deviceId": PTZ_CAM, "key": key});
    let set = |key: &str, v: Value| json!({"deviceId": PTZ_CAM, "key": key, "value": v});

    // Vehicle detection round-trip.
    assert_eq!(
        c.call(m::SETTINGS_GET, get("vehicleDetection"))
            .await
            .unwrap()["value"],
        false
    );
    assert_eq!(
        c.call(m::SETTINGS_SET, set("vehicleDetection", json!(true)))
            .await
            .unwrap()["value"],
        true
    );
    assert!(api.calls().contains(&FakeCall::SetKeyValue {
        serial: "FAKE0000001".into(),
        key: "Alarm_AdvancedDetect".into(),
        value: "{\"type\":2}".into(),
    }));

    // Smart fill light fallback for night vision.
    assert_eq!(
        c.call(m::SETTINGS_GET, get("nightVision")).await.unwrap()["value"],
        "smart"
    );
    assert_eq!(
        c.call(m::SETTINGS_SET, set("nightVision", json!("ir")))
            .await
            .unwrap()["value"],
        "ir"
    );
    assert!(api.calls().contains(&FakeCall::SetSmartFillLight {
        serial: "FAKE0000001".into(),
        enabled: false,
    }));

    // IoT ImageFlip reads back real device state (true) and writes via IoT endpoint.
    assert_eq!(
        c.call(m::SETTINGS_GET, get("imageFlip")).await.unwrap()["value"],
        true
    );
    assert_eq!(
        c.call(m::SETTINGS_SET, set("imageFlip", json!(false)))
            .await
            .unwrap()["value"],
        false
    );
    assert!(api.calls().contains(&FakeCall::SetImageFlipIot {
        serial: "FAKE0000001".into(),
        enabled: false,
        target: IotFeatureTarget::default(),
    }));
}

#[tokio::test(start_paused = true)]
async fn siren_auto_stops_after_alarm_duration() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let get = json!({"deviceId": PTZ_CAM, "key": "siren"});
    let set = json!({"deviceId": PTZ_CAM, "key": "siren", "value": true});
    c.call(m::SETTINGS_SET, set).await.unwrap();
    assert_eq!(
        c.call(m::SETTINGS_GET, get.clone()).await.unwrap()["value"],
        true
    );

    tokio::time::advance(Duration::from_secs(30)).await;
    assert_eq!(
        c.call(m::SETTINGS_GET, get.clone()).await.unwrap()["value"],
        true
    );

    // Past the 60 s EZVIZ siren auto-stop window: state expires back to false.
    tokio::time::advance(Duration::from_secs(35)).await;
    assert_eq!(c.call(m::SETTINGS_GET, get).await.unwrap()["value"], false);
}

#[tokio::test]
async fn an_unreadable_storage_reply_is_an_error_not_no_card() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;
    api.make_storage_unreadable();
    let e = c
        .call(m::DEVICE_STORAGE, json!({"deviceId": PTZ_CAM}))
        .await
        .expect_err("an unreadable reply must not look like an empty card list");
    assert_eq!(e.0, VENDOR, "{e:?}");
}

#[tokio::test]
async fn reboot_storage_and_status_led_round_trip() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;
    let id = |d: &str| json!({"deviceId": d});

    // The PTZ camera has one formatted card; the fixed camera has none.
    let storage = c.call(m::DEVICE_STORAGE, id(PTZ_CAM)).await.unwrap();
    let cards = storage["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["state"], "normal");
    assert_eq!(cards[0]["totalBytes"], 29_808_u64 * 1024 * 1024);
    let none = c.call(m::DEVICE_STORAGE, id(FIXED_CAM)).await.unwrap();
    assert_eq!(none, json!({"cards": []}));

    c.call(m::DEVICE_REBOOT, id(PTZ_CAM)).await.unwrap();
    assert!(api.calls().contains(&FakeCall::Reboot {
        serial: "FAKE0000001".into()
    }));

    // The status LED is switch type 3 and goes through settings.*.
    let get = json!({"deviceId": PTZ_CAM, "key": "statusLed"});
    assert_eq!(
        c.call(m::SETTINGS_GET, get.clone()).await.unwrap()["value"],
        true
    );
    c.call(
        m::SETTINGS_SET,
        json!({"deviceId": PTZ_CAM, "key": "statusLed", "value": false}),
    )
    .await
    .unwrap();
    assert_eq!(api.switch_state("FAKE0000001", 3), Some(false));
    let e = c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": FIXED_CAM, "key": "statusLed"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.0, NOT_SUPPORTED);

    // A camera the cloud cannot reach fails the reboot with a non-gating error.
    api.fail_controls("2009");
    let e = c.call(m::DEVICE_REBOOT, id(PTZ_CAM)).await.unwrap_err();
    assert!(e.0 != 0 && e.0 != NOT_SUPPORTED, "{e:?}");
    let e = c
        .call(m::DEVICE_REBOOT, id("ezviz:UNKNOWN"))
        .await
        .unwrap_err();
    assert!(e.0 != 0, "{e:?}");
}

fn area_params(rows: &[u32]) -> Value {
    let v = m::DetectionAreaValue::from_row_masks(m::AreaKind::Motion, 18, 22, rows).unwrap();
    json!({"deviceId": PTZ_CAM, "key": "detectionArea", "value": v})
}

#[tokio::test]
async fn a_packed_area_is_read_and_written_in_the_vendor_layout_and_is_never_unverified() {
    use camdeck_bridge_ezviz::api::AreaEncoding;

    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    // The camera keeps its area packed, and the area is empty to begin with.
    api.pack_motion_area("FAKE0000001");
    api.set_motion_area_rows("FAKE0000001", vec![0; 18]);
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;
    let get = json!({"deviceId": PTZ_CAM, "key": "detectionArea"});

    // The layout is known, so even an empty area is a confirmed reading.
    let r = c.call(m::SETTINGS_GET, get.clone()).await.unwrap();
    assert!(r.get("unverified").is_none(), "{r}");

    // A write to it is confirmed too, and the camera keeps the packed form.
    let mut rows = vec![0; 18];
    rows[0] = 0x3F_FFFF;
    rows[3] = 1;
    let r = c.call(m::SETTINGS_SET, area_params(&rows)).await.unwrap();
    assert!(r.get("unverified").is_none(), "{r}");
    let stored = api.motion_area_state("FAKE0000001").unwrap();
    assert_eq!(stored.rows, rows);
    assert_eq!(stored.encoding, AreaEncoding::Packed);

    // Clearing the area keeps the form, and reading it back is confirmed as well.
    let r = c
        .call(m::SETTINGS_SET, area_params(&[0; 18]))
        .await
        .unwrap();
    assert!(r.get("unverified").is_none(), "{r}");
    let r = c.call(m::SETTINGS_GET, get).await.unwrap();
    assert!(r.get("unverified").is_none(), "{r}");
    let stored = api.motion_area_state("FAKE0000001").unwrap();
    assert_eq!(stored.encoding, AreaEncoding::Packed);
}

#[tokio::test]
async fn iot_image_flip_does_not_fall_back_on_pagelist_error() {
    let mut fixture = FakeFixture::standard();
    let mut devices = camdeck_bridge_ezviz::api::fake::default_devices();
    let target = IotFeatureTarget {
        resource_id: "Video_1".into(),
        local_index: "1".into(),
    };
    devices[0].image_flip = true;
    devices[0].image_flip_iot = Some(false);
    devices[0].image_flip_iot_target = Some(target.clone());
    fixture.devices = Some(devices);

    let api = Arc::new(FakeApi::from_fixture(fixture));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    // Transient pagelist (optionals) failure on an IoT camera must return an error and MUST NOT
    // fall back to legacy CENTER/mirror Flip.
    api.fail_optionals_once("2003");
    let err = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true}),
        )
        .await
        .unwrap_err();
    assert_ne!(err.0, 0);
    assert!(
        !api.calls()
            .iter()
            .any(|call| matches!(call, FakeCall::Flip { .. })),
        "IoT camera must never fall back to legacy Flip: {:?}",
        api.calls()
    );

    // Once the transient error clears, setting imageFlip routes to IoT with the discovered target.
    let res = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true}),
        )
        .await
        .unwrap();
    assert_eq!(res["value"], true);
    assert!(res.get("unverified").is_none(), "{res}");
    assert!(api.calls().contains(&FakeCall::SetImageFlipIot {
        serial: "FAKE0000001".into(),
        enabled: true,
        target,
    }));
    assert!(
        !api.calls()
            .iter()
            .any(|call| matches!(call, FakeCall::Flip { .. }))
    );
}

fn iot_flip_fixture(legacy_flip: bool) -> FakeFixture {
    let mut fixture = FakeFixture::standard();
    let mut devices = camdeck_bridge_ezviz::api::fake::default_devices();
    devices[0].image_flip = legacy_flip;
    devices[0].image_flip_iot = Some(false);
    devices[0].image_flip_iot_target = Some(IotFeatureTarget {
        resource_id: "Video_1".into(),
        local_index: "1".into(),
    });
    fixture.devices = Some(devices);
    fixture
}

fn flip_calls(api: &FakeApi) -> (usize, usize) {
    let calls = api.calls();
    (
        calls
            .iter()
            .filter(|call| matches!(call, FakeCall::SetImageFlipIot { .. }))
            .count(),
        calls
            .iter()
            .filter(|call| matches!(call, FakeCall::Flip { .. }))
            .count(),
    )
}

#[tokio::test]
async fn iot_image_flip_refused_with_400_falls_back_to_legacy_once() {
    let api = Arc::new(FakeApi::from_fixture(iot_flip_fixture(true)));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;
    api.fail_image_flip_iot("400");

    let set = json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true});
    let res = c.call(m::SETTINGS_SET, set.clone()).await.unwrap();
    assert_eq!(res["value"], true);
    assert_eq!(res["unverified"], true, "{res}");
    assert_eq!(flip_calls(&api), (1, 1), "{:?}", api.calls());
    assert_eq!(api.image_flip_styles().len(), 1);

    let again = c.call(m::SETTINGS_SET, set).await.unwrap();
    assert_eq!(again["value"], true);
    assert_eq!(
        flip_calls(&api).1,
        1,
        "an identical set must not toggle the legacy mirror again: {:?}",
        api.calls()
    );
}

#[tokio::test]
async fn iot_image_flip_refused_but_already_in_the_requested_state_does_not_toggle() {
    let mut fixture = FakeFixture::standard();
    let mut devices = camdeck_bridge_ezviz::api::fake::default_devices();
    devices[0].image_flip = true;
    devices[0].image_flip_iot = Some(true);
    devices[0].image_flip_iot_target = Some(IotFeatureTarget {
        resource_id: "Video_1".into(),
        local_index: "1".into(),
    });
    fixture.devices = Some(devices);
    let api = Arc::new(FakeApi::from_fixture(fixture));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;
    api.fail_image_flip_iot("400");

    let res = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true}),
        )
        .await
        .unwrap();
    assert_eq!(res["value"], true);
    assert_eq!(
        flip_calls(&api),
        (1, 0),
        "the camera already reads flipped, so the legacy toggle must not run: {:?}",
        api.calls()
    );
}

#[tokio::test]
async fn iot_image_flip_refused_and_legacy_failing_returns_the_error_without_looping() {
    let api = Arc::new(FakeApi::from_fixture(iot_flip_fixture(false)));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;
    api.fail_image_flip_iot("400");

    let err = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true}),
        )
        .await
        .unwrap_err();
    assert_ne!(err.0, 0);
    assert_eq!(flip_calls(&api), (1, 1), "{:?}", api.calls());
}

#[tokio::test]
async fn iot_image_flip_other_vendor_errors_do_not_fall_back() {
    let api = Arc::new(FakeApi::from_fixture(iot_flip_fixture(true)));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;
    api.fail_image_flip_iot("2003");

    let err = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true}),
        )
        .await
        .unwrap_err();
    assert_ne!(err.0, 0);
    assert_eq!(flip_calls(&api), (1, 0), "{:?}", api.calls());
}

#[tokio::test]
async fn unsupported_device_hides_and_refuses_image_flip() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    let list = c.call(m::DEVICES_LIST, json!({})).await.unwrap();
    let devices = list["devices"].as_array().unwrap();
    let fixed = devices.iter().find(|d| d["id"] == FIXED_CAM).unwrap();
    assert!(
        !fixed["capabilities"]["imageFlip"]
            .as_bool()
            .unwrap_or(false),
        "unsupported device must advertise imageFlip=false: {fixed}"
    );

    let before = api.calls().len();
    let get_err = c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": FIXED_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap_err();
    assert_eq!(get_err.0, NOT_SUPPORTED);
    let set_err = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": FIXED_CAM, "key": "imageFlip", "value": true}),
        )
        .await
        .unwrap_err();
    assert_eq!(set_err.0, NOT_SUPPORTED);
    assert_eq!(
        api.calls().len(),
        before,
        "unsupported imageFlip must make zero cloud calls"
    );
}

#[tokio::test]
async fn legacy_flip_reports_unverified_and_sends_request() {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    // On a legacy-only device (supportExt["37"] without IoT ImageFlip), settings.get reports
    // unverified: true because the real orientation cannot be read back.
    let got = c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap();
    assert_eq!(got["unverified"], true, "expected unverified=true: {got}");

    // Even on a fresh bridge where the uninitialized latch has no value yet, requesting
    // imageFlip=false must NOT be silently dropped — it sends CENTER/mirror once and latches false.
    let r1 = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": false}),
        )
        .await
        .unwrap();
    assert_eq!(r1["value"], false);
    assert_eq!(r1["unverified"], true);
    let flips = api
        .calls()
        .iter()
        .filter(|call| matches!(call, FakeCall::Flip { .. }))
        .count();
    assert_eq!(
        flips, 1,
        "first legacy flip with on=false must not be dropped"
    );

    // Repeated identical set(false) skips the stateless toggle so it does not un-flip the camera.
    let r2 = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": false}),
        )
        .await
        .unwrap();
    assert_eq!(r2["value"], false);
    assert_eq!(r2["unverified"], true);
    let flips = api
        .calls()
        .iter()
        .filter(|call| matches!(call, FakeCall::Flip { .. }))
        .count();
    assert_eq!(flips, 1, "repeated set(false) must be skipped by latch");

    // Switching to true sends once; repeating true skips.
    c.call(
        m::SETTINGS_SET,
        json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true}),
    )
    .await
    .unwrap();
    c.call(
        m::SETTINGS_SET,
        json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true}),
    )
    .await
    .unwrap();
    let flips = api
        .calls()
        .iter()
        .filter(|call| matches!(call, FakeCall::Flip { .. }))
        .count();
    assert_eq!(flips, 2, "two identical set(true) = 1 send");

    // Switching back to false sends a third toggle.
    c.call(
        m::SETTINGS_SET,
        json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": false}),
    )
    .await
    .unwrap();
    let flips = api
        .calls()
        .iter()
        .filter(|call| matches!(call, FakeCall::Flip { .. }))
        .count();
    assert_eq!(flips, 3, "on -> off sends again");
}

#[tokio::test]
async fn legacy_get_image_flip_returns_latch_on_pagelist_error() {
    // Legacy-only camera: pagelist failure during settings.get(ImageFlip) returns the latch
    // with unverified: true instead of failing.
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    api.fail_optionals_once("2003");
    let got = c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap();
    assert_eq!(got["value"], false);
    assert_eq!(got["unverified"], true);

    c.call(
        m::SETTINGS_SET,
        json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": true}),
    )
    .await
    .unwrap();
    api.fail_optionals_once("2003");
    let got_after = c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap();
    assert_eq!(got_after["value"], true);
    assert_eq!(got_after["unverified"], true);

    // IoT-capable camera: pagelist failure during settings.get(ImageFlip) MUST return an error
    // (no fallback to an unverified latch).
    let mut fixture = FakeFixture::standard();
    let mut devices = camdeck_bridge_ezviz::api::fake::default_devices();
    devices[0].image_flip = true;
    devices[0].image_flip_iot = Some(true);
    fixture.devices = Some(devices);

    let iot_api = Arc::new(FakeApi::from_fixture(fixture));
    let (mut iot_c, _) = start(&iot_api);
    let iot_done = iot_c.sign_in().await;
    iot_c.connect(&iot_done).await;

    iot_api.fail_optionals_once("2003");
    let err = iot_c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap_err();
    assert_ne!(err.0, 0);
}

#[tokio::test]
async fn iot_image_flip_reverts_when_fresh_feature_info_drops_it() {
    let mut fixture = FakeFixture::standard();
    let mut devices = camdeck_bridge_ezviz::api::fake::default_devices();
    devices[0].image_flip = true;
    devices[0].image_flip_iot = Some(true);
    devices[0].image_flip_iot_target = Some(IotFeatureTarget {
        resource_id: "Video_1".into(),
        local_index: "1".into(),
    });
    fixture.devices = Some(devices);

    let api = Arc::new(FakeApi::from_fixture(fixture));
    let (mut c, _) = start(&api);
    let done = c.sign_in().await;
    c.connect(&done).await;

    // Verified IoT read initially.
    let initial = c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap();
    assert_eq!(initial["value"], true);
    assert!(initial.get("unverified").is_none(), "{initial}");

    // Fresh feature info no longer reports ImageFlip -> cached IoT state clears back to
    // non-IoT so reads report unverified and writes route to legacy Flip rather than staying
    // permanently stuck on IoT.
    api.clear_image_flip_iot("FAKE0000001");
    let after = c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap();
    assert_eq!(after["unverified"], true);

    // Even if a subsequent pagelist fails, the now-legacy camera falls back to its latch on get.
    api.fail_optionals_once("2003");
    let latched = c
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap();
    assert_eq!(latched["unverified"], true);

    // And a write toggles via legacy Flip (not SetImageFlipIot).
    let set_res = c
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": PTZ_CAM, "key": "imageFlip", "value": false}),
        )
        .await
        .unwrap();
    assert_eq!(set_res["value"], false);
    assert_eq!(set_res["unverified"], true);
    assert!(
        api.calls()
            .iter()
            .any(|call| matches!(call, FakeCall::Flip { .. })),
        "expected legacy Flip after fresh feature info dropped IoT ImageFlip: {:?}",
        api.calls()
    );
    assert!(
        !api.calls()
            .iter()
            .any(|call| matches!(call, FakeCall::SetImageFlipIot { .. })),
        "must not stay stuck on SetImageFlipIot after fresh feature info dropped it"
    );
}
