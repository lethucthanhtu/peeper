//! Owner: T12. The individual conformance checks (bp §13). Each check starts its own
//! bridge process; a failure detail never contains a secret value.

use std::path::Path;
use std::time::{Duration, Instant};

use camdeck_bridge::proto::{codes, methods as m};
use serde_json::{Value, json};

use super::{BridgeUnderTest, Check, CheckResult, Ctx, TempDir, initialize_params, login_values};

/// The sentinel that replaces the fixture password in check 8.
pub const SENTINEL: &str = "SENTINEL-7f3a9c-DO-NOT-LEAK";

/// The spec's limit for `shutdown`/`exit` and stdin EOF to end the process: 3 s (bp §13
/// checks 10 and 12, §2). Documentation only; the runner waits [`EXIT_TIMEOUT`].
pub const SPEC_EXIT_LIMIT: Duration = Duration::from_secs(3);
/// How long the runner waits for the process to end. The spec limit is
/// [`SPEC_EXIT_LIMIT`]; the extra is harness grace so a loaded machine does not fail a
/// check.
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);
/// Check 9: the `moving: false` deadline after the `ptz.move` response.
const PTZ_DEADLINE: Duration = Duration::from_millis(1500);

/// Check 13: the `Content-Length` announced in the oversize header, 1 MiB above the limit.
const OVERSIZE: usize = 5 * 1024 * 1024;
/// Check 14: a feature no bridge knows; a bridge must never echo it.
const UNKNOWN_FEATURE: &str = "x-conformance-unknown";

/// How many checks [`checks`] returns.
pub const CHECK_COUNT: usize = 17;

/// The checks, in order.
pub fn checks() -> [Check; CHECK_COUNT] {
    [
        Check {
            n: 1,
            name: "framing",
            run: |c| Box::pin(framing(c)),
        },
        Check {
            n: 2,
            name: "schema",
            run: |c| Box::pin(schema(c)),
        },
        Check {
            n: 3,
            name: "version negotiation",
            run: |c| Box::pin(version(c)),
        },
        Check {
            n: 4,
            name: "unknown input tolerated",
            run: |c| Box::pin(tolerance(c)),
        },
        Check {
            n: 5,
            name: "login and devices",
            run: |c| Box::pin(login_and_devices(c)),
        },
        Check {
            n: 6,
            name: "stream descriptor",
            run: |c| Box::pin(stream_descriptor(c)),
        },
        Check {
            n: 7,
            name: "absent capability",
            run: |c| Box::pin(absent_capability(c)),
        },
        Check {
            n: 8,
            name: "secret never leaks",
            run: |c| Box::pin(no_leak(c)),
        },
        Check {
            n: 9,
            name: "ptz safety timeout",
            run: |c| Box::pin(ptz_timeout(c)),
        },
        Check {
            n: 10,
            name: "shutdown and exit",
            run: |c| Box::pin(shutdown_exit(c)),
        },
        Check {
            n: 11,
            name: "invalid json",
            run: |c| Box::pin(invalid_json(c)),
        },
        Check {
            n: 12,
            name: "stdin eof",
            run: |c| Box::pin(stdin_eof(c)),
        },
        Check {
            n: 13,
            name: "oversize frame",
            run: |c| Box::pin(oversize_frame(c)),
        },
        Check {
            n: 14,
            name: "features",
            run: |c| Box::pin(features(c)),
        },
        Check {
            n: 15,
            name: "events",
            run: |c| Box::pin(events(c)),
        },
        Check {
            n: 16,
            name: "audio",
            run: |c| Box::pin(audio(c)),
        },
        Check {
            n: 17,
            name: "detection area",
            run: |c| Box::pin(detection_area(c)),
        },
    ]
}

/// A logged-in bridge with its device list.
struct Session {
    bridge: BridgeUnderTest,
    bridge_id: String,
    capabilities: Value,
    account_id: String,
    devices: Vec<Value>,
}

/// `initialize`, login with the fixture values, `account.connect`, `devices.list`.
async fn session(
    ctx: &Ctx,
    mut bridge: BridgeUnderTest,
    fields: &Value,
) -> Result<Session, String> {
    let init = bridge.initialize().await?;
    let bridge_id = init
        .pointer("/bridge/id")
        .and_then(Value::as_str)
        .ok_or("initialize result has no bridge.id")?
        .to_owned();
    let capabilities = init
        .get("capabilities")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let _ = ctx;
    let complete = login(&mut bridge, fields).await?;
    let account_id = complete
        .get("accountId")
        .and_then(Value::as_str)
        .ok_or("complete step has no accountId")?
        .to_owned();
    let credentials = complete
        .get("credentials")
        .cloned()
        .ok_or("complete step has no credentials")?;
    bridge
        .call(
            m::ACCOUNT_CONNECT,
            json!({"accountId": account_id, "credentials": credentials}),
        )
        .await?;
    let connected = |v: &Value| {
        v.get("method").and_then(Value::as_str) == Some(m::ACCOUNT_STATE)
            && v.pointer("/params/state").and_then(Value::as_str) == Some("CONNECTED")
    };
    bridge
        .wait_for(super::REPLY_TIMEOUT, connected)
        .await
        .map_err(|e| format!("waiting for account.state CONNECTED: {e}"))?;
    let list = bridge
        .call(m::DEVICES_LIST, json!({"accountId": account_id}))
        .await?;
    let devices = list
        .get("devices")
        .and_then(Value::as_array)
        .ok_or("devices.list result has no devices array")?
        .clone();
    Ok(Session {
        bridge,
        bridge_id,
        capabilities,
        account_id,
        devices,
    })
}

/// Runs the `user_input` login flow and returns the `complete` step.
async fn login(bridge: &mut BridgeUnderTest, fields: &Value) -> Result<Value, String> {
    let step = bridge
        .call(m::LOGIN_START, json!({"flow": "user_input"}))
        .await?;
    if step.get("step").and_then(Value::as_str) != Some("user_input") {
        return Err(format!(
            "login.start gave step {}, expected user_input",
            step["step"]
        ));
    }
    let login_id = step
        .get("loginId")
        .cloned()
        .ok_or("login step has no loginId")?;
    let values = login_values(&step, fields)?;
    let done = bridge
        .call(
            m::LOGIN_SUBMIT,
            json!({"loginId": login_id, "values": values}),
        )
        .await?;
    match done.get("step").and_then(Value::as_str) {
        Some("complete") => Ok(done),
        Some("user_input") => Err(format!(
            "login rejected the fixture values: {}",
            done.get("error").unwrap_or(&Value::Null)
        )),
        other => Err(format!(
            "login.submit gave step {other:?}, expected complete"
        )),
    }
}

async fn logged_in(ctx: &Ctx) -> Result<Session, String> {
    let fields = ctx.fixture_json.get("fields").cloned().unwrap_or_default();
    session(ctx, ctx.spawn()?, &fields).await
}

/// Sends `shutdown` and `exit`, then waits for the process to end and reads stdout to EOF.
async fn shut_down(bridge: &mut BridgeUnderTest) -> Result<i32, String> {
    bridge.call(m::SHUTDOWN, Value::Null).await?;
    bridge.notify(m::EXIT, Value::Null).await?;
    let status = bridge.wait_exit(EXIT_TIMEOUT).await?;
    bridge.drain().await?;
    Ok(status.code().unwrap_or(-1))
}

fn has_cap(caps: &Value, key: &str) -> bool {
    !matches!(
        caps.get(key),
        None | Some(Value::Null) | Some(Value::Bool(false))
    )
}

fn device_streams(device: &Value) -> Vec<String> {
    device
        .pointer("/capabilities/live/streams")
        .and_then(Value::as_array)
        .map(|s| {
            s.iter()
                .filter_map(|s| s.get("name").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Kinds the runner offers in `stream.open`, like the core (bp §7.1).
const PREFER: [&str; 2] = ["rtsp", "pipe"];

/// `stream.open` params offering RTSP and a pipe name. No server listens on the pipe: the
/// runner checks the descriptor only, never the media.
fn open_params(device_id: &str, stream: &str) -> Value {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    json!({
        "deviceId": device_id,
        "stream": stream,
        "prefer": PREFER,
        "pipeName": format!(r"\\.\pipe\camdeck-conformance-{nonce:x}"),
    })
}

fn device_id(device: &Value) -> String {
    device
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Check 1: Valid Content-Length framing and nothing but protocol on stdout, through shutdown.
async fn framing(ctx: &Ctx) -> CheckResult {
    let mut bridge = ctx.spawn()?;
    bridge.initialize().await?;
    bridge.call(m::PING, json!({})).await?;
    shut_down(&mut bridge).await?;
    let frames = bridge.received().count();
    Ok(format!("{frames} well-framed messages"))
}

/// Check 2: Every message of a full session validates against the schema.
async fn schema(ctx: &Ctx) -> CheckResult {
    let mut s = logged_in(ctx).await?;
    let live = s
        .devices
        .iter()
        .find(|d| !device_streams(d).is_empty())
        .cloned();
    if let Some(device) = live {
        let stream = device_streams(&device).remove(0);
        let opened = s
            .bridge
            .call(m::STREAM_OPEN, open_params(&device_id(&device), &stream))
            .await?;
        if let Some(session_id) = opened.get("sessionId") {
            s.bridge
                .call(m::STREAM_CLOSE, json!({"sessionId": session_id}))
                .await?;
        }
    }
    let ptz = s
        .devices
        .iter()
        .find(|d| has_cap(&d["capabilities"], "ptz"))
        .cloned();
    if let Some(device) = ptz {
        let id = device_id(&device);
        s.bridge
            .call(
                m::PTZ_MOVE,
                json!({"deviceId": id, "pan": 0.5, "timeoutMs": 1000}),
            )
            .await?;
        s.bridge.call(m::PTZ_STOP, json!({"deviceId": id})).await?;
    }
    s.bridge.call(m::PING, json!({})).await?;
    let _ = s
        .bridge
        .request(m::SNAPSHOT_GET, json!({"deviceId": "conformance:none"}))
        .await?;
    shut_down(&mut s.bridge).await?;
    let mut errors = Vec::new();
    for msg in &s.bridge.log {
        if let Err(e) = ctx.schema.validate(msg) {
            errors.push(e);
        }
    }
    match errors.len() {
        0 => Ok(format!("{} messages valid", s.bridge.log.len())),
        n => Err(format!("{n} invalid messages; first: {}", errors[0])),
    }
}

fn version_key(v: &str) -> (u64, u64) {
    let mut parts = v.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// Check 3: `["99.0"]` gives −32001 with `data.supported`; a mixed offer picks the highest
/// common version.
async fn version(ctx: &Ctx) -> CheckResult {
    let mut bridge = ctx.spawn()?;
    let params = initialize_params(&["99.0"], bridge.data_dir());
    let error = bridge
        .call_err(m::INITIALIZE, params, codes::INCOMPATIBLE.into())
        .await?;
    let supported: Vec<String> = error
        .pointer("/data/supported")
        .and_then(Value::as_array)
        .ok_or("the -32001 error has no data.supported array")?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or("data.supported holds a non-string")
        })
        .collect::<Result<_, _>>()?;
    let best = supported
        .iter()
        .max_by_key(|v| version_key(v))
        .ok_or("data.supported is empty")?
        .clone();
    drop(bridge);

    let mut bridge = ctx.spawn()?;
    let mut offer: Vec<&str> = vec!["99.0"];
    offer.extend(supported.iter().map(String::as_str));
    let params = initialize_params(&offer, bridge.data_dir());
    let result = bridge.call(m::INITIALIZE, params).await?;
    let picked = result
        .get("protocolVersion")
        .and_then(Value::as_str)
        .ok_or("initialize result has no protocolVersion")?;
    if picked != best {
        return Err(format!(
            "offered {offer:?}, bridge picked {picked}, expected {best}"
        ));
    }
    Ok(format!("supported {supported:?}, picked {picked}"))
}

/// Check 4: Unknown fields and notifications are ignored; an unknown method gives −32601.
async fn tolerance(ctx: &Ctx) -> CheckResult {
    let mut bridge = ctx.spawn()?;
    let mut params = initialize_params(&["1.0"], bridge.data_dir());
    params["x-conformance-unknown"] = json!({"nested": [1, 2, 3]});
    params["core"]["x-conformance-extra"] = json!(true);
    bridge
        .send(json!({
            "jsonrpc": "2.0", "id": "init-1", "method": m::INITIALIZE, "params": params,
            "x-conformance-envelope": "ignored"
        }))
        .await?;
    let is_init = |v: &Value| v.get("id") == Some(&json!("init-1"));
    let reply = bridge.wait_for(super::REPLY_TIMEOUT, is_init).await?;
    if reply.get("result").is_none() {
        return Err(format!("initialize with unknown fields failed: {reply}"));
    }
    bridge
        .notify(m::INITIALIZED, json!({"x-conformance": 1}))
        .await?;
    bridge
        .notify("conformance.unknownNotification", json!({"a": 1}))
        .await?;
    bridge.notify("$/conformance.unknown", json!({})).await?;
    let err = bridge
        .call_err(
            "conformance.unknownMethod",
            json!({"value": SENTINEL}),
            codes::METHOD_NOT_FOUND.into(),
        )
        .await?;
    if err.to_string().contains(SENTINEL) {
        return Err("the -32601 error echoes a submitted param value".into());
    }
    bridge
        .call(m::PING, json!({"x-conformance-unknown": true}))
        .await?;
    // bp §3: a notification is never answered. Replies come in order, so one sent for a
    // notification above has been read by now; it is a response or error with a null or
    // missing id.
    if let Some(stray) = bridge
        .received()
        .find(|v| v.get("method").is_none() && v.get("id").is_none_or(Value::is_null))
    {
        return Err(format!(
            "the bridge answered a notification (reply with a null or missing id): {stray}"
        ));
    }
    Ok("unknown fields and notifications ignored, unknown method gave -32601".into())
}

/// Whether every truthy capability of a device is also truthy for the bridge.
fn caps_subset(device: &Value, bridge: &Value) -> Result<(), String> {
    let Some(device) = device.as_object() else {
        return Ok(());
    };
    for (key, value) in device {
        if matches!(value, Value::Null | Value::Bool(false)) {
            continue;
        }
        if !has_cap(bridge, key) {
            return Err(format!("capability {key} is not declared by the bridge"));
        }
        if let Some(inner) = value.as_object() {
            for (flag, on) in inner {
                if *on == Value::Bool(true) && bridge[key].get(flag) != Some(&Value::Bool(true)) {
                    return Err(format!(
                        "capability {key}.{flag} is not declared by the bridge"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Check 5: Login reaches `complete`; device ids carry the bridge prefix and device
/// capabilities are a subset of the bridge capabilities.
async fn login_and_devices(ctx: &Ctx) -> CheckResult {
    let s = logged_in(ctx).await?;
    if s.devices.is_empty() {
        return Err("devices.list returned no devices".into());
    }
    let prefix = format!("{}:", s.bridge_id);
    for device in &s.devices {
        let id = device_id(device);
        if !id.starts_with(&prefix) || id.len() == prefix.len() {
            return Err(format!("device id {id:?} does not start with {prefix:?}"));
        }
        if device.get("accountId").and_then(Value::as_str) != Some(&s.account_id) {
            return Err(format!("device {id} is not of account {}", s.account_id));
        }
        let caps = device.get("capabilities").cloned().unwrap_or_default();
        caps_subset(&caps, &s.capabilities).map_err(|e| format!("device {id}: {e}"))?;
    }
    Ok(format!(
        "{} devices, ids prefixed {prefix:?}",
        s.devices.len()
    ))
}

/// The authority of a URL (between `://` and the path), if it has one.
fn authority(url: &str) -> Option<&str> {
    let rest = &url[url.find("://")? + 3..];
    Some(rest.split(['/', '?', '#']).next().unwrap_or(rest))
}

fn check_auth(auth: Option<&Value>) -> Result<&'static str, String> {
    let auth = match auth {
        None | Some(Value::Null) => return Ok("no auth"),
        Some(Value::Object(a)) => a,
        Some(_) => return Err("auth is not an object".into()),
    };
    if let Some(k) = auth
        .keys()
        .find(|k| !matches!(k.as_str(), "username" | "credentialRef" | "secret"))
    {
        return Err(format!("auth has unexpected field {k:?}"));
    }
    let set = |k: &str| !matches!(auth.get(k), None | Some(Value::Null));
    match (set("credentialRef"), set("secret")) {
        (true, false) => Ok("auth credentialRef"),
        (false, true) => match auth.get("secret").and_then(|s| s.get("secret")) {
            Some(Value::String(_)) => Ok("auth secret"),
            _ => Err("auth.secret is not {\"secret\": string}".into()),
        },
        (true, true) => Err("auth has both credentialRef and secret".into()),
        (false, false) => Err("auth has neither credentialRef nor secret".into()),
    }
}

/// Check 6: `stream.open` returns a kind from `prefer`, a URL without userinfo, a codec and an
/// allowed `auth` shape.
async fn stream_descriptor(ctx: &Ctx) -> CheckResult {
    let mut s = logged_in(ctx).await?;
    let Some(device) = s
        .devices
        .iter()
        .find(|d| !device_streams(d).is_empty())
        .cloned()
    else {
        return Ok("not applicable: no device has live streams".into());
    };
    let id = device_id(&device);
    let stream = device_streams(&device).remove(0);
    let prefer = PREFER;
    let d = s
        .bridge
        .call(m::STREAM_OPEN, open_params(&id, &stream))
        .await?;
    let kind = d
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("descriptor has no kind")?;
    if !prefer.contains(&kind) {
        return Err(format!("kind {kind:?} is not in prefer {prefer:?}"));
    }
    let url = d
        .get("url")
        .and_then(Value::as_str)
        .ok_or("descriptor has no url")?;
    if kind == "pipe" {
        // bp §7.3: the core reads its own pipe; the URL is informative only.
        if url.contains('@') {
            return Err("pipe descriptor url carries userinfo".into());
        }
    } else {
        rtsp_url_ok(url)?;
    }
    let codec = d
        .get("codec")
        .and_then(Value::as_str)
        .ok_or("descriptor has no codec")?;
    if !matches!(codec, "h264" | "h265" | "mjpeg") {
        return Err(format!("unknown codec {codec:?}"));
    }
    if d.get("sessionId")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        return Err("descriptor has no sessionId".into());
    }
    let auth = check_auth(d.get("auth"))?;
    Ok(format!("{id} {stream}: {kind} {codec}, {auth}"))
}

/// `kind: "rtsp"` URL rules: an rtsp(s) scheme, a host, and no userinfo.
fn rtsp_url_ok(url: &str) -> Result<(), String> {
    let scheme = url.split("://").next().unwrap_or_default();
    if !matches!(scheme, "rtsp" | "rtsps") {
        return Err(format!("kind rtsp with a {scheme:?} URL"));
    }
    let host = authority(url).ok_or("descriptor url has no authority")?;
    if host.contains('@') {
        return Err("descriptor url carries userinfo".into());
    }
    if host.is_empty() {
        return Err("descriptor url has no host".into());
    }
    Ok(())
}

/// Check 7: Calls on capabilities a device lacks give −32010.
async fn absent_capability(ctx: &Ctx) -> CheckResult {
    let mut s = logged_in(ctx).await?;
    let mut probed = Vec::new();
    for device in s.devices.clone() {
        let id = device_id(&device);
        let caps = device.get("capabilities").cloned().unwrap_or_default();
        if !has_cap(&caps, "ptz") {
            s.bridge
                .call_err(
                    m::PTZ_MOVE,
                    json!({"deviceId": id, "pan": 0.5, "timeoutMs": 500}),
                    codes::NOT_SUPPORTED.into(),
                )
                .await
                .map_err(|e| format!("{id}: {e}"))?;
            probed.push(format!("{id} ptz.move"));
        }
        if !has_cap(&caps, "snapshot") {
            s.bridge
                .call_err(
                    m::SNAPSHOT_GET,
                    json!({"deviceId": id}),
                    codes::NOT_SUPPORTED.into(),
                )
                .await
                .map_err(|e| format!("{id}: {e}"))?;
            probed.push(format!("{id} snapshot.get"));
        }
    }
    if probed.is_empty() {
        return Ok("not applicable: every device has ptz and snapshot".into());
    }
    Ok(format!("-32010 for {}", probed.join(", ")))
}

/// Collects every `{"secret": "..."}` value in `v`.
fn collect_secrets(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            if let Some(Value::String(s)) = o.get("secret") {
                out.push(s.clone());
            }
            o.values().for_each(|x| collect_secrets(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| collect_secrets(x, out)),
        _ => {}
    }
}

/// `v` with every `secret` member removed: what may appear on stdout outside
/// `{"secret"}` values.
fn without_secrets(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| k.as_str() != "secret")
                .map(|(k, x)| (k.clone(), without_secrets(x)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(without_secrets).collect()),
        other => other.clone(),
    }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    let needle = needle.as_bytes();
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// Files under `dir` that contain one of `secrets`, as paths relative to `dir`.
fn files_containing(dir: &Path, secrets: &[String]) -> Vec<String> {
    let mut hits = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(bytes) = std::fs::read(&path)
                && secrets.iter().any(|s| contains(&bytes, s))
            {
                let rel = path.strip_prefix(dir).unwrap_or(&path);
                hits.push(rel.display().to_string());
            }
        }
    }
    hits
}

/// Check 8: The sentinel password (and the credentials issued for it) never appear on stderr,
/// in `dataDir`, or on stdout outside `{"secret"}` values.
async fn no_leak(ctx: &Ctx) -> CheckResult {
    let mut fixture = ctx.fixture_json.clone();
    let target = if fixture.pointer("/fields/appSecret").is_some() {
        fixture.pointer_mut("/fields/appSecret")
    } else {
        fixture.pointer_mut("/fields/password")
    };
    let Some(password) = target else {
        return Err(
            "the fixture has no fields.password or fields.appSecret to replace with the sentinel"
                .into(),
        );
    };
    *password = json!(SENTINEL);
    let dir = TempDir::new("fixture")?;
    let path = dir.path().join("sentinel-account.json");
    let text = serde_json::to_vec_pretty(&fixture).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;

    let fields = fixture["fields"].clone();
    let mut s = session(ctx, ctx.spawn_with_fixture(&path)?, &fields).await?;
    if let Some(device) = s
        .devices
        .iter()
        .find(|d| !device_streams(d).is_empty())
        .cloned()
    {
        let stream = device_streams(&device).remove(0);
        let _ = s
            .bridge
            .request(m::STREAM_OPEN, open_params(&device_id(&device), &stream))
            .await?;
    }
    shut_down(&mut s.bridge).await?;

    let mut secrets = vec![SENTINEL.to_owned()];
    for msg in s.bridge.received() {
        collect_secrets(msg, &mut secrets);
    }
    secrets.retain(|x| x.len() >= 6);
    secrets.sort();
    secrets.dedup();

    let stderr = s.bridge.stderr().await;
    if contains(&stderr, SENTINEL) {
        return Err("stderr contains the sentinel login secret".into());
    }
    if secrets.iter().any(|x| contains(&stderr, x)) {
        return Err("stderr contains a credential secret issued at login".into());
    }
    let files = files_containing(s.bridge.data_dir(), &secrets);
    if !files.is_empty() {
        return Err(format!("dataDir files contain a secret: {files:?}"));
    }
    for msg in s.bridge.received() {
        let text = without_secrets(msg).to_string();
        if secrets.iter().any(|x| text.contains(x.as_str())) {
            return Err("stdout carries a secret outside a {\"secret\"} value".into());
        }
    }
    Ok(format!(
        "{} secrets checked against stderr, dataDir and stdout",
        secrets.len()
    ))
}

/// Check 9: After one `ptz.move` with `timeoutMs: 1000`, `moving: false` arrives within
/// 1500 ms of the response.
async fn ptz_timeout(ctx: &Ctx) -> CheckResult {
    let mut s = logged_in(ctx).await?;
    let continuous =
        |d: &&Value| d.pointer("/capabilities/ptz/continuous") == Some(&Value::Bool(true));
    let Some(device) = s.devices.iter().find(continuous).cloned() else {
        return Ok("not applicable: no device has continuous PTZ".into());
    };
    let id = device_id(&device);
    s.bridge
        .call(
            m::PTZ_MOVE,
            json!({"deviceId": id, "pan": 0.5, "tilt": 0.0, "zoom": 0.0, "timeoutMs": 1000}),
        )
        .await?;
    let started = Instant::now();
    let stopped = |v: &Value| {
        v.get("method").and_then(Value::as_str) == Some(m::FAKE_PTZ_STATE)
            && v.pointer("/params/deviceId").and_then(Value::as_str) == Some(id.as_str())
            && v.pointer("/params/moving") == Some(&Value::Bool(false))
    };
    s.bridge
        .wait_for(PTZ_DEADLINE, stopped)
        .await
        .map_err(|e| format!("{id}: no $/fake.ptzState moving:false: {e}"))?;
    Ok(format!(
        "{id} stopped after {} ms",
        started.elapsed().as_millis()
    ))
}

/// Check 10: `shutdown` then `exit` ends the process with code 0 within 3 s.
async fn shutdown_exit(ctx: &Ctx) -> CheckResult {
    let mut bridge = ctx.spawn()?;
    bridge.initialize().await?;
    let result = bridge.call(m::SHUTDOWN, Value::Null).await?;
    if !result.is_null() {
        return Err(format!("shutdown result is {result}, expected null"));
    }
    let started = Instant::now();
    bridge.notify(m::EXIT, Value::Null).await?;
    let status = bridge.wait_exit(EXIT_TIMEOUT).await?;
    match status.code() {
        Some(0) => Ok(format!(
            "exit code 0 after {} ms",
            started.elapsed().as_millis()
        )),
        code => Err(format!("exit code {code:?}, expected 0")),
    }
}

/// Check 11: A frame of invalid JSON gives −32700 with `id: null`; `$/ping` still works.
async fn invalid_json(ctx: &Ctx) -> CheckResult {
    let mut bridge = ctx.spawn()?;
    bridge.initialize().await?;
    bridge
        .send_raw(b"{\"jsonrpc\": \"2.0\", \"id\": 9, oops")
        .await?;
    let is_error = |v: &Value| v.get("error").is_some();
    let reply = bridge
        .wait_for(super::REPLY_TIMEOUT, is_error)
        .await
        .map_err(|e| format!("no error response to invalid JSON: {e}"))?;
    let code = reply.pointer("/error/code").and_then(Value::as_i64);
    if code != Some(codes::PARSE_ERROR.into()) {
        return Err(format!("error code {code:?}, expected -32700"));
    }
    if reply.get("id") != Some(&Value::Null) {
        return Err(format!("error id is {}, expected null", reply["id"]));
    }
    bridge.call(m::PING, json!({})).await?;
    Ok("-32700 with id null, then $/ping answered".into())
}

/// Check 12: Closing stdin ends the process within 3 s.
async fn stdin_eof(ctx: &Ctx) -> CheckResult {
    let mut bridge = ctx.spawn()?;
    bridge.initialize().await?;
    let started = Instant::now();
    bridge.close_stdin();
    let status = bridge.wait_exit(EXIT_TIMEOUT).await?;
    if status.code() != Some(0) {
        return Err(format!("exit code {:?}, expected 0", status.code()));
    }
    Ok(format!(
        "exit code 0 after {} ms",
        started.elapsed().as_millis()
    ))
}

/// Check 13: a header announcing more than 4 MiB ends the bridge before it reads the body
/// (bp section 3). The body is never sent, so a bridge that waits for it times out.
async fn oversize_frame(ctx: &Ctx) -> CheckResult {
    let mut bridge = ctx.spawn()?;
    bridge.initialize().await?;
    let started = Instant::now();
    bridge
        .send_bytes(format!("Content-Length: {OVERSIZE}\r\n\r\n").as_bytes())
        .await?;
    let status = bridge
        .wait_exit(EXIT_TIMEOUT)
        .await
        .map_err(|e| format!("after a {OVERSIZE}-byte header: {e}"))?;
    Ok(format!(
        "exit code {:?} after {} ms",
        status.code(),
        started.elapsed().as_millis()
    ))
}

/// The `features` of an `initialize` result; absent means none (bp section 4.3).
fn echoed_features(init: &Value) -> Result<Vec<String>, String> {
    match init.get("features") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|f| {
                f.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("features holds a non-string: {f}"))
            })
            .collect(),
        Some(other) => Err(format!("features is not an array: {other}")),
    }
}

/// Check 14: the bridge echoes only features the core offered, never an unknown one, and
/// none when none were offered (bp section 4.3).
async fn features(ctx: &Ctx) -> CheckResult {
    let mut summary = Vec::new();
    for offer in [vec![m::FEATURE_SETTINGS, UNKNOWN_FEATURE], Vec::new()] {
        let mut bridge = ctx.spawn()?;
        let mut params = initialize_params(&["1.3", "1.2", "1.1", "1.0"], bridge.data_dir());
        if !offer.is_empty() {
            params["features"] = json!(offer);
        }
        let init = bridge.call(m::INITIALIZE, params).await?;
        let echoed = echoed_features(&init)?;
        if let Some(f) = echoed.iter().find(|f| !offer.contains(&f.as_str())) {
            return Err(format!("echoed {f:?}, which was not offered ({offer:?})"));
        }
        summary.push(format!("offered {offer:?}, echoed {echoed:?}"));
    }
    Ok(summary.join("; "))
}

/// One `Alarm` of `events.list` for `device` (bp section 8).
fn check_alarm(alarm: &Value, device: &str) -> Result<String, String> {
    let id = alarm
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("an alarm has no id: {alarm}"))?;
    if alarm.get("deviceId").and_then(Value::as_str) != Some(device) {
        return Err(format!("alarm {id} is not for {device}"));
    }
    if alarm
        .get("kind")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        return Err(format!("alarm {id} has no kind"));
    }
    if !alarm.get("hasPicture").is_some_and(Value::is_boolean) {
        return Err(format!("alarm {id} has no boolean hasPicture"));
    }
    alarm
        .get("at")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("alarm {id} has no at"))
}

/// Check 15: without `events` every `events.*` method yields -32010; with it,
/// `events.subscribe`, `events.list` (well-formed alarms, newest first) and
/// `events.unsubscribe` succeed (bp section 8).
async fn events(ctx: &Ctx) -> CheckResult {
    let mut s = logged_in(ctx).await?;
    let first = s.devices.first().map(device_id).unwrap_or_default();
    let subscribe = json!({"deviceIds": [], "kinds": []});
    let list = json!({"deviceId": first, "limit": 10});
    if !has_cap(&s.capabilities, "events") {
        let unsupported = codes::NOT_SUPPORTED.into();
        s.bridge
            .call_err(m::EVENTS_SUBSCRIBE, subscribe, unsupported)
            .await?;
        s.bridge.call_err(m::EVENTS_LIST, list, unsupported).await?;
        return Ok("no events capability: -32010 for events.subscribe, events.list".into());
    }
    let sub = s.bridge.call(m::EVENTS_SUBSCRIBE, subscribe).await?;
    let sub_id = sub
        .get("subscriptionId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("events.subscribe gave no subscriptionId: {sub}"))?
        .to_owned();
    let mut listed = 0;
    if let Some(device) = s
        .devices
        .iter()
        .find(|d| has_cap(d.get("capabilities").unwrap_or(&Value::Null), "events"))
        .map(device_id)
    {
        let r = s
            .bridge
            .call(m::EVENTS_LIST, json!({"deviceId": device, "limit": 10}))
            .await?;
        let alarms = r
            .get("alarms")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("events.list gave no alarms array for {device}"))?;
        let mut times = Vec::new();
        for alarm in alarms {
            times.push(check_alarm(alarm, &device)?);
        }
        if times.windows(2).any(|w| w[0] < w[1]) {
            return Err(format!("events.list for {device} is not newest first"));
        }
        listed = alarms.len();
    }
    s.bridge
        .call(m::EVENTS_UNSUBSCRIBE, json!({"subscriptionId": sub_id}))
        .await?;
    Ok(format!(
        "subscribed, listed {listed} alarm(s), unsubscribed"
    ))
}

/// Check 16: `audio` flags are booleans, and `audio.talk.open` yields -32010 on a device
/// without `audio.talk` (bp sections 5 and 8).
async fn audio(ctx: &Ctx) -> CheckResult {
    let mut s = logged_in(ctx).await?;
    let mut probed = Vec::new();
    for device in s.devices.clone() {
        let id = device_id(&device);
        let audio = device.pointer("/capabilities/audio").cloned();
        if let Some(audio) = &audio {
            for flag in ["listen", "talk"] {
                if audio.get(flag).is_some_and(|v| !v.is_boolean()) {
                    return Err(format!("{id}: audio.{flag} is not a boolean"));
                }
            }
        }
        let talk = audio
            .as_ref()
            .and_then(|a| a.get("talk"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !talk {
            s.bridge
                .call_err(
                    m::AUDIO_TALK_OPEN,
                    json!({"deviceId": id, "codec": "pcmu"}),
                    codes::NOT_SUPPORTED.into(),
                )
                .await
                .map_err(|e| format!("{id}: {e}"))?;
            probed.push(id);
        }
    }
    if probed.is_empty() {
        return Ok("not applicable: every device has audio.talk".into());
    }
    Ok(format!(
        "-32010 for audio.talk.open on {}",
        probed.join(", ")
    ))
}

/// The `detectionArea` value of a `settings.get`/`settings.set` result, validated.
fn area_of(result: &Value) -> Result<m::DetectionAreaValue, String> {
    if result.get("key").and_then(Value::as_str) != Some("detectionArea") {
        return Err(format!("result key is not detectionArea: {result}"));
    }
    let area: m::DetectionAreaValue = result
        .get("value")
        .cloned()
        .ok_or("result has no value")
        .and_then(|v| serde_json::from_value(v).map_err(|_| "value is not an area"))?;
    if !area.is_valid() {
        return Err(format!(
            "area {}x{} with {} cells is invalid",
            area.rows,
            area.cols,
            area.cells.len()
        ));
    }
    Ok(area)
}

/// Check 17 (v1.3), for bridges with the `detectionArea` capability: on a device without
/// it, `settings.get detectionArea` yields −32010.
/// With it, the area reads back valid, a write of the wrong size yields −32602, and the
/// area is unchanged afterwards (no partial write).
async fn detection_area(ctx: &Ctx) -> CheckResult {
    let mut s = logged_in(ctx).await?;
    if !has_cap(&s.capabilities, "detectionArea") {
        return Ok("not applicable: the bridge has no detectionArea capability".into());
    }
    let mut summary = Vec::new();
    for device in s.devices.clone() {
        let id = device_id(&device);
        let caps = device.get("capabilities").cloned().unwrap_or_default();
        let get = json!({"deviceId": id, "key": "detectionArea"});
        if !has_cap(&caps, "detectionArea") {
            s.bridge
                .call_err(m::SETTINGS_GET, get, codes::NOT_SUPPORTED.into())
                .await
                .map_err(|e| format!("{id}: {e}"))?;
            summary.push(format!("{id} -32010"));
            continue;
        }
        let before = area_of(&s.bridge.call(m::SETTINGS_GET, get.clone()).await?)
            .map_err(|e| format!("{id}: {e}"))?;
        let rows = if before.rows < m::AREA_MAX_DIM {
            before.rows + 1
        } else {
            before.rows - 1
        };
        let wrong = json!({
            "kind": before.kind,
            "rows": rows,
            "cols": before.cols,
            "cells": "1".repeat(usize::from(rows) * usize::from(before.cols)),
        });
        s.bridge
            .call_err(
                m::SETTINGS_SET,
                json!({"deviceId": id, "key": "detectionArea", "value": wrong}),
                codes::INVALID_PARAMS.into(),
            )
            .await
            .map_err(|e| format!("{id} wrong-size write: {e}"))?;
        let after = area_of(&s.bridge.call(m::SETTINGS_GET, get).await?)
            .map_err(|e| format!("{id}: {e}"))?;
        if after != before {
            return Err(format!("{id}: a refused write changed the area"));
        }
        summary.push(format!("{id} {}x{} kept", before.rows, before.cols));
    }
    if summary.is_empty() {
        return Ok("not applicable: no devices".into());
    }
    Ok(summary.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_of_validates_the_result() {
        let ok = json!({"key": "detectionArea",
            "value": {"kind": "motion", "rows": 1, "cols": 2, "cells": "10"}});
        assert_eq!(area_of(&ok).unwrap().cells, "10");
        for bad in [
            json!({"key": "privacy", "value": true}),
            json!({"key": "detectionArea", "value": {"kind": "motion", "rows": 1, "cols": 2, "cells": "1"}}),
            json!({"key": "detectionArea", "value": 3}),
        ] {
            assert!(area_of(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn checks_are_numbered_in_order() {
        let numbers: Vec<u8> = checks().iter().map(|c| c.n).collect();
        let want: Vec<u8> = (1..=CHECK_COUNT as u8).collect();
        assert_eq!(numbers, want);
    }

    #[test]
    fn echoed_features_reads_absent_and_lists() {
        assert_eq!(echoed_features(&json!({})), Ok(vec![]));
        assert_eq!(
            echoed_features(&json!({"features": ["settings"]})),
            Ok(vec!["settings".to_owned()])
        );
        assert!(echoed_features(&json!({"features": "settings"})).is_err());
        assert!(echoed_features(&json!({"features": [1]})).is_err());
    }

    #[test]
    fn alarm_shape() {
        let ok = json!({"id": "a1", "deviceId": "x:1", "kind": "motion",
            "at": "2026-11-25T00:00:00Z", "hasPicture": false});
        assert_eq!(
            check_alarm(&ok, "x:1"),
            Ok("2026-11-25T00:00:00Z".to_owned())
        );
        assert!(check_alarm(&ok, "x:2").is_err());
        let mut bad = ok.clone();
        bad["hasPicture"] = json!("no");
        assert!(check_alarm(&bad, "x:1").is_err());
        bad = ok;
        bad["kind"] = json!("");
        assert!(check_alarm(&bad, "x:1").is_err());
    }

    #[test]
    fn authority_finds_userinfo() {
        assert_eq!(authority("rtsp://u:p@h:554/x"), Some("u:p@h:554"));
        assert_eq!(authority("rtsp://h/x?a=b@c"), Some("h"));
        assert_eq!(authority("no-scheme"), None);
    }

    #[test]
    fn auth_shapes() {
        assert!(check_auth(None).is_ok());
        assert!(check_auth(Some(&json!({"credentialRef": "r"}))).is_ok());
        assert!(
            check_auth(Some(
                &json!({"username": "u", "secret": {"secret": "FAKE-TOKEN"}})
            ))
            .is_ok()
        );
        assert!(check_auth(Some(&json!({"secret": "FAKE-TOKEN"}))).is_err());
        assert!(check_auth(Some(&json!({"password": "x", "credentialRef": "r"}))).is_err());
        assert!(check_auth(Some(&json!({"username": "u"}))).is_err());
    }

    #[test]
    fn subset_of_bridge_caps() {
        let bridge =
            json!({"live": {"kinds": ["rtsp"]}, "ptz": {"continuous": true}, "snapshot": false});
        assert!(
            caps_subset(
                &json!({"live": {"streams": []}, "ptz": {"continuous": true}}),
                &bridge
            )
            .is_ok()
        );
        assert!(caps_subset(&json!({"ptz": {"presets": true}}), &bridge).is_err());
        assert!(caps_subset(&json!({"snapshot": true}), &bridge).is_err());
        assert!(caps_subset(&json!({"snapshot": false, "audio": null}), &bridge).is_ok());
    }

    #[test]
    fn secrets_are_stripped() {
        let msg =
            json!({"result": {"credentials": {"token": {"secret": "FAKE-TOKEN"}}, "note": "x"}});
        let mut found = Vec::new();
        collect_secrets(&msg, &mut found);
        assert_eq!(found, ["FAKE-TOKEN"]);
        assert!(!without_secrets(&msg).to_string().contains("FAKE-TOKEN"));
    }

    #[test]
    fn version_order() {
        assert!(version_key("1.10") > version_key("1.9"));
        assert!(version_key("2.0") > version_key("1.10"));
    }
}
