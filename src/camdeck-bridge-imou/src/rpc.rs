//! camdeck-bridge/1 over stdio: Imou protocol handlers on top of `camdeck-bridge-sdk`.
//!
//! Handles all protocol methods, routes PTZ, settings, streams, and alarms.
//! Error messages never carry secrets or sensitive auth data.

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};

use camdeck_bridge::proto::methods::{
    self as m, AccountConnectParams, AccountIdParams, DeviceIdParams, DevicesList,
    DevicesListParams, EventsListParams, EventsListResult, EventsPictureParams,
    EventsSubscribeParams, EventsUnsubscribeParams, FEATURE_SETTINGS, LoginCancelParams,
    LoginStartParams, LoginSubmitParams, PresetGoto, PresetRenameParams, PresetSetParams,
    PresetSetResult, PresetsList, PtzMoveParams, SettingResult, SettingsGetParams,
    SettingsSetParams, WirePreset,
};
use camdeck_bridge_sdk::{
    Bridge, BridgeIdentity, Peer, Reply, Request, RpcError, invalid_params, lock, method_not_found,
    not_supported, parse, to_json,
};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::api::vendor::canonical_night_vision;
use crate::api::{ApiError, BoxFut, CloudApi};
use crate::devices::{device_id, serial_of};
use crate::ptz::{PtzController, clamp_timeout, plan_operation};
use crate::session::{Accounts, rpc_err};
use crate::settings::{SirenTracker, ensure_supported, ensure_type};
use crate::stream::StreamManager;

/// The newest protocol version this bridge speaks.
pub const PROTOCOL_VERSION: &str = "1.3";
/// The login flow this bridge offers.
const LOGIN_FLOW: &str = "user_input";

/// Runtime options for [`serve`].
#[derive(Debug, Clone, Default)]
pub struct ServeOpts {
    /// Fake mode: sends `$/fake.ptzState` on every PTZ move/stop.
    pub fake: bool,
    /// Data directory passed by host.
    pub data_dir: Option<PathBuf>,
}

/// The Imou bridge instance.
struct ImouBridge {
    accounts: Arc<Accounts>,
    ptz: PtzController,
    streams: StreamManager,
    siren: SirenTracker,
    pollers: StdMutex<Vec<JoinHandle<()>>>,
    observer: StdMutex<Option<JoinHandle<()>>>,
}

/// Runs the bridge over reader/writer until exit or EOF.
pub async fn serve<R, W>(reader: R, writer: W, api: Arc<dyn CloudApi>, opts: ServeOpts)
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
{
    camdeck_bridge_sdk::serve(reader, writer, move |peer| {
        ImouBridge::start(api, opts, peer)
    })
    .await;
}

impl ImouBridge {
    fn start(api: Arc<dyn CloudApi>, opts: ServeOpts, peer: Arc<Peer>) -> Arc<Self> {
        let accounts = Accounts::new(api, peer.clone());

        let mut observer_task = None;
        let observer = opts.fake.then(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<(String, bool)>();
            let peer = peer.clone();
            observer_task = Some(tokio::spawn(async move {
                while let Some((serial, moving)) = rx.recv().await {
                    let now = OffsetDateTime::now_utc()
                        .format(&Rfc3339)
                        .unwrap_or_default();
                    let params = json!({
                        "deviceId": device_id(&serial),
                        "moving": moving,
                        "at": now,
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
            streams: StreamManager::new(),
            siren: SirenTracker::default(),
            accounts,
            pollers: StdMutex::new(pollers),
            observer: StdMutex::new(observer_task),
        })
    }
}

fn capabilities() -> Value {
    json!({
        "account": { "loginFlows": [LOGIN_FLOW], "multiAccount": true },
        "devices": { "list": true, "changeNotifications": true },
        "live": { "kinds": ["rtsp"] },
        "ptz": { "continuous": true, "presets": true },
        "snapshot": false,
        "audio": { "listen": true, "talk": false },
        "playback": { "sd": true, "cloud": true },
        "events": { "kinds": ["motion", "person", "vehicle", "sound"] },
        "privacy": true,
        "siren": true,
        "alarmLight": true,
        "imageFlip": true,
        "nightVision": true,
        "nightVisionModes": ["smart", "color", "ir", "off"],
        "humanDetection": true,
        "vehicleDetection": true,
        "tracking": true,
        "detectionArea": true,
        "deviceSettings": {
            "reboot": true,
            "storage": true,
            "statusLed": true
        }
    })
}

impl Bridge for ImouBridge {
    fn identity(&self) -> BridgeIdentity {
        BridgeIdentity {
            id: "imou".into(),
            name: "Imou".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }

    fn protocol_version(&self) -> &'static str {
        PROTOCOL_VERSION
    }

    fn features(&self) -> &'static [&'static str] {
        &[FEATURE_SETTINGS]
    }

    fn capabilities(&self) -> Value {
        capabilities()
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

async fn call(ctx: &ImouBridge, method: &str, params: Value) -> Result<Value, RpcError> {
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
            ctx.accounts.disconnect(&p.account_id).await;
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
        m::PTZ_PRESETS_SET => {
            let p: PresetSetParams = parse(method, params)?;
            let serial = preset_device(ctx, &p.device_id).await?;
            let given = p.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
            let name = match given {
                Some(n) => n.to_string(),
                // A generated default must not collide with an existing name, because the
                // cloud addresses points by name and refuses a shared one.
                None => {
                    let taken: Vec<String> = ctx
                        .accounts
                        .presets(&serial)
                        .await
                        .map_err(|e| rpc_err(&e))?
                        .into_iter()
                        .map(|p| p.name)
                        .collect();
                    free_preset_name(&taken)
                }
            };
            let id = ctx
                .accounts
                .set_preset(&serial, &name)
                .await
                .map_err(|e| rpc_err(&e))?;
            to_json(&PresetSetResult {
                preset_id: id.to_string(),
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
        m::SETTINGS_GET => {
            let p: SettingsGetParams = parse(method, params)?;
            let device = ctx.accounts.device(&p.device_id).await?;
            let serial =
                serial_of(&p.device_id).ok_or_else(|| invalid_params("unknown deviceId"))?;
            ensure_supported(&device.capabilities.controls, p.key)?;
            let val = if p.key == m::SettingKey::Siren {
                m::SettingValue::Switch(ctx.siren.is_active(serial))
            } else {
                ctx.accounts
                    .get_setting(serial, p.key)
                    .await
                    .map_err(|e| rpc_err(&e))?
            };
            to_json(&SettingResult {
                key: p.key,
                value: val,
                unverified: false,
            })
        }
        m::SETTINGS_SET => {
            let p: SettingsSetParams = parse(method, params)?;
            let device = ctx.accounts.device(&p.device_id).await?;
            let serial =
                serial_of(&p.device_id).ok_or_else(|| invalid_params("unknown deviceId"))?;
            ensure_supported(&device.capabilities.controls, p.key)?;
            ensure_type(p.key, &p.value)?;
            if p.key == m::SettingKey::NightVision
                && let m::SettingValue::Mode(ref mode) = p.value
                && canonical_night_vision(mode).is_none()
            {
                return Err(invalid_params("unknown night vision mode"));
            }
            let val = if let m::SettingValue::Area(ref want) = p.value {
                set_area(&ctx.accounts, serial, want).await?
            } else {
                ctx.accounts
                    .set_setting(serial, p.key, &p.value)
                    .await
                    .map_err(|e| rpc_err(&e))?
            };
            if p.key == m::SettingKey::Siren
                && let m::SettingValue::Switch(on) = val
            {
                ctx.siren.set(serial, on);
            }
            to_json(&SettingResult {
                key: p.key,
                value: val,
                unverified: false,
            })
        }
        m::STREAM_OPEN => ctx.streams.open(params, ctx.accounts.device_book()).await,
        m::STREAM_CLOSE => ctx.streams.close(params).await,
        m::STREAM_KEEPALIVE => Ok(Value::Null),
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
            let alarms =
                ctx.accounts
                    .list_alarms(&p.device_id, Some(p.limit as usize), p.before.as_deref());
            to_json(&EventsListResult { alarms })
        }
        m::EVENTS_PICTURE => {
            let p: EventsPictureParams = parse(method, params)?;
            ctx.accounts
                .alarm_picture(&p.device_id, &p.alarm_id)
                .await
                .map_err(|e| rpc_err(&e))
        }
        m::DEVICE_REBOOT => {
            let p: DeviceIdParams = parse(method, params)?;
            to_json(&crate::maintenance::reboot(&ctx.accounts, &p.device_id).await?)
        }
        m::DEVICE_STORAGE => {
            let p: DeviceIdParams = parse(method, params)?;
            to_json(&crate::maintenance::storage(&ctx.accounts, &p.device_id).await?)
        }
        m::PLAYBACK_LIST => {
            let p: m::PlaybackListParams = parse(method, params)?;
            to_json(&crate::playback::list(&ctx.accounts, p).await?)
        }
        m::PTZ_POINT | m::SNAPSHOT_GET | m::AUDIO_TALK_OPEN | m::PLAYBACK_OPEN => {
            Err(not_supported(method))
        }
        _ => Err(method_not_found(method)),
    }
}

/// Reads the camera's alarm region as an area value.
/// "Preset", then "Preset 2", "Preset 3", ... whichever is not taken yet.
fn free_preset_name(taken: &[String]) -> String {
    let base = "Preset";
    if !taken.iter().any(|t| t == base) {
        return base.to_string();
    }
    (2u32..)
        .map(|n| format!("{base} {n}"))
        .find(|c| !taken.contains(c))
        .unwrap_or_else(|| base.to_string())
}

async fn read_area(accounts: &Accounts, serial: &str) -> Result<m::DetectionAreaValue, RpcError> {
    match accounts
        .get_setting(serial, m::SettingKey::DetectionArea)
        .await
        .map_err(|e| rpc_err(&e))?
    {
        m::SettingValue::Area(a) => Ok(a),
        _ => Err(rpc_err(&ApiError::Protocol(
            "alarm region read returned another type".into(),
        ))),
    }
}

/// The area write was not kept and the old area was written back.
const AREA_RESTORED: &str =
    "the camera did not keep the new detection area; the old one was restored";
/// The area write was not kept and writing the old area back failed too.
const AREA_RESTORE_FAILED: &str = "the camera did not keep the new area and restoring the old \
     one failed; check the area in the vendor app";

/// Writes the alarm region and returns the area now in effect. Nothing is written when the
/// area is not a motion area, is invalid, or does not have the camera's current rows and
/// columns, or when reading the current area fails. After the write the area is read back;
/// on a mismatch the original is written back and an error is returned, so a camera is not
/// left with a half-applied area. If writing the original back fails too, the error says so.
async fn set_area(
    accounts: &Accounts,
    serial: &str,
    want: &m::DetectionAreaValue,
) -> Result<m::SettingValue, RpcError> {
    if want.kind != m::AreaKind::Motion {
        return Err(invalid_params("Imou cameras only take a motion area"));
    }
    if !want.is_valid() {
        return Err(invalid_params("detectionArea size or cells are invalid"));
    }
    let before = read_area(accounts, serial).await?;
    if (want.rows, want.cols) != (before.rows, before.cols) {
        return Err(invalid_params(format!(
            "detectionArea must be {} rows by {} columns on this camera",
            before.rows, before.cols
        )));
    }
    let key = m::SettingKey::DetectionArea;
    accounts
        .set_setting(serial, key, &m::SettingValue::Area(want.clone()))
        .await
        .map_err(|e| rpc_err(&e))?;
    let after = read_area(accounts, serial).await?;
    if after == *want {
        return Ok(m::SettingValue::Area(after));
    }
    // The camera kept something else: put the original back so nothing is half-applied.
    // If that write fails too, say so instead of claiming the old area is back.
    match accounts
        .set_setting(serial, key, &m::SettingValue::Area(before))
        .await
    {
        Ok(_) => Err(rpc_err(&ApiError::Protocol(AREA_RESTORED.into()))),
        Err(e) => {
            crate::log::log(
                "warn",
                "restoring the old detection area failed",
                json!({"error": e.to_string()}),
            );
            Err(rpc_err(&ApiError::Protocol(AREA_RESTORE_FAILED.into())))
        }
    }
}

async fn ptz_device(ctx: &ImouBridge, device_id: &str) -> Result<(String, m::PtzCaps), RpcError> {
    let d = ctx.accounts.device(device_id).await?;
    let serial = serial_of(&d.id)
        .map(str::to_owned)
        .ok_or_else(|| invalid_params(format!("unknown device {device_id}")))?;
    match d.capabilities.ptz {
        Some(caps) => Ok((serial, caps)),
        None => Err(not_supported("ptz")),
    }
}

async fn preset_device(ctx: &ImouBridge, device_id: &str) -> Result<String, RpcError> {
    let (serial, caps) = ptz_device(ctx, device_id).await?;
    if caps.presets {
        Ok(serial)
    } else {
        Err(not_supported("ptz presets"))
    }
}

async fn ptz_move(ctx: &ImouBridge, p: PtzMoveParams) -> Result<Value, RpcError> {
    let (serial, _) = ptz_device(ctx, &p.device_id).await?;
    let timeout = clamp_timeout(Some(p.timeout_ms));
    match plan_operation(p.pan, p.tilt) {
        None => ctx.ptz.stop(&serial).await,
        Some(op) => ctx
            .ptz
            .move_camera(&serial, op, timeout)
            .await
            .map_err(|e| rpc_err(&e))?,
    }
    Ok(Value::Null)
}
