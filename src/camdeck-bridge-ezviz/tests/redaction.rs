//! No secret (password, sms code, session id, refresh session id) may reach a log line,
//! an error message or a Debug string. The sentinels below are fake.

use std::sync::Arc;
use std::time::Duration;

use camdeck_bridge::proto::framing::{read_frame, write_frame};
use camdeck_bridge::proto::message::{Id, Message};
use camdeck_bridge::proto::methods as m;
use camdeck_bridge_ezviz::api::fake::{FakeApi, FakeFixture};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, LoginOutcome, LoginRequest};
use camdeck_bridge_ezviz::log::{start_capture, take_captured};
use camdeck_bridge_ezviz::rpc::{ServeOpts, serve};
use camdeck_bridge_ezviz::session::rpc_err;
use secrecy::SecretString;
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader, DuplexStream};

const PASSWORD: &str = "SENTINEL-7f3a9c-DO-NOT-LEAK";
const SMS_CODE: &str = "SENTINEL-SMS-41d8e0";
const WRONG_PASSWORD: &str = "SENTINEL-WRONG-PASSWORD-5b21";
const WRONG_SMS: &str = "SENTINEL-WRONG-SMS-9c07";
const PTZ_CAM: &str = "ezviz:FAKE0000001";

fn sentinel_fixture() -> FakeFixture {
    let text = json!({
        "accountId": "",
        "fields": {"account": "fake-user", "password": PASSWORD, "region": ""},
        "mfa": true,
        "smsCode": SMS_CODE
    })
    .to_string();
    FakeFixture::from_json(&text).expect("fixture parses")
}

fn login_request(password: &str, sms: Option<&str>) -> LoginRequest {
    LoginRequest {
        account: "fake-user".into(),
        password: SecretString::from(password.to_string()),
        region: None,
        sms_code: sms.map(|c| SecretString::from(c.to_string())),
        image_code: None,
        feature_code: "FAKE-FEATURE-CODE".into(),
    }
}

struct Wire {
    w: DuplexStream,
    r: BufReader<DuplexStream>,
    next: i64,
    /// Every frame the bridge sent, as text.
    raw: Vec<String>,
}

impl Wire {
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, (i32, String)> {
        self.next += 1;
        let id = self.next;
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        write_frame(&mut self.w, body.to_string().as_bytes())
            .await
            .expect("write");
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut self.r))
                .await
                .expect("timed out")
                .expect("frame")
                .expect("open");
            self.raw.push(String::from_utf8_lossy(&frame).into_owned());
            match Message::parse(&frame).expect("valid message") {
                Message::Response {
                    id: Id::Num(n),
                    result,
                } if n == id => return Ok(result),
                Message::ErrorResponse {
                    id: Id::Num(n),
                    error,
                } if n == id => return Err((error.code, error.message)),
                _ => {}
            }
        }
    }
}

#[tokio::test]
async fn login_flow_does_not_leak_secret() {
    // The log sink is process-global: this is the only test in this binary that uses it.
    start_capture();

    let api = Arc::new(FakeApi::from_fixture(sentinel_fixture()));
    let dyn_api: Arc<dyn CloudApi> = api.clone();
    let (c2s_w, s_r) = tokio::io::duplex(1 << 16);
    let (s_w, s2c_r) = tokio::io::duplex(1 << 16);
    let server = tokio::spawn(serve(s_r, s_w, dyn_api, ServeOpts::default()));
    let mut wire = Wire {
        w: c2s_w,
        r: BufReader::new(s2c_r),
        next: 0,
        raw: Vec::new(),
    };

    let start = wire
        .call(m::LOGIN_START, json!({"flow": "user_input"}))
        .await
        .expect("login.start");
    let login_id = start["loginId"].clone();

    // Wrong password, then the right one (which asks for the code), wrong code, right code.
    let step = wire
        .call(
            m::LOGIN_SUBMIT,
            json!({"loginId": login_id, "values": {
            "account": "fake-user", "password": {"secret": WRONG_PASSWORD}, "region": ""}}),
        )
        .await
        .expect("wrong password re-prompts");
    assert!(step["error"].is_string());
    let step = wire
        .call(
            m::LOGIN_SUBMIT,
            json!({"loginId": login_id, "values": {
            "account": "fake-user", "password": {"secret": PASSWORD}, "region": ""}}),
        )
        .await
        .expect("password step");
    assert_eq!(step["fields"][0]["name"], "smsCode");
    let step = wire
        .call(
            m::LOGIN_SUBMIT,
            json!({"loginId": login_id, "values": {"smsCode": {"secret": WRONG_SMS}}}),
        )
        .await
        .expect("wrong code re-prompts");
    assert!(step["error"].is_string());
    let done = wire
        .call(
            m::LOGIN_SUBMIT,
            json!({"loginId": login_id, "values": {"smsCode": {"secret": SMS_CODE}}}),
        )
        .await
        .expect("code step");
    assert_eq!(done["step"], "complete");
    let session_secrets: Vec<String> = ["sessionId", "refreshSessionId"]
        .iter()
        .map(|k| {
            done["credentials"][k]["secret"]
                .as_str()
                .expect("credential secret")
                .to_string()
        })
        .collect();

    // Connect, list, move, presets.
    wire.call(
        m::ACCOUNT_CONNECT,
        json!({"accountId": done["accountId"], "credentials": done["credentials"]}),
    )
    .await
    .expect("connect");
    wire.call(m::DEVICES_LIST, json!({}))
        .await
        .expect("devices");
    wire.call(
        m::PTZ_MOVE,
        json!({"deviceId": PTZ_CAM, "pan": 1.0, "tilt": 0.0, "timeoutMs": 100}),
    )
    .await
    .expect("move");
    wire.call(m::PTZ_PRESETS_LIST, json!({"deviceId": PTZ_CAM}))
        .await
        .expect("presets");
    tokio::time::sleep(Duration::from_millis(300)).await;

    // A malformed submit: the error must not echo the secret it carried.
    let err = wire
        .call(
            m::LOGIN_SUBMIT,
            json!({"loginId": 5, "values": {"password": {"secret": PASSWORD}}}),
        )
        .await
        .unwrap_err();
    assert!(!err.1.contains(PASSWORD), "error echoed the password");
    // And a typed-wrong field that holds a secret.
    let err = wire
        .call(
            m::LOGIN_SUBMIT,
            json!({"loginId": login_id, "values": {"smsCode": PASSWORD}}),
        )
        .await;
    if let Err((_, message)) = &err {
        assert!(!message.contains(PASSWORD), "error echoed the password");
    }

    wire.w.shutdown().await.expect("close input");
    tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .expect("serve returns")
        .expect("serve does not panic");

    let lines = take_captured();
    assert!(
        !lines.is_empty(),
        "the bridge logged nothing; is capture wired?"
    );
    let forbidden: Vec<&str> = [PASSWORD, SMS_CODE, WRONG_PASSWORD, WRONG_SMS]
        .into_iter()
        .chain(session_secrets.iter().map(String::as_str))
        .collect();
    for line in &lines {
        for secret in &forbidden {
            assert!(!line.contains(secret), "a log line leaked a secret: {line}");
        }
    }
    // Nothing the bridge sent back repeats what the user typed.
    for frame in &wire.raw {
        for secret in [PASSWORD, SMS_CODE, WRONG_PASSWORD, WRONG_SMS] {
            assert!(!frame.contains(secret), "a reply echoed a typed secret");
        }
    }
}

#[tokio::test]
async fn session_and_request_debug_do_not_leak_secret() {
    let req = login_request(PASSWORD, Some(SMS_CODE));
    let text = format!("{req:?}");
    assert!(!text.contains(PASSWORD));
    assert!(!text.contains(SMS_CODE));
    assert!(!text.contains("FAKE-FEATURE-CODE"), "{text}");
    assert!(!text.contains("fake-user"), "{text}");

    let api = FakeApi::from_fixture(sentinel_fixture());
    let outcome = api
        .login(&login_request(PASSWORD, Some(SMS_CODE)))
        .await
        .expect("login succeeds");
    let LoginOutcome::Session(session) = outcome else {
        panic!("expected a session");
    };
    let text = format!("{session:?}");
    assert!(!text.contains("fake-sid-"), "{text}");
    assert!(!text.contains("fake-rsid-"), "{text}");
    assert!(!text.contains("FAKE-FEATURE-CODE"), "{text}");
}

#[tokio::test]
async fn api_errors_do_not_leak_secret() {
    let api = FakeApi::from_fixture(sentinel_fixture());

    let bad_password = api
        .login(&login_request(WRONG_PASSWORD, None))
        .await
        .expect_err("wrong password is rejected");
    let bad_code = api
        .login(&login_request(PASSWORD, Some(WRONG_SMS)))
        .await
        .expect_err("wrong code is rejected");

    for err in [&bad_password, &bad_code] {
        let texts = [
            err.to_string(),
            format!("{err:?}"),
            rpc_err(err).message,
            format!("{:?}", rpc_err(err)),
        ];
        for text in texts {
            for secret in [PASSWORD, SMS_CODE, WRONG_PASSWORD, WRONG_SMS] {
                assert!(!text.contains(secret), "{text}");
            }
        }
    }
    assert!(matches!(bad_password, ApiError::Auth));
}
