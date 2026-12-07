//! JSON Schema generation for camdeck-bridge/1.
//!
//! The schema is draft 2020-12. Its root accepts any one message envelope (bp §3). `$defs`
//! holds every params and result type, and the `x-camdeck-methods` extension maps each
//! method name to its kind, direction and params/result schemas, so a conformance checker
//! can validate a call by method name.

use schemars::JsonSchema;
use schemars::generate::{SchemaGenerator, SchemaSettings};
use serde_json::{Map, Value, json};

use crate::proto::message::{Id, RpcError, envelope_schemas};
use crate::proto::methods::*;

const CORE_TO_BRIDGE: &str = "core->bridge";
const BRIDGE_TO_CORE: &str = "bridge->core";

fn request<P: JsonSchema, R: JsonSchema>(g: &mut SchemaGenerator) -> Value {
    json!({
        "kind": "request",
        "direction": CORE_TO_BRIDGE,
        "params": g.subschema_for::<P>().to_value(),
        "result": g.subschema_for::<R>().to_value(),
    })
}

fn notification<P: JsonSchema>(g: &mut SchemaGenerator, direction: &str) -> Value {
    json!({
        "kind": "notification",
        "direction": direction,
        "params": g.subschema_for::<P>().to_value(),
    })
}

/// The camdeck-bridge/1 JSON Schema, pretty-printed with keys sorted and a trailing newline.
pub fn schema_json() -> String {
    let mut g = SchemaSettings::draft2020_12().into_generator();
    let id_ref = g.subschema_for::<Id>().to_value();
    let error_ref = g.subschema_for::<RpcError>().to_value();
    g.subschema_for::<IncompatibleData>();

    let methods: Vec<(&str, Value)> = vec![
        (
            INITIALIZE,
            request::<InitializeParams, InitializeResult>(&mut g),
        ),
        (INITIALIZED, notification::<Value>(&mut g, CORE_TO_BRIDGE)),
        (SHUTDOWN, request::<Value, ()>(&mut g)),
        (EXIT, notification::<Value>(&mut g, CORE_TO_BRIDGE)),
        (PING, request::<Empty, Empty>(&mut g)),
        (LOGIN_START, request::<LoginStartParams, LoginStep>(&mut g)),
        (
            LOGIN_SUBMIT,
            request::<LoginSubmitParams, LoginStep>(&mut g),
        ),
        (LOGIN_CANCEL, request::<LoginCancelParams, ()>(&mut g)),
        (ACCOUNT_CONNECT, request::<AccountConnectParams, ()>(&mut g)),
        (ACCOUNT_DISCONNECT, request::<AccountIdParams, ()>(&mut g)),
        (ACCOUNT_LOGOUT, request::<AccountIdParams, ()>(&mut g)),
        (
            ACCOUNT_STATE,
            notification::<AccountState>(&mut g, BRIDGE_TO_CORE),
        ),
        (
            ACCOUNT_CREDENTIALS_UPDATED,
            notification::<CredentialsUpdated>(&mut g, BRIDGE_TO_CORE),
        ),
        (
            DEVICES_LIST,
            request::<DevicesListParams, DevicesList>(&mut g),
        ),
        (
            DEVICES_CHANGED,
            notification::<DevicesChanged>(&mut g, BRIDGE_TO_CORE),
        ),
        (
            STREAM_OPEN,
            request::<StreamOpenParams, StreamOpenResult>(&mut g),
        ),
        (STREAM_CLOSE, request::<SessionParams, ()>(&mut g)),
        (
            STREAM_KEEPALIVE,
            request::<SessionParams, KeepaliveResult>(&mut g),
        ),
        (
            STREAM_ENDED,
            notification::<StreamEnded>(&mut g, BRIDGE_TO_CORE),
        ),
        (PTZ_MOVE, request::<PtzMoveParams, ()>(&mut g)),
        (PTZ_STOP, request::<DeviceIdParams, ()>(&mut g)),
        (PTZ_POINT, request::<PtzPointParams, ()>(&mut g)),
        (
            PTZ_PRESETS_LIST,
            request::<DeviceIdParams, PresetsList>(&mut g),
        ),
        (PTZ_PRESETS_GOTO, request::<PresetGoto, ()>(&mut g)),
        (
            PTZ_PRESETS_SET,
            request::<PresetSetParams, PresetSetResult>(&mut g),
        ),
        (PTZ_PRESETS_REMOVE, request::<PresetGoto, ()>(&mut g)),
        (
            PTZ_PRESETS_RENAME,
            request::<PresetRenameParams, ()>(&mut g),
        ),
        (
            SNAPSHOT_GET,
            request::<SnapshotGetParams, SnapshotGetResult>(&mut g),
        ),
        (
            EVENTS_SUBSCRIBE,
            request::<EventsSubscribeParams, SubscriptionParams>(&mut g),
        ),
        (
            EVENTS_UNSUBSCRIBE,
            request::<EventsUnsubscribeParams, ()>(&mut g),
        ),
        (
            EVENTS_LIST,
            request::<EventsListParams, EventsListResult>(&mut g),
        ),
        (
            EVENTS_PICTURE,
            request::<EventsPictureParams, SnapshotGetResult>(&mut g),
        ),
        (
            EVENT_ALARM,
            notification::<EventAlarm>(&mut g, BRIDGE_TO_CORE),
        ),
        (AUDIO_TALK_OPEN, request::<Value, Value>(&mut g)),
        (
            PLAYBACK_LIST,
            request::<PlaybackListParams, PlaybackListResult>(&mut g),
        ),
        (
            PLAYBACK_OPEN,
            request::<PlaybackOpenParams, StreamOpenResult>(&mut g),
        ),
        (
            SETTINGS_GET,
            request::<SettingsGetParams, SettingResult>(&mut g),
        ),
        (
            SETTINGS_SET,
            request::<SettingsSetParams, SettingResult>(&mut g),
        ),
        (DEVICE_REBOOT, request::<DeviceIdParams, Empty>(&mut g)),
        (
            DEVICE_STORAGE,
            request::<DeviceIdParams, StorageResult>(&mut g),
        ),
        (
            FAKE_PTZ_STATE,
            notification::<FakePtzState>(&mut g, BRIDGE_TO_CORE),
        ),
    ];

    let mut defs = g.take_definitions(true);
    defs.extend(envelope_schemas(&id_ref, &error_ref));

    let root = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "camdeck-bridge/1",
        "description": "One camdeck-bridge/1 JSON-RPC 2.0 message (no batches).",
        "anyOf": [
            { "$ref": "#/$defs/Request" },
            { "$ref": "#/$defs/Notification" },
            { "$ref": "#/$defs/Response" },
            { "$ref": "#/$defs/ErrorResponse" },
        ],
        "$defs": Value::Object(defs),
        "x-camdeck-methods": Value::Object(methods.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()),
    });
    #[allow(clippy::expect_used, reason = "a serde_json Value always serializes")]
    let mut out = serde_json::to_string_pretty(&sorted(root)).expect("schema serializes");
    out.push('\n');
    out
}

/// Rebuilds every object with its keys in sorted order, so the output does not depend on
/// whether `serde_json/preserve_order` is enabled.
fn sorted(v: Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k, sorted(v)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_is_not_stale() {
        let committed = include_str!("../../schema/camdeck-bridge-1.schema.json");
        assert_eq!(
            committed.replace("\r\n", "\n"),
            schema_json(),
            "run: cargo run -p camdeck-bridge --features schema-gen --bin gen-schema"
        );
    }

    fn schema() -> Value {
        serde_json::from_str(&schema_json()).unwrap()
    }

    /// Validates `instance` against `#/$defs/<def>` or, with `def == None`, the root.
    fn valid(schema: &Value, pointer: Option<&str>, instance: &Value) -> bool {
        let mut s = schema.clone();
        if let Some(p) = pointer {
            let obj = s.as_object_mut().unwrap();
            obj.remove("anyOf");
            obj.insert("$ref".into(), json!(p));
        }
        jsonschema::validator_for(&s).unwrap().is_valid(instance)
    }

    #[test]
    fn schema_accepts_envelopes_and_rejects_batches() {
        let s = schema();
        assert!(valid(
            &s,
            None,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})
        ));
        assert!(valid(&s, None, &json!({"jsonrpc":"2.0","method":"exit"})));
        assert!(valid(
            &s,
            None,
            &json!({"jsonrpc":"2.0","id":1,"result":null})
        ));
        assert!(valid(
            &s,
            None,
            &json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"x"}})
        ));
        assert!(!valid(&s, None, &json!([])));
        assert!(!valid(&s, None, &json!({"jsonrpc":"1.0","method":"exit"})));
    }

    #[test]
    fn schema_lists_every_method_and_validates_params() {
        let s = schema();
        let methods = s["x-camdeck-methods"].as_object().unwrap();
        for m in [
            INITIALIZE,
            INITIALIZED,
            SHUTDOWN,
            EXIT,
            PING,
            LOGIN_START,
            LOGIN_SUBMIT,
            LOGIN_CANCEL,
            ACCOUNT_CONNECT,
            ACCOUNT_DISCONNECT,
            ACCOUNT_LOGOUT,
            ACCOUNT_STATE,
            ACCOUNT_CREDENTIALS_UPDATED,
            DEVICES_LIST,
            DEVICES_CHANGED,
            STREAM_OPEN,
            STREAM_CLOSE,
            STREAM_KEEPALIVE,
            STREAM_ENDED,
            PTZ_MOVE,
            PTZ_STOP,
            PTZ_POINT,
            PTZ_PRESETS_LIST,
            PTZ_PRESETS_GOTO,
            PTZ_PRESETS_SET,
            PTZ_PRESETS_REMOVE,
            PTZ_PRESETS_RENAME,
            SNAPSHOT_GET,
            EVENTS_SUBSCRIBE,
            EVENTS_UNSUBSCRIBE,
            EVENTS_LIST,
            EVENTS_PICTURE,
            EVENT_ALARM,
            AUDIO_TALK_OPEN,
            PLAYBACK_LIST,
            PLAYBACK_OPEN,
            FAKE_PTZ_STATE,
        ] {
            assert!(methods.contains_key(m), "missing {m}");
        }
        assert_eq!(
            methods[STREAM_OPEN]["result"]["$ref"],
            "#/$defs/StreamOpenResult"
        );
        let ok = json!({"sessionId":"s","kind":"rtsp","url":"rtsp://h/x","codec":"h264",
            "auth":{"username":"admin","credentialRef":"bridge/fake/acc-1/cam"},"extra":1});
        assert!(valid(&s, Some("#/$defs/StreamOpenResult"), &ok));
        let bad = json!({"sessionId":"s","kind":"carrier-pigeon","url":"x","codec":"h264"});
        assert!(!valid(&s, Some("#/$defs/StreamOpenResult"), &bad));
        let init = json!({"protocolVersions":["1.0"]});
        assert!(valid(&s, Some("#/$defs/InitializeParams"), &init));
    }
}
