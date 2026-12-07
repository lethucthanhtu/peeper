//! End-to-end tests for the Imou bridge JSON-RPC protocol surface over duplex stream.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::sync::Arc;
use std::time::Duration;

use camdeck_bridge::proto::codes::{INVALID_PARAMS, NOT_SUPPORTED};
use camdeck_bridge::proto::framing::{read_frame, write_frame};
use camdeck_bridge::proto::message::{Id, Message};
use camdeck_bridge::proto::methods as m;
use camdeck_bridge_imou::api::CloudApi;
use camdeck_bridge_imou::api::fake::FakeApi;
use camdeck_bridge_imou::rpc::{ServeOpts, serve};
use serde_json::{Value, json};
use tokio::io::{BufReader, DuplexStream};
use tokio::task::JoinHandle;

const CRUISER_CAM: &str = "imou:9H03FA9PAZ5E821";
const CUE_CAM: &str = "imou:9H03FA9PAZ5E822";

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

    async fn initialize(&mut self) -> Value {
        self.call(
            m::INITIALIZE,
            json!({
                "protocolVersions": ["1.2"],
                "features": ["settings"],
                "dataDir": null
            }),
        )
        .await
        .expect("initialize succeeds")
    }

    async fn login_and_connect(&mut self) -> (String, Value) {
        let start = self
            .call(m::LOGIN_START, json!({"flow": "user_input"}))
            .await
            .expect("login.start succeeds");
        let login_id = start["loginId"].as_str().expect("loginId present");

        let submit = self
            .call(
                m::LOGIN_SUBMIT,
                json!({
                    "loginId": login_id,
                    "values": {
                        "appId": "fake-app-id",
                        "appSecret": { "secret": "fake-app-secret" }
                    }
                }),
            )
            .await
            .expect("login.submit succeeds");

        assert_eq!(submit["step"], "complete");
        let account_id = submit["accountId"].as_str().unwrap().to_string();
        let creds = submit["credentials"].clone();

        self.call(
            m::ACCOUNT_CONNECT,
            json!({
                "accountId": account_id,
                "credentials": creds
            }),
        )
        .await
        .expect("account.connect succeeds");

        let state1 = self.note(m::ACCOUNT_STATE).await;
        assert_eq!(state1["state"], "CONNECTING");
        let state2 = self.note(m::ACCOUNT_STATE).await;
        assert_eq!(state2["state"], "CONNECTED");

        (account_id, creds)
    }
}

#[tokio::test]
async fn full_lifecycle_and_settings_flow() {
    let api = Arc::new(FakeApi::standard());
    let (mut client, _server) = start(&api);

    let init = client.initialize().await;
    assert_eq!(init["protocolVersion"], "1.2");
    assert_eq!(init["bridge"]["id"], "imou");

    let (account_id, _creds) = client.login_and_connect().await;

    // List devices
    let dev_list = client
        .call(m::DEVICES_LIST, json!({"accountId": account_id}))
        .await
        .expect("devices.list succeeds");
    let devices = dev_list["devices"].as_array().expect("devices array");
    assert_eq!(devices.len(), 2);

    let cruiser = devices.iter().find(|d| d["id"] == CRUISER_CAM).unwrap();
    assert_eq!(cruiser["capabilities"]["ptz"]["continuous"], true);
    assert_eq!(cruiser["capabilities"]["privacy"], true);
    assert_eq!(cruiser["capabilities"]["siren"], true);
    assert!(
        !cruiser["capabilities"]["detectionSensitivity"]
            .as_bool()
            .unwrap_or(false)
    );
    assert_eq!(cruiser["capabilities"]["humanDetection"], true);
    assert_eq!(cruiser["capabilities"]["vehicleDetection"], true);
    assert_eq!(cruiser["capabilities"]["nightVision"], true);
    assert_eq!(
        cruiser["capabilities"]["nightVisionModes"],
        json!(["smart", "color", "ir", "off"])
    );
    let cue = devices.iter().find(|d| d["id"] == CUE_CAM).unwrap();
    for absent in [
        "detectionSensitivity",
        "humanDetection",
        "vehicleDetection",
        "nightVision",
    ] {
        assert!(
            !cue["capabilities"][absent].as_bool().unwrap_or(false),
            "{absent}"
        );
    }

    // Settings get: Privacy
    let get_priv = client
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": CRUISER_CAM, "key": "privacy"}),
        )
        .await
        .expect("settings.get privacy succeeds");
    assert_eq!(get_priv["key"], "privacy");
    assert_eq!(get_priv["value"], false);

    // Settings set: Privacy to true
    let set_priv = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "privacy", "value": true}),
        )
        .await
        .expect("settings.set privacy succeeds");
    assert_eq!(set_priv["value"], true);

    // Settings set: Siren to true
    let set_siren = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "siren", "value": true}),
        )
        .await
        .expect("settings.set siren succeeds");
    assert_eq!(set_siren["value"], true);

    // Settings set: Night vision mode to fullColor (canonicalizes to "color")
    let set_night = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "nightVision", "value": "fullColor"}),
        )
        .await
        .expect("settings.set nightVision succeeds");
    assert_eq!(set_night["value"], "color");

    // Settings set: Invalid night vision mode fails with INVALID_PARAMS (-32602)
    let bad_nv = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "nightVision", "value": "ultraviolet"}),
        )
        .await
        .unwrap_err();
    assert_eq!(bad_nv.0, INVALID_PARAMS);

    // Settings get/set: Human and vehicle detection round trip
    assert_eq!(
        client
            .call(
                m::SETTINGS_GET,
                json!({"deviceId": CRUISER_CAM, "key": "humanDetection"})
            )
            .await
            .unwrap()["value"],
        true
    );
    assert_eq!(
        client
            .call(
                m::SETTINGS_SET,
                json!({"deviceId": CRUISER_CAM, "key": "humanDetection", "value": false})
            )
            .await
            .unwrap()["value"],
        false
    );
    assert_eq!(
        client
            .call(
                m::SETTINGS_SET,
                json!({"deviceId": CRUISER_CAM, "key": "vehicleDetection", "value": true})
            )
            .await
            .unwrap()["value"],
        true
    );

    // Detection sensitivity is not supported on Imou
    let no_sens = client
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": CRUISER_CAM, "key": "detectionSensitivity"}),
        )
        .await
        .unwrap_err();
    assert_eq!(no_sens.0, NOT_SUPPORTED);

    // Settings set: Invalid value type fails with INVALID_PARAMS (-32602)
    let bad_type = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "privacy", "value": "invalid-string"}),
        )
        .await
        .unwrap_err();
    assert_eq!(bad_type.0, INVALID_PARAMS);

    // Settings get: Unsupported setting on fixed Cue cam fails with NOT_SUPPORTED (-32010)
    let unsupp = client
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": CUE_CAM, "key": "alarmLight"}),
        )
        .await
        .unwrap_err();
    assert_eq!(unsupp.0, NOT_SUPPORTED);

    // PTZ presets list
    let presets = client
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": CRUISER_CAM}))
        .await
        .expect("ptz.presets.list succeeds");
    assert_eq!(presets["presets"].as_array().unwrap().len(), 2);

    // PTZ presets goto
    client
        .call(
            m::PTZ_PRESETS_GOTO,
            json!({"deviceId": CRUISER_CAM, "presetId": "1"}),
        )
        .await
        .expect("ptz.presets.goto succeeds");

    // Events subscribe and list
    let sub = client
        .call(m::EVENTS_SUBSCRIBE, json!({"deviceIds": [], "kinds": []}))
        .await
        .expect("events.subscribe succeeds");
    let sub_id = sub["subscriptionId"].as_str().unwrap();

    let alarms = client
        .call(
            m::EVENTS_LIST,
            json!({"deviceId": CRUISER_CAM, "limit": 10}),
        )
        .await
        .expect("events.list succeeds");
    assert!(!alarms["alarms"].as_array().unwrap().is_empty());

    client
        .call(m::EVENTS_UNSUBSCRIBE, json!({"subscriptionId": sub_id}))
        .await
        .expect("events.unsubscribe succeeds");

    // Shutdown
    client
        .call(m::SHUTDOWN, Value::Null)
        .await
        .expect("shutdown succeeds");
}

#[tokio::test(start_paused = true)]
async fn siren_auto_stops_after_alarm_duration() {
    let api = Arc::new(FakeApi::standard());
    let (mut client, _server) = start(&api);
    client.initialize().await;
    let (_account_id, _creds) = client.login_and_connect().await;

    let get = json!({"deviceId": CRUISER_CAM, "key": "siren"});
    client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "siren", "value": true}),
        )
        .await
        .unwrap();
    assert_eq!(
        client.call(m::SETTINGS_GET, get.clone()).await.unwrap()["value"],
        true
    );

    tokio::time::advance(Duration::from_secs(15)).await;
    assert_eq!(
        client.call(m::SETTINGS_GET, get.clone()).await.unwrap()["value"],
        true
    );

    // Imou sirenStart uses duration=30 s; past 30 s the indicator expires to false.
    tokio::time::advance(Duration::from_secs(20)).await;
    assert_eq!(
        client.call(m::SETTINGS_GET, get).await.unwrap()["value"],
        false
    );
}

#[tokio::test]
async fn reboot_storage_and_status_led_round_trip() {
    let api = Arc::new(FakeApi::standard());
    let (mut client, _server) = start(&api);
    client.initialize().await;
    let (account_id, _creds) = client.login_and_connect().await;
    let list = client
        .call(m::DEVICES_LIST, json!({"accountId": account_id}))
        .await
        .expect("devices.list succeeds");
    let devices = list["devices"].as_array().unwrap();
    for d in devices {
        assert_eq!(d["capabilities"]["deviceSettings"]["reboot"], true, "{d}");
        assert_eq!(d["capabilities"]["deviceSettings"]["storage"], true, "{d}");
        assert_eq!(
            d["capabilities"]["deviceSettings"]["statusLed"], true,
            "{d}"
        );
    }

    let storage = client
        .call(m::DEVICE_STORAGE, json!({"deviceId": CRUISER_CAM}))
        .await
        .expect("device.storage succeeds");
    let card = &storage["cards"][0];
    assert_eq!(card["state"], "normal");
    assert_eq!(card["totalBytes"], 31_254_904_832_u64);
    assert_eq!(card["freeBytes"], 3_701_145_600_u64);

    let empty = client
        .call(m::DEVICE_STORAGE, json!({"deviceId": CUE_CAM}))
        .await
        .expect("device.storage on the Cue succeeds");
    assert_eq!(empty["cards"][0]["state"], "absent");

    client
        .call(m::DEVICE_REBOOT, json!({"deviceId": CRUISER_CAM}))
        .await
        .expect("device.reboot succeeds");
    assert_eq!(api.reboots(), vec!["9H03FA9PAZ5E821".to_string()]);

    let led = client
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": CRUISER_CAM, "key": "statusLed"}),
        )
        .await
        .expect("statusLed get succeeds");
    assert_eq!(led["value"], true);
    let off = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "statusLed", "value": false}),
        )
        .await
        .expect("statusLed set succeeds");
    assert_eq!(off["value"], false);

    assert!(
        client
            .call(m::DEVICE_REBOOT, json!({"deviceId": "imou:NOPE"}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn ptz_point_is_not_supported_and_unflagged() {
    let api = Arc::new(FakeApi::standard());
    let (mut client, _server) = start(&api);
    let init = client.initialize().await;
    assert_ne!(init["capabilities"]["ptz"]["tapToPoint"], true);
    let (account_id, _creds) = client.login_and_connect().await;
    let list = client
        .call(m::DEVICES_LIST, json!({"accountId": account_id}))
        .await
        .expect("devices.list succeeds");
    let cruiser = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == CRUISER_CAM)
        .expect("Cruiser listed");
    assert_ne!(cruiser["capabilities"]["ptz"]["tapToPoint"], true);

    let (code, _) = client
        .call(
            m::PTZ_POINT,
            json!({"deviceId": CRUISER_CAM, "x": 0.5, "y": 0.5}),
        )
        .await
        .unwrap_err();
    assert_eq!(code, camdeck_bridge::proto::codes::NOT_SUPPORTED);
}

#[tokio::test]
async fn cloud_recordings_are_listed_but_not_played() {
    let api = Arc::new(FakeApi::standard());
    let (mut client, _server) = start(&api);
    let init = client.initialize().await;
    assert_eq!(init["capabilities"]["playback"]["cloud"], true);
    let (account_id, _creds) = client.login_and_connect().await;
    let list = client
        .call(m::DEVICES_LIST, json!({"accountId": account_id}))
        .await
        .expect("devices.list succeeds");
    let caps = |id: &str| {
        list["devices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"] == id)
            .expect("listed")["capabilities"]
            .clone()
    };
    assert_eq!(caps(CRUISER_CAM)["playback"]["cloud"], true);
    assert_eq!(caps(CUE_CAM)["playback"]["cloud"], false);
    // No SD playback to remux, so no clip export.
    assert_ne!(caps(CRUISER_CAM)["clipExport"], true);

    let range = |id: &str, source: &str| {
        json!({"deviceId": id, "source": source,
               "from": "2025-01-01T00:00:00Z", "to": "2025-01-01T01:00:00Z"})
    };
    let got = client
        .call(m::PLAYBACK_LIST, range(CRUISER_CAM, "cloud"))
        .await
        .expect("cloud list");
    assert_eq!(
        got,
        json!({"segments": [
            {"from": "2025-01-01T00:10:00Z", "to": "2025-01-01T00:10:30Z"},
            {"from": "2025-01-01T00:40:00Z", "to": "2025-01-01T00:41:00Z"},
        ]})
    );
    for params in [range(CRUISER_CAM, "sd"), range(CUE_CAM, "cloud")] {
        let (code, _) = client.call(m::PLAYBACK_LIST, params).await.unwrap_err();
        assert_eq!(code, NOT_SUPPORTED);
    }
    let (code, _) = client
        .call(m::PLAYBACK_LIST, range(CRUISER_CAM, "tape"))
        .await
        .unwrap_err();
    assert_eq!(code, INVALID_PARAMS);
    let (code, _) = client
        .call(m::PLAYBACK_OPEN, range(CRUISER_CAM, "cloud"))
        .await
        .unwrap_err();
    assert_eq!(code, NOT_SUPPORTED);
}

#[tokio::test]
async fn image_flip_round_trip_and_unsupported_refusal() {
    let api = Arc::new(FakeApi::standard());
    let (mut client, _server) = start(&api);

    let init = client.initialize().await;
    assert_eq!(init["capabilities"]["imageFlip"], true);

    let (account_id, _creds) = client.login_and_connect().await;
    let list = client
        .call(m::DEVICES_LIST, json!({"accountId": account_id}))
        .await
        .expect("devices.list succeeds");
    let devices = list["devices"].as_array().unwrap();

    let cruiser = devices.iter().find(|d| d["id"] == CRUISER_CAM).unwrap();
    let cue = devices.iter().find(|d| d["id"] == CUE_CAM).unwrap();
    assert_eq!(cruiser["capabilities"]["imageFlip"], true);
    assert!(!cue["capabilities"]["imageFlip"].as_bool().unwrap_or(false));

    // Round-trip on the FrameReverse-capable Cruiser.
    let initial = client
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": CRUISER_CAM, "key": "imageFlip"}),
        )
        .await
        .expect("settings.get imageFlip succeeds");
    assert_eq!(initial["key"], "imageFlip");
    assert_eq!(initial["value"], false);

    let flipped = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "imageFlip", "value": true}),
        )
        .await
        .expect("settings.set imageFlip=true succeeds");
    assert_eq!(flipped["key"], "imageFlip");
    assert_eq!(flipped["value"], true);

    assert_eq!(
        client
            .call(
                m::SETTINGS_GET,
                json!({"deviceId": CRUISER_CAM, "key": "imageFlip"}),
            )
            .await
            .unwrap()["value"],
        true
    );

    let upright = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "imageFlip", "value": false}),
        )
        .await
        .expect("settings.set imageFlip=false succeeds");
    assert_eq!(upright["value"], false);

    assert_eq!(
        client
            .call(
                m::SETTINGS_GET,
                json!({"deviceId": CRUISER_CAM, "key": "imageFlip"}),
            )
            .await
            .unwrap()["value"],
        false
    );

    // Wrong value type fails with INVALID_PARAMS (-32602).
    let (code, _) = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CRUISER_CAM, "key": "imageFlip", "value": "reverse"}),
        )
        .await
        .unwrap_err();
    assert_eq!(code, INVALID_PARAMS);

    // Incapable Cue rejects both get and set with NOT_SUPPORTED (-32010).
    let (get_code, _) = client
        .call(
            m::SETTINGS_GET,
            json!({"deviceId": CUE_CAM, "key": "imageFlip"}),
        )
        .await
        .unwrap_err();
    assert_eq!(get_code, NOT_SUPPORTED);

    let (set_code, _) = client
        .call(
            m::SETTINGS_SET,
            json!({"deviceId": CUE_CAM, "key": "imageFlip", "value": true}),
        )
        .await
        .unwrap_err();
    assert_eq!(set_code, NOT_SUPPORTED);
}

#[tokio::test]
async fn presets_set_rename_and_remove_flow() {
    let api = Arc::new(FakeApi::standard());
    let (mut client, _server) = start(&api);
    client.initialize().await;
    let (_account_id, _creds) = client.login_and_connect().await;

    // Create a new preset with an explicit name.
    let created = client
        .call(
            m::PTZ_PRESETS_SET,
            json!({"deviceId": CRUISER_CAM, "name": "  Garden  "}),
        )
        .await
        .expect("ptz.presets.set succeeds");
    assert_eq!(created, json!({"presetId": "3"}));

    // Create another preset with a blank name -> falls back to "Preset".
    let default_named = client
        .call(
            m::PTZ_PRESETS_SET,
            json!({"deviceId": CRUISER_CAM, "name": "   "}),
        )
        .await
        .expect("ptz.presets.set with blank name succeeds");
    assert_eq!(default_named, json!({"presetId": "4"}));

    // A second blank name must not collide with the first generated one.
    let second_default = client
        .call(
            m::PTZ_PRESETS_SET,
            json!({"deviceId": CRUISER_CAM, "name": ""}),
        )
        .await
        .expect("a second blank-name save succeeds");
    assert_eq!(second_default, json!({"presetId": "5"}));

    let list = client
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": CRUISER_CAM}))
        .await
        .expect("ptz.presets.list succeeds");
    assert_eq!(
        list["presets"],
        json!([
            {"id": "1", "name": "Front Gate"},
            {"id": "2", "name": "Driveway"},
            {"id": "3", "name": "Garden"},
            {"id": "4", "name": "Preset"}
            ,{"id": "5", "name": "Preset 2"}
        ])
    );

    // Rename preset 3.
    let renamed = client
        .call(
            m::PTZ_PRESETS_RENAME,
            json!({"deviceId": CRUISER_CAM, "presetId": "3", "name": "Backyard"}),
        )
        .await
        .expect("ptz.presets.rename succeeds");
    assert!(renamed.is_null());

    // Remove the two generated presets.
    for id in ["4", "5"] {
        let removed = client
            .call(
                m::PTZ_PRESETS_REMOVE,
                json!({"deviceId": CRUISER_CAM, "presetId": id}),
            )
            .await
            .expect("ptz.presets.remove succeeds");
        assert!(removed.is_null());
    }

    let list = client
        .call(m::PTZ_PRESETS_LIST, json!({"deviceId": CRUISER_CAM}))
        .await
        .expect("ptz.presets.list succeeds");
    assert_eq!(
        list["presets"],
        json!([
            {"id": "1", "name": "Front Gate"},
            {"id": "2", "name": "Driveway"},
            {"id": "3", "name": "Backyard"}
        ])
    );

    // Validation errors: non-numeric presetId and empty name.
    assert_eq!(
        client
            .call(
                m::PTZ_PRESETS_RENAME,
                json!({"deviceId": CRUISER_CAM, "presetId": "abc", "name": "New"}),
            )
            .await
            .unwrap_err()
            .0,
        INVALID_PARAMS
    );
    assert_eq!(
        client
            .call(
                m::PTZ_PRESETS_RENAME,
                json!({"deviceId": CRUISER_CAM, "presetId": "1", "name": "   "}),
            )
            .await
            .unwrap_err()
            .0,
        INVALID_PARAMS
    );
    assert_eq!(
        client
            .call(
                m::PTZ_PRESETS_REMOVE,
                json!({"deviceId": CRUISER_CAM, "presetId": "abc"}),
            )
            .await
            .unwrap_err()
            .0,
        INVALID_PARAMS
    );

    // Fixed camera without presets returns NOT_SUPPORTED for all three.
    assert_eq!(
        client
            .call(
                m::PTZ_PRESETS_SET,
                json!({"deviceId": CUE_CAM, "name": "Nope"}),
            )
            .await
            .unwrap_err()
            .0,
        NOT_SUPPORTED
    );
    assert_eq!(
        client
            .call(
                m::PTZ_PRESETS_RENAME,
                json!({"deviceId": CUE_CAM, "presetId": "1", "name": "Nope"}),
            )
            .await
            .unwrap_err()
            .0,
        NOT_SUPPORTED
    );
    assert_eq!(
        client
            .call(
                m::PTZ_PRESETS_REMOVE,
                json!({"deviceId": CUE_CAM, "presetId": "1"}),
            )
            .await
            .unwrap_err()
            .0,
        NOT_SUPPORTED
    );
}
