//! camdeck-bridge/1 over stdio: framing, dispatch and the glue between the protocol, the
//! account manager ([`Accounts`]) and the PTZ controller ([`PtzController`]).
//!
//! [`serve`] speaks the protocol over any async reader/writer pair, so the tests drive it
//! in-process over `tokio::io::duplex` and `main.rs` wires it to stdin/stdout.
//!
//! Requests run on their own tokio task (so `$/ping` is answered while a cloud call is
//! slow); `initialize` runs inline. Notifications are written in order with the replies
//! because they share one writer lock. `account.connect` replies first and then runs its
//! second half (state notifications, first device fetch).
//!
//! Error messages put on the wire are fixed strings or [`ApiError`] display text, never
//! the text of a parse error, because that can echo a submitted value.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use camdeck_bridge::proto::codes::{
    INCOMPATIBLE, INTERNAL, INVALID_PARAMS, METHOD_NOT_FOUND, NOT_SUPPORTED,
};
use camdeck_bridge::proto::framing::{read_frame, write_frame};
use camdeck_bridge::proto::message::{Id, Message, RpcError};
use camdeck_bridge::proto::methods::{
    self as m, AccountConnectParams, AccountIdParams, DeviceIdParams, DevicesList,
    DevicesListParams, EventsListParams, EventsListResult, EventsPictureParams,
    EventsSubscribeParams, EventsUnsubscribeParams, LoginCancelParams, LoginStartParams,
    LoginSubmitParams, PresetGoto, PresetsList, PtzMoveParams, WirePreset,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{Mutex, mpsc};

use crate::api::{BoxFut, CloudApi};
use crate::devices::{device_id, serial_of};
use crate::log::{log, now_rfc3339};
use crate::ptz::{PtzController, clamp_timeout, plan};
use crate::session::{Accounts, Notify, rpc_err};
use crate::stream::{HelperCmd, StreamManager};

/// The newest protocol version this bridge speaks. 1.1 adds the `audio` capability; a core
/// that offers only 1.0 is answered with 1.0 and ignores the extra field.
pub const PROTOCOL_VERSION: &str = "1.2";
/// The only login flow this bridge offers.
const LOGIN_FLOW: &str = "user_input";

/// How [`serve`] is run.
#[derive(Debug, Clone, Default)]
pub struct ServeOpts {
    /// Fake mode: send `$/fake.ptzState` on every PTZ start/stop (conformance check 9).
    pub fake: bool,
    /// The per-bridge data directory the core passed; the bridge keeps no files in it.
    pub data_dir: Option<PathBuf>,
    /// The media helper to spawn for live and playback (none: those methods fail with an
    /// internal error).
    pub helper: Option<HelperCmd>,
}

/// The single writer: one lock around the output stream, so a reply and the
/// notifications around it never interleave inside a frame.
struct Out {
    w: Mutex<Pin<Box<dyn AsyncWrite + Send>>>,
}

impl Out {
    /// Writes `msgs` in order under one lock.
    async fn send(&self, msgs: &[Message]) {
        let mut w = self.w.lock().await;
        for msg in msgs {
            if let Err(e) = write_frame(&mut *w, &msg.to_vec()).await {
                log(
                    "error",
                    "stdout write failed",
                    json!({"error": e.to_string()}),
                );
                return;
            }
        }
    }
}

impl Notify for Out {
    fn notify<'a>(&'a self, method: &'static str, params: Value) -> BoxFut<'a, ()> {
        Box::pin(async move { self.send(&[note(method, params)]).await })
    }
}

fn note(method: &str, params: Value) -> Message {
    Message::Notification {
        method: method.to_owned(),
        params: Some(params),
    }
}

fn reply(id: Id, result: Result<Value, RpcError>) -> Message {
    match result {
        Ok(result) => Message::Response { id, result },
        Err(error) => Message::ErrorResponse { id, error },
    }
}

struct Ctx {
    accounts: Arc<Accounts>,
    ptz: PtzController,
    streams: StreamManager,
    out: Arc<Out>,
}

/// Runs the bridge over `reader`/`writer` until `exit`, EOF or a frame error.
///
/// Every camera still moving is stopped before this returns (within two seconds), so the
/// caller can exit the process right after.
pub async fn serve<R, W>(reader: R, writer: W, api: Arc<dyn CloudApi>, opts: ServeOpts)
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let mut reader = BufReader::new(reader);
    let out = Arc::new(Out {
        w: Mutex::new(Box::pin(writer)),
    });
    let accounts = Accounts::new(api, out.clone());

    let mut observer_task = None;
    let observer = opts.fake.then(|| {
        let (tx, mut rx) = mpsc::unbounded_channel::<(String, bool)>();
        let out = out.clone();
        observer_task = Some(tokio::spawn(async move {
            while let Some((serial, moving)) = rx.recv().await {
                let params = json!({
                    "deviceId": device_id(&serial),
                    "moving": moving,
                    "at": now_rfc3339(),
                });
                out.send(&[note(m::FAKE_PTZ_STATE, params)]).await;
            }
        }));
        tx
    });

    let ctx = Arc::new(Ctx {
        accounts: accounts.clone(),
        ptz: PtzController::new(accounts.clone(), observer),
        streams: StreamManager::new(accounts.clone(), out.clone(), opts.helper.clone()),
        out: out.clone(),
    });
    let poller = tokio::spawn(accounts.clone().poll_forever());
    let alarm_poller = tokio::spawn(accounts.poll_alarms_forever());

    loop {
        let frame = match read_frame(&mut reader).await {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                log("info", "stdin closed", json!({}));
                break;
            }
            Err(e) => {
                log("error", "bad frame", json!({"error": e.to_string()}));
                break;
            }
        };
        match Message::parse(&frame) {
            Err(error) => {
                log("warn", "unparseable message", json!({"code": error.code}));
                out.send(&[Message::ErrorResponse {
                    id: Id::Null,
                    error,
                }])
                .await;
            }
            Ok(Message::Request { id, method, params }) => {
                log("debug", "request", json!({"method": method}));
                let params = params.unwrap_or(Value::Null);
                if method == m::INITIALIZE {
                    handle(ctx.clone(), id, method, params).await;
                } else {
                    tokio::spawn(handle(ctx.clone(), id, method, params));
                }
            }
            Ok(Message::Notification { method, .. }) => {
                log("debug", "notification", json!({"method": method}));
                if method == m::EXIT {
                    break;
                }
            }
            Ok(Message::Response { .. } | Message::ErrorResponse { .. }) => {}
        }
    }

    poller.abort();
    alarm_poller.abort();
    ctx.ptz.stop_all().await;
    ctx.streams.stop_all().await;
    if let Some(task) = observer_task {
        task.abort();
    }
}

/// A handler's outcome: the reply, and work to run right after the reply is written.
type Handled = (Result<Value, RpcError>, Option<BoxFut<'static, ()>>);

fn only(result: Result<Value, RpcError>) -> Handled {
    (result, None)
}

async fn handle(ctx: Arc<Ctx>, id: Id, method: String, params: Value) {
    let (result, follow) = dispatch(&ctx, &method, params).await;
    ctx.out.send(&[reply(id, result)]).await;
    if let Some(follow) = follow {
        follow.await;
    }
}

pub(crate) fn invalid_params(msg: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, msg)
}

pub(crate) fn not_supported(what: &str) -> RpcError {
    RpcError::new(NOT_SUPPORTED, format!("not supported: {what}"))
}

/// Reads typed params. Missing params count as `{}`. The error is generic on purpose.
pub(crate) fn parse<T: DeserializeOwned>(method: &str, params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(params)
        .map_err(|_| invalid_params(format!("invalid params for {method}")))
}

pub(crate) fn to_json<T: serde::Serialize>(v: &T) -> Result<Value, RpcError> {
    serde_json::to_value(v).map_err(|_| RpcError::new(INTERNAL, "internal error"))
}

async fn dispatch(ctx: &Arc<Ctx>, method: &str, params: Value) -> Handled {
    if method == m::ACCOUNT_CONNECT {
        return match parse::<AccountConnectParams>(method, params) {
            Ok(p) => (
                Ok(Value::Null),
                Some(ctx.accounts.connect(&p.account_id, &p.credentials)),
            ),
            Err(e) => only(Err(e)),
        };
    }
    only(call(ctx, method, params).await)
}

async fn call(ctx: &Arc<Ctx>, method: &str, params: Value) -> Result<Value, RpcError> {
    match method {
        m::INITIALIZE => initialize(&params),
        m::SHUTDOWN => {
            ctx.ptz.stop_all().await;
            ctx.streams.stop_all().await;
            Ok(Value::Null)
        }
        m::PING => Ok(json!({})),
        m::LOGIN_START => {
            let p: LoginStartParams = parse(method, params)?;
            if p.flow != LOGIN_FLOW {
                return Err(not_supported("login flow"));
            }
            Ok(ctx.accounts.login_start())
        }
        m::LOGIN_SUBMIT => {
            let p: LoginSubmitParams = parse(method, params)?;
            ctx.accounts.login_submit(&p.login_id, &p.values).await
        }
        m::LOGIN_CANCEL => {
            let p: LoginCancelParams = parse(method, params)?;
            ctx.accounts.login_cancel(&p.login_id);
            Ok(Value::Null)
        }
        m::ACCOUNT_DISCONNECT => {
            let p: AccountIdParams = parse(method, params)?;
            ctx.accounts.disconnect(&p.account_id).await;
            Ok(Value::Null)
        }
        m::ACCOUNT_LOGOUT => {
            let p: AccountIdParams = parse(method, params)?;
            ctx.accounts.logout(&p.account_id).await;
            Ok(Value::Null)
        }
        m::DEVICES_LIST => {
            let p: DevicesListParams = parse(method, params)?;
            let devices = ctx.accounts.list_devices(p.account_id.as_deref()).await?;
            to_json(&DevicesList { devices })
        }
        m::PTZ_MOVE => ptz_move(ctx, parse(method, params)?).await,
        m::PTZ_STOP => {
            let p: DeviceIdParams = parse(method, params)?;
            let (serial, _) = ptz_device(ctx, &p.device_id).await?;
            ctx.ptz.stop(&serial).await;
            Ok(Value::Null)
        }
        m::PTZ_PRESETS_LIST => {
            let p: DeviceIdParams = parse(method, params)?;
            let serial = preset_device(ctx, &p.device_id).await?;
            let presets = ctx
                .accounts
                .presets(&serial)
                .await
                .map_err(|e| rpc_err(&e))?
                .into_iter()
                .map(|p| WirePreset {
                    id: p.index.to_string(),
                    name: p.name,
                })
                .collect();
            to_json(&PresetsList { presets })
        }
        m::PTZ_PRESETS_GOTO => {
            let p: PresetGoto = parse(method, params)?;
            let serial = preset_device(ctx, &p.device_id).await?;
            let index: u32 = p
                .preset_id
                .parse()
                .map_err(|_| invalid_params("presetId must be a number"))?;
            ctx.accounts
                .goto_preset(&serial, index)
                .await
                .map_err(|e| rpc_err(&e))?;
            Ok(Value::Null)
        }
        m::STREAM_OPEN => ctx.streams.open(params).await,
        m::STREAM_CLOSE => ctx.streams.close(params).await,
        m::STREAM_KEEPALIVE => ctx.streams.keepalive(params).await,
        m::PLAYBACK_LIST => ctx.streams.playback_list(params).await,
        m::PLAYBACK_OPEN => ctx.streams.playback_open(params).await,
        m::EVENTS_SUBSCRIBE => {
            let _: EventsSubscribeParams = parse(method, params)?;
            Ok(ctx.accounts.subscribe_events())
        }
        m::EVENTS_UNSUBSCRIBE => {
            let _: EventsUnsubscribeParams = parse(method, params)?;
            ctx.accounts.unsubscribe_events();
            Ok(Value::Null)
        }
        m::EVENTS_LIST => {
            let p: EventsListParams = parse(method, params)?;
            let alarms = ctx
                .accounts
                .list_alarms(&p.device_id, p.limit, p.before.as_deref());
            to_json(&EventsListResult { alarms })
        }
        m::EVENTS_PICTURE => {
            let p: EventsPictureParams = parse(method, params)?;
            ctx.accounts
                .alarm_picture(&p.device_id, &p.alarm_id)
                .await
                .map_err(|e| rpc_err(&e))
        }
        m::PTZ_PRESETS_SET | m::PTZ_PRESETS_REMOVE | m::SNAPSHOT_GET | m::AUDIO_TALK_OPEN => {
            Err(not_supported(method))
        }
        _ => Err(RpcError::new(
            METHOD_NOT_FOUND,
            format!("method not found: {method}"),
        )),
    }
}

/// Resolves a device id to its camera serial and checks that it can do PTZ.
async fn ptz_device(ctx: &Ctx, device_id: &str) -> Result<(String, m::PtzCaps), RpcError> {
    let d = ctx.accounts.device(device_id).await?;
    let serial = serial_of(&d.id)
        .map(str::to_owned)
        .ok_or_else(|| invalid_params(format!("unknown device {device_id}")))?;
    match d.capabilities.ptz {
        Some(caps) => Ok((serial, caps)),
        None => Err(not_supported("ptz")),
    }
}

/// Like [`ptz_device`], and also checks that the camera has presets.
async fn preset_device(ctx: &Ctx, device_id: &str) -> Result<String, RpcError> {
    let (serial, caps) = ptz_device(ctx, device_id).await?;
    if caps.presets {
        Ok(serial)
    } else {
        Err(not_supported("ptz presets"))
    }
}

/// `ptz.move`. Both axes zero means stop (zoom is not supported by the cloud).
async fn ptz_move(ctx: &Ctx, p: PtzMoveParams) -> Result<Value, RpcError> {
    let (serial, _) = ptz_device(ctx, &p.device_id).await?;
    match plan(p.pan, p.tilt) {
        None => ctx.ptz.stop(&serial).await,
        Some((dir, speed)) => ctx
            .ptz
            .move_camera(&serial, dir, speed, clamp_timeout(p.timeout_ms))
            .await
            .map_err(|e| rpc_err(&e))?,
    }
    Ok(Value::Null)
}

/// `MAJOR.MINOR` as numbers; a part that is not a number counts as 0.
fn version_key(v: &str) -> (u64, u64) {
    let mut parts = v.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// `initialize` (bp section 4.1): picks the highest offered version with our MAJOR and
/// answers with the lower of that and ours.
fn initialize(p: &Value) -> Result<Value, RpcError> {
    let offered = p
        .get("protocolVersions")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_params("missing protocolVersions"))?;
    let ours = version_key(PROTOCOL_VERSION);
    let mut best: Option<(u64, u64)> = None;
    for v in offered {
        let Some(s) = v.as_str() else { continue };
        let key = version_key(s);
        if key.0 == ours.0 && best.is_none_or(|b| key > b) {
            best = Some(key);
        }
    }
    let Some(best) = best else {
        let mut e = RpcError::new(INCOMPATIBLE, "no common protocol version");
        e.data = Some(json!({"supported": [PROTOCOL_VERSION, "1.1", "1.0"]}));
        return Err(e);
    };
    let chosen = if best <= ours { best } else { ours };
    Ok(json!({
        "protocolVersion": format!("{}.{}", chosen.0, chosen.1),
        "bridge": {"id": "ezviz", "name": "EZVIZ", "version": env!("CARGO_PKG_VERSION")},
        "capabilities": {
            "account": {"loginFlows": [LOGIN_FLOW], "multiAccount": true},
            "devices": {"list": true, "changeNotifications": true},
            "live": {"kinds": ["pipe"]},
            "ptz": {"continuous": true, "presets": true},
            "snapshot": false,
            "audio": {"listen": true, "talk": false},
            "playback": {"sd": true, "cloud": false},
            "events": {"kinds": ["motion", "person", "vehicle", "sound", "doorbell"]}
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_picks_the_highest_common_version() {
        let r = initialize(&json!({"protocolVersions": ["1.2", "1.1", "1.0"]})).unwrap();
        assert_eq!(r["protocolVersion"], "1.2");
        let r = initialize(&json!({"protocolVersions": ["1.1", "1.0"]})).unwrap();
        assert_eq!(r["protocolVersion"], "1.1", "a 1.1 core still works");
        let r = initialize(&json!({"protocolVersions": ["1.3", "1.0"]})).unwrap();
        assert_eq!(
            r["protocolVersion"], "1.2",
            "the lower of the offer and ours"
        );
        let r = initialize(&json!({"protocolVersions": ["1.0"]})).unwrap();
        assert_eq!(r["protocolVersion"], "1.0", "a 1.0 core still works");
        assert_eq!(r["capabilities"]["audio"]["listen"], true);
        assert_eq!(r["capabilities"]["audio"]["talk"], false);
        let r = initialize(&json!({"protocolVersions": ["1.1", "1.0"]})).unwrap();
        assert_eq!(r["bridge"]["id"], "ezviz");
        assert_eq!(r["capabilities"]["snapshot"], false);
        assert_eq!(r["capabilities"]["live"]["kinds"], json!(["pipe"]));
        assert_eq!(r["capabilities"]["playback"]["sd"], true);
        assert_eq!(r["capabilities"]["playback"]["cloud"], false);
        assert_eq!(
            r["capabilities"]["events"]["kinds"],
            json!(["motion", "person", "vehicle", "sound", "doorbell"])
        );
    }

    #[test]
    fn initialize_rejects_another_major() {
        let e = initialize(&json!({"protocolVersions": ["2.0"]})).unwrap_err();
        assert_eq!(e.code, INCOMPATIBLE);
        assert_eq!(e.data.unwrap()["supported"], json!(["1.2", "1.1", "1.0"]));
        let e = initialize(&json!({})).unwrap_err();
        assert_eq!(e.code, INVALID_PARAMS);
    }

    #[test]
    fn parse_treats_null_as_empty_and_hides_values() {
        let p: DevicesListParams = parse("devices.list", Value::Null).unwrap();
        assert!(p.account_id.is_none());
        let e = parse::<DeviceIdParams>("ptz.stop", json!({"deviceId": 5})).unwrap_err();
        assert_eq!(e.code, INVALID_PARAMS);
        assert!(!e.message.contains('5'));
    }
}
