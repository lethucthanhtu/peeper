//! camdeck-bridge/1 over stdio: the EZVIZ handlers on top of `camdeck-bridge-sdk`, glued to
//! the account manager ([`Accounts`]) and the PTZ controller ([`PtzController`]).
//!
//! [`serve`] speaks the protocol over any async reader/writer pair, so the tests drive it
//! in-process over `tokio::io::duplex` and `main.rs` wires it to stdin/stdout. The SDK owns
//! framing, the request loop, `initialize`, `shutdown`, `$/ping` and `exit`; this module
//! answers the rest. `account.connect` replies first and then runs its second half (state
//! notifications, first device fetch).
//!
//! Error messages put on the wire are fixed strings or [`ApiError`] display text, never
//! the text of a parse error, because that can echo a submitted value.
//!
//! [`ApiError`]: crate::api::ApiError

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};

use camdeck_bridge::proto::methods::{
    self as m, AccountConnectParams, AccountIdParams, DeviceIdParams, DevicesList,
    DevicesListParams, EventsListParams, EventsListResult, EventsPictureParams,
    EventsSubscribeParams, EventsUnsubscribeParams, LoginCancelParams, LoginStartParams,
    LoginSubmitParams, PresetGoto, PresetRenameParams, PresetSetParams, PresetSetResult,
    PresetsList, PtzMoveParams, PtzPointParams, SettingsGetParams, SettingsSetParams, WirePreset,
};
use camdeck_bridge_sdk::{
    Bridge, BridgeIdentity, Peer, Reply, Request, RpcError, invalid_params, lock, method_not_found,
    not_supported, parse, to_json,
};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::api::{BoxFut, CloudApi};
use crate::controls::Controls;
use crate::errors::rpc_err;
use crate::ids::{device_id, serial_of};
use crate::log::now_rfc3339;
use crate::ptz::{PtzController, clamp_timeout, plan};
use crate::session::{Accounts, default_before};
use crate::stream::{HelperCmd, StreamManager};

/// The newest protocol version this bridge speaks (1.3: adds the `detectionArea` setting). A core
/// that offers only an older version is answered with the newest version both sides know.
pub const PROTOCOL_VERSION: &str = "1.3";
/// The only login flow this bridge offers.
const LOGIN_FLOW: &str = "user_input";

/// How [`serve`] is run.
#[derive(Debug, Clone, Default)]
pub struct ServeOpts {
    /// Fake mode: send `$/fake.ptzState` on every PTZ start/stop (conformance check 9).
    pub fake: bool,
    /// The per-bridge data directory the core passed; the bridge keeps no files in it.
    pub data_dir: Option<PathBuf>,
    /// The media helper to spawn for live and playback (none: those methods answer
    /// `NOT_SUPPORTED`).
    pub helper: Option<HelperCmd>,
}

/// The EZVIZ bridge: accounts, PTZ, streams and the background tasks they need.
struct Ezviz {
    accounts: Arc<Accounts>,
    ptz: PtzController,
    streams: StreamManager,
    /// Quick controls (`settings.*`).
    controls: Controls,
    /// The device and alarm pollers, aborted when the loop ends.
    pollers: StdMutex<Vec<JoinHandle<()>>>,
    /// Fake mode's `$/fake.ptzState` forwarder, aborted after the cameras are stopped.
    observer: StdMutex<Option<JoinHandle<()>>>,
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
    camdeck_bridge_sdk::serve(reader, writer, move |peer| Ezviz::start(api, opts, peer)).await;
}

impl Ezviz {
    fn start(api: Arc<dyn CloudApi>, opts: ServeOpts, peer: Arc<Peer>) -> Arc<Self> {
        let accounts = Accounts::new(api, peer.clone());

        let mut observer_task = None;
        let observer = opts.fake.then(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<(String, bool)>();
            let peer = peer.clone();
            observer_task = Some(tokio::spawn(async move {
                while let Some((serial, moving)) = rx.recv().await {
                    let params = json!({
                        "deviceId": device_id(&serial),
                        "moving": moving,
                        "at": now_rfc3339(),
                    });
                    Peer::notify(&peer, m::FAKE_PTZ_STATE, params).await;
                }
            }));
            tx
        });

        let pollers = vec![
            tokio::spawn(accounts.clone().poll_forever()),
            tokio::spawn(accounts.clone().poll_alarms_forever()),
        ];
        Arc::new(Self {
            ptz: PtzController::new(accounts.clone(), observer),
            streams: StreamManager::new(accounts.clone(), peer, opts.helper),
            controls: Controls::default(),
            accounts,
            pollers: StdMutex::new(pollers),
            observer: StdMutex::new(observer_task),
        })
    }
}

/// `capabilities` in the `initialize` result.
fn capabilities() -> Value {
    json!({
        "account": {"loginFlows": [LOGIN_FLOW], "multiAccount": true},
        "devices": {"list": true, "changeNotifications": true},
        "live": {"kinds": ["pipe"]},
        "ptz": {"continuous": true, "presets": true, "presetNames": true, "tapToPoint": true},
        "snapshot": false,
        "audio": {"listen": true, "talk": false},
        // Cloud recordings are listed; a camera reports `cloud` only with a cloud plan.
        "playback": {"sd": true, "cloud": true},
        "events": {"kinds": ["motion", "person", "vehicle", "sound", "doorbell"]},
        "privacy": true,
        "siren": true,
        "alarmLight": true,
        "imageFlip": true,
        "nightVision": true,
        "nightVisionModes": ["smart", "color", "ir", "off"],
        "detectionSensitivity": true,
        "humanDetection": true,
        "vehicleDetection": true,
        "tracking": true,
        "deviceSettings": {"reboot": true, "storage": true, "statusLed": true},
        "clipExport": true,
        "detectionArea": true
    })
}

impl Bridge for Ezviz {
    fn identity(&self) -> BridgeIdentity {
        BridgeIdentity {
            id: "ezviz".into(),
            name: "EZVIZ".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }

    fn protocol_version(&self) -> &'static str {
        PROTOCOL_VERSION
    }

    fn capabilities(&self) -> Value {
        capabilities()
    }

    fn features(&self) -> &'static [&'static str] {
        &[m::FEATURE_SETTINGS]
    }

    fn handle(self: Arc<Self>, req: Request) -> BoxFut<'static, Reply> {
        Box::pin(async move {
            let Request { method, params } = req;
            if method == m::ACCOUNT_CONNECT {
                return match parse::<AccountConnectParams>(&method, params) {
                    Ok(p) => Reply::new(Ok(Value::Null))
                        .then(self.accounts.connect(&p.account_id, &p.credentials)),
                    Err(e) => Reply::new(Err(e)),
                };
            }
            Reply::new(call(&self, &method, params).await)
        })
    }

    fn shutdown(&self) -> BoxFut<'_, ()> {
        Box::pin(async {
            self.ptz.stop_all().await;
            self.streams.stop_all().await;
        })
    }

    fn stop(&self) -> BoxFut<'_, ()> {
        Box::pin(async {
            let pollers = std::mem::take(&mut *lock(&self.pollers));
            for p in pollers {
                p.abort();
            }
            self.shutdown().await;
            let observer = lock(&self.observer).take();
            if let Some(task) = observer {
                task.abort();
            }
        })
    }
}

async fn call(ctx: &Ezviz, method: &str, params: Value) -> Result<Value, RpcError> {
    match method {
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
        m::PTZ_POINT => ptz_point(ctx, parse(method, params)?).await,
        m::PTZ_STOP => {
            let p: DeviceIdParams = parse(method, params)?;
            let (serial, _) = ptz_device(ctx, &p.device_id).await?;
            ctx.ptz.stop(&serial).await;
            Ok(Value::Null)
        }
        m::PTZ_PRESETS_LIST => {
            let p: DeviceIdParams = parse(method, params)?;
            let serial = preset_list_device(ctx, &p.device_id).await?;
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
        m::PTZ_PRESETS_SET => {
            let p: PresetSetParams = parse(method, params)?;
            let serial = preset_device(ctx, &p.device_id).await?;
            let name = p.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
            let index = ctx
                .accounts
                .set_preset(&serial, name)
                .await
                .map_err(|e| rpc_err(&e))?;
            to_json(&PresetSetResult {
                preset_id: index.to_string(),
            })
        }
        m::PTZ_PRESETS_RENAME => {
            let p: PresetRenameParams = parse(method, params)?;
            let serial = preset_device(ctx, &p.device_id).await?;
            let index: u32 = p
                .preset_id
                .parse()
                .map_err(|_| invalid_params("presetId must be a number"))?;
            let name = p.name.trim();
            if name.is_empty() {
                return Err(invalid_params("name must not be empty"));
            }
            ctx.accounts
                .rename_preset(&serial, index, name)
                .await
                .map_err(|e| rpc_err(&e))?;
            Ok(Value::Null)
        }
        m::PTZ_PRESETS_REMOVE => {
            let p: PresetGoto = parse(method, params)?;
            let serial = preset_device(ctx, &p.device_id).await?;
            let index: u32 = p
                .preset_id
                .parse()
                .map_err(|_| invalid_params("presetId must be a number"))?;
            ctx.accounts
                .remove_preset(&serial, index)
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
            let alarms = match (&p.after, &p.before) {
                // A range: read the cloud's list, not only what this bridge has cached.
                // Without `before` the range is the 24 h after `after` (the protocol doc).
                (Some(after), before) => {
                    let before = before.clone().unwrap_or_else(|| default_before(after));
                    ctx.accounts
                        .list_alarms_range(&p.device_id, after, &before, p.limit)
                        .await
                        .map_err(|e| rpc_err(&e))?
                }
                _ => ctx
                    .accounts
                    .list_alarms(&p.device_id, p.limit, p.before.as_deref()),
            };
            to_json(&EventsListResult { alarms })
        }
        m::EVENTS_PICTURE => {
            let p: EventsPictureParams = parse(method, params)?;
            ctx.accounts
                .alarm_picture(&p.device_id, &p.alarm_id, p.key)
                .await
                .map_err(|e| rpc_err(&e))
        }
        m::SETTINGS_GET => {
            let p: SettingsGetParams = parse(method, params)?;
            let (serial, caps) = control_device(ctx, &p.device_id).await?;
            to_json(
                &ctx.controls
                    .get(&ctx.accounts, &serial, &caps, p.key)
                    .await?,
            )
        }
        m::SETTINGS_SET => {
            let p: SettingsSetParams = parse(method, params)?;
            let (serial, caps) = control_device(ctx, &p.device_id).await?;
            let r = ctx
                .controls
                .set(&ctx.accounts, &serial, &caps, p.key, &p.value)
                .await?;
            to_json(&r)
        }
        m::DEVICE_REBOOT => {
            let p: DeviceIdParams = parse(method, params)?;
            let (serial, caps) = control_device(ctx, &p.device_id).await?;
            crate::maintenance::reboot(&ctx.accounts, &serial, &caps).await?;
            to_json(&m::Empty {})
        }
        m::DEVICE_STORAGE => {
            let p: DeviceIdParams = parse(method, params)?;
            let (serial, caps) = control_device(ctx, &p.device_id).await?;
            to_json(&crate::maintenance::storage(&ctx.accounts, &serial, &caps).await?)
        }
        m::SNAPSHOT_GET | m::AUDIO_TALK_OPEN => Err(not_supported(method)),
        _ => Err(method_not_found(method)),
    }
}

/// Resolves a device id to its camera serial and checks that it can do PTZ.
async fn ptz_device(ctx: &Ezviz, device_id: &str) -> Result<(String, m::PtzCaps), RpcError> {
    let d = ctx.accounts.device(device_id).await?;
    let serial = serial_of(&d.id)
        .map(str::to_owned)
        .ok_or_else(|| invalid_params(format!("unknown device {device_id}")))?;
    match d.capabilities.ptz {
        Some(caps) => Ok((serial, caps)),
        None => Err(not_supported("ptz")),
    }
}

/// Resolves a device id to its camera serial and its v2 control flags.
async fn control_device(
    ctx: &Ezviz,
    device_id: &str,
) -> Result<(String, m::ControlCaps), RpcError> {
    let d = ctx.accounts.device(device_id).await?;
    let serial = serial_of(&d.id)
        .map(str::to_owned)
        .ok_or_else(|| invalid_params(format!("unknown device {device_id}")))?;
    Ok((serial, d.capabilities.controls))
}

/// Like [`ptz_device`], and also checks that the camera has presets.
async fn preset_device(ctx: &Ezviz, device_id: &str) -> Result<String, RpcError> {
    let (serial, caps) = ptz_device(ctx, device_id).await?;
    if caps.presets {
        Ok(serial)
    } else {
        Err(not_supported("ptz presets"))
    }
}

/// Like [`preset_device`], but a camera whose preset names are only readable passes too.
async fn preset_list_device(ctx: &Ezviz, device_id: &str) -> Result<String, RpcError> {
    let (serial, caps) = ptz_device(ctx, device_id).await?;
    if caps.presets || caps.preset_names {
        Ok(serial)
    } else {
        Err(not_supported("ptz presets"))
    }
}

/// `ptz.move`. Both axes zero means stop (zoom is not supported by the cloud).
async fn ptz_move(ctx: &Ezviz, p: PtzMoveParams) -> Result<Value, RpcError> {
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

/// `ptz.point`: centres a PTZ camera on normalized frame coordinates `(x, y)` in `0.0..=1.0`.
async fn ptz_point(ctx: &Ezviz, p: PtzPointParams) -> Result<Value, RpcError> {
    let (serial, caps) = ptz_device(ctx, &p.device_id).await?;
    if !caps.tap_to_point {
        return Err(not_supported("ptz.point"));
    }
    if !p.x.is_finite()
        || !p.y.is_finite()
        || !(0.0..=1.0).contains(&p.x)
        || !(0.0..=1.0).contains(&p.y)
    {
        return Err(invalid_params("x and y must be in 0..=1"));
    }
    ctx.accounts
        .ptz_point(&serial, p.x, p.y)
        .await
        .map_err(|e| rpc_err(&e))?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use camdeck_bridge::proto::codes::{INCOMPATIBLE, INVALID_PARAMS};
    use camdeck_bridge::proto::framing::{read_frame, write_frame};
    use camdeck_bridge::proto::methods::InitializeResult;
    use tokio::io::{BufReader, duplex};

    use super::*;
    use crate::api::fake::{FakeApi, FakeFixture};

    /// Sends one `initialize` to a fresh bridge and returns the raw reply.
    async fn initialize(params: Value) -> Value {
        let (mut tx, bridge_in) = duplex(1 << 16);
        let (bridge_out, rx) = duplex(1 << 16);
        let api: Arc<dyn CloudApi> = Arc::new(FakeApi::from_fixture(FakeFixture::standard()));
        let task = tokio::spawn(serve(bridge_in, bridge_out, api, ServeOpts::default()));
        let req = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params});
        write_frame(&mut tx, req.to_string().as_bytes())
            .await
            .unwrap();
        let mut rx = BufReader::new(rx);
        let frame = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut rx))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        drop(tx);
        task.await.unwrap();
        serde_json::from_slice(&frame).unwrap()
    }

    #[tokio::test]
    async fn initialize_picks_the_highest_common_version() {
        for (offer, want) in [
            (json!(["1.3", "1.2", "1.1", "1.0"]), "1.3"),
            (json!(["1.2", "1.1", "1.0"]), "1.2"),
            (json!(["1.1", "1.0"]), "1.1"),
            (json!(["1.4", "1.0"]), "1.3"),
            (json!(["1.0"]), "1.0"),
        ] {
            let r = initialize(json!({"protocolVersions": offer})).await;
            assert_eq!(r["result"]["protocolVersion"], want, "offer {offer}");
        }
    }

    #[tokio::test]
    async fn initialize_rejects_another_major() {
        let r = initialize(json!({"protocolVersions": ["2.0"]})).await;
        assert_eq!(r["error"]["code"], INCOMPATIBLE);
        assert_eq!(
            r["error"]["data"]["supported"],
            json!(["1.3", "1.2", "1.1", "1.0"])
        );
        let r = initialize(json!({})).await;
        assert_eq!(r["error"]["code"], INVALID_PARAMS);
    }

    #[tokio::test]
    async fn initialize_reports_identity_and_capabilities() {
        let r = initialize(json!({"protocolVersions": ["1.2"]})).await;
        assert_eq!(r["result"]["bridge"]["id"], "ezviz");
        assert_eq!(r["result"]["bridge"]["name"], "EZVIZ");
        let typed: InitializeResult = serde_json::from_value(r["result"].clone()).unwrap();
        assert_eq!(typed.protocol_version, "1.2");
        assert!(typed.capabilities.live.is_some());
    }

    #[tokio::test]
    async fn initialize_echoes_the_settings_feature() {
        let r =
            initialize(json!({"protocolVersions": ["1.2"], "features": ["settings", "x-other"]}))
                .await;
        assert_eq!(r["result"]["features"], json!(["settings"]), "{r}");
        let r = initialize(json!({"protocolVersions": ["1.2"]})).await;
        assert!(r["result"].get("features").is_none(), "{r}");
    }

    #[test]
    fn capabilities_are_unchanged() {
        let c = capabilities();
        assert_eq!(c["snapshot"], false);
        assert_eq!(c["ptz"]["tapToPoint"], true);
        assert_eq!(c["live"]["kinds"], json!(["pipe"]));
        assert_eq!(c["audio"]["listen"], true);
        assert_eq!(c["audio"]["talk"], false);
        assert_eq!(c["playback"]["sd"], true);
        assert_eq!(c["playback"]["cloud"], true);
        assert_eq!(c["clipExport"], true);
        assert_eq!(
            c["events"]["kinds"],
            json!(["motion", "person", "vehicle", "sound", "doorbell"])
        );
        for flag in [
            "privacy",
            "siren",
            "alarmLight",
            "imageFlip",
            "nightVision",
            "detectionSensitivity",
            "humanDetection",
            "vehicleDetection",
            "tracking",
            "detectionArea",
        ] {
            assert_eq!(c[flag], true, "{flag}");
        }
        assert!(c.get("defenceMode").is_none());
        assert_eq!(
            c["deviceSettings"],
            json!({"reboot": true, "storage": true, "statusLed": true})
        );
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
