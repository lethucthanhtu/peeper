//! The PTZ safety rules, end to end: a camera must never keep moving after the caller
//! is gone. Real time, short timeouts. Fake credentials only.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::sync::Arc;
use std::time::Duration;

use camdeck_bridge::proto::codes::NOT_SUPPORTED;
use camdeck_bridge::proto::framing::{read_frame, write_frame};
use camdeck_bridge::proto::message::{Id, Message};
use camdeck_bridge::proto::methods as m;
use camdeck_bridge_ezviz::api::fake::{FakeApi, FakeFixture};
use camdeck_bridge_ezviz::api::{CloudApi, PtzAction, PtzDirection};
use camdeck_bridge_ezviz::rpc::{ServeOpts, serve};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader, DuplexStream};
use tokio::task::JoinHandle;

const PTZ_CAM: &str = "ezviz:FAKE0000001";
const FIXED_CAM: &str = "ezviz:FAKE0000002";

use PtzAction::{Start, Stop};
use PtzDirection::{Right, Up};

struct Client {
    w: DuplexStream,
    r: BufReader<DuplexStream>,
    next: i64,
    notes: Vec<(String, Value)>,
}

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
    async fn read_msg(&mut self) -> Message {
        let frame = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut self.r))
            .await
            .expect("timed out waiting for the bridge")
            .expect("readable frame")
            .expect("the bridge closed its output");
        Message::parse(&frame).expect("the bridge sent a valid message")
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, (i32, String)> {
        self.next += 1;
        let id = self.next;
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        write_frame(&mut self.w, body.to_string().as_bytes())
            .await
            .expect("write to the bridge");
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

    /// Signs in and connects the fake account.
    async fn connect(&mut self) {
        let start = self
            .call(m::LOGIN_START, json!({"flow": "user_input"}))
            .await
            .expect("login.start");
        let done = self
            .call(
                m::LOGIN_SUBMIT,
                json!({
                    "loginId": start["loginId"],
                    "values": {
                        "account": "fake-user",
                        "password": {"secret": "FAKE-PASSWORD"},
                        "region": ""
                    }
                }),
            )
            .await
            .expect("login.submit");
        self.call(
            m::ACCOUNT_CONNECT,
            json!({"accountId": done["accountId"], "credentials": done["credentials"]}),
        )
        .await
        .expect("account.connect");
        // The first device fetch is part of connecting; CONNECTED follows it.
        loop {
            if let Some(i) = self
                .notes
                .iter()
                .position(|(n, p)| n == m::ACCOUNT_STATE && p["state"] == "CONNECTED")
            {
                self.notes.remove(i);
                break;
            }
            match self.read_msg().await {
                Message::Notification { method, params } => {
                    self.notes.push((method, params.unwrap_or(Value::Null)));
                }
                other => panic!("unexpected message: {other:?}"),
            }
        }
    }

    async fn mv(&mut self, pan: f64, tilt: f64, timeout_ms: u64) {
        self.call(
            m::PTZ_MOVE,
            json!({"deviceId": PTZ_CAM, "pan": pan, "tilt": tilt, "timeoutMs": timeout_ms}),
        )
        .await
        .expect("ptz.move");
    }

    async fn stop(&mut self) {
        self.call(m::PTZ_STOP, json!({"deviceId": PTZ_CAM}))
            .await
            .expect("ptz.stop");
    }
}

async fn connected() -> (Arc<FakeApi>, Client, JoinHandle<()>) {
    let api = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
    let (mut c, handle) = start(&api);
    c.connect().await;
    (api, c, handle)
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[tokio::test]
async fn move_then_timeout_sends_stop() {
    let (api, mut c, _h) = connected().await;
    c.mv(1.0, 0.0, 300).await;
    assert_eq!(api.ptz_calls(), [(Start, Right, 10)]);
    tokio::time::sleep(ms(700)).await;
    assert_eq!(api.ptz_calls(), [(Start, Right, 10), (Stop, Right, 10)]);
}

#[tokio::test]
async fn repeated_move_same_direction_sends_one_start() {
    let (api, mut c, _h) = connected().await;
    for _ in 0..3 {
        c.mv(1.0, 0.0, 300).await;
        tokio::time::sleep(ms(100)).await;
    }
    // About 300 ms in, three moves, each re-armed the timer: one START and no STOP yet.
    assert_eq!(api.ptz_calls(), [(Start, Right, 10)]);
    tokio::time::sleep(ms(700)).await;
    assert_eq!(api.ptz_calls(), [(Start, Right, 10), (Stop, Right, 10)]);
}

#[tokio::test]
async fn direction_change_stops_old_direction_first() {
    let (api, mut c, _h) = connected().await;
    c.mv(1.0, 0.0, 10_000).await;
    c.mv(0.0, 1.0, 10_000).await;
    assert_eq!(
        api.ptz_calls(),
        [(Start, Right, 10), (Stop, Right, 10), (Start, Up, 10)]
    );
    c.stop().await;
    assert_eq!(
        api.ptz_calls(),
        [
            (Start, Right, 10),
            (Stop, Right, 10),
            (Start, Up, 10),
            (Stop, Up, 10)
        ]
    );
    // The pending timers find nothing left to stop.
    tokio::time::sleep(ms(200)).await;
    assert_eq!(api.ptz_calls().len(), 4);
}

#[tokio::test]
async fn zero_velocity_move_is_a_stop() {
    let (api, mut c, _h) = connected().await;
    c.mv(1.0, 0.0, 10_000).await;
    c.mv(0.0, 0.0, 10_000).await;
    assert_eq!(api.ptz_calls(), [(Start, Right, 10), (Stop, Right, 10)]);
}

#[tokio::test]
async fn stop_on_eof() {
    let (api, mut c, handle) = connected().await;
    c.mv(1.0, 0.0, 10_000).await;
    assert_eq!(api.ptz_calls(), [(Start, Right, 10)]);
    c.w.shutdown().await.expect("close the bridge's input");
    tokio::time::timeout(Duration::from_secs(3), handle)
        .await
        .expect("serve returns after EOF")
        .expect("serve does not panic");
    assert_eq!(api.ptz_calls(), [(Start, Right, 10), (Stop, Right, 10)]);
}

#[tokio::test]
async fn stop_on_shutdown_and_exit() {
    let (api, mut c, handle) = connected().await;
    c.mv(0.0, -1.0, 10_000).await;
    c.call(m::SHUTDOWN, json!({})).await.expect("shutdown");
    let calls = api.ptz_calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[1].0, Stop);

    let exit = json!({"jsonrpc": "2.0", "method": m::EXIT});
    write_frame(&mut c.w, exit.to_string().as_bytes())
        .await
        .expect("write exit");
    tokio::time::timeout(Duration::from_secs(3), handle)
        .await
        .expect("serve returns after exit")
        .expect("serve does not panic");
    // Nothing is stopped twice.
    assert_eq!(api.ptz_calls().len(), 2);
}

#[tokio::test]
async fn speed_mapping() {
    let (api, mut c, _h) = connected().await;
    for pan in [0.5, 0.01, 1.0] {
        c.mv(pan, 0.0, 10_000).await;
        c.stop().await;
    }
    let speeds: Vec<u8> = api
        .ptz_calls()
        .iter()
        .filter(|(a, _, _)| *a == Start)
        .map(|(_, _, s)| *s)
        .collect();
    assert_eq!(speeds, [6, 1, 10]);
}

#[tokio::test]
async fn timeout_is_clamped_to_a_minimum() {
    let (api, mut c, _h) = connected().await;
    // 1 ms is clamped up to 100 ms: the camera is still moving right after the call.
    c.mv(1.0, 0.0, 1).await;
    assert_eq!(api.ptz_calls(), [(Start, Right, 10)]);
    tokio::time::sleep(ms(600)).await;
    assert_eq!(api.ptz_calls(), [(Start, Right, 10), (Stop, Right, 10)]);
}

#[tokio::test]
async fn ptz_on_a_fixed_camera_is_not_supported() {
    let (api, mut c, _h) = connected().await;
    let before = api.calls().len();
    let err = c
        .call(
            m::PTZ_MOVE,
            json!({"deviceId": FIXED_CAM, "pan": 1.0, "tilt": 0.0}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.0, NOT_SUPPORTED);
    let err = c
        .call(m::PTZ_STOP, json!({"deviceId": FIXED_CAM}))
        .await
        .unwrap_err();
    assert_eq!(err.0, NOT_SUPPORTED);
    assert_eq!(
        api.calls().len(),
        before,
        "no cloud call for a fixed camera"
    );
}
