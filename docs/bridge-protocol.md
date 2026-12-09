# camdeck-bridge/1 — bridge protocol specification

Status: normative, version **1.2** (1.0 on 2026-11-22, revised after design review; 1.1 adds
device audio capabilities and the `events` capability; 1.2 adds the capability v2 flags and
`settings.get`/`settings.set`, see §4.2 and ADR-0018). Source:
[prior-art-and-bridge-protocol §2] (`docs/recon/prior-art-and-bridge-protocol.md`), adopted by
ADR-0003, ADR-0010 and ADR-0011.
Machine-readable form: `src/camdeck-bridge/schema/camdeck-bridge-1.schema.json`
(JSON Schema 2020-12). It is **generated** with `schemars` from the Rust types in
`camdeck_bridge::proto` and committed; a unit test fails if the committed file is stale.
This text is normative for behaviour; the Rust types and the generated schema are normative
for message shapes. A disagreement between them is a bug to fix in the same change.

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119.

"Core" means `camdeck.exe` (module `host` of the `camdeck-bridge` crate). "Bridge" means a separate
executable that connects the core to one vendor or brand.

---

## 1. Scope and principles

1. A bridge handles **control** only: accounts, device lists, stream negotiation, PTZ,
   snapshots and events. Media bytes go from the camera or vendor endpoint to the core's
   media pipeline. A bridge MUST NOT decode or transcode. It MAY carry media itself only
   through the `pipe` kind (§7.3), and only when no URL can be given ([bridge §2.5]).
2. The core owns every secret. A bridge receives secrets only when it needs them and
   MUST NOT persist them or write them to stderr or its `dataDir` (§11).
3. A bridge is untrusted for availability. The core survives any bridge behaviour (§12).
4. v1 of CamDeck implements the subset marked **[v1]**. Methods marked **[reserved]** are
   specified so bridges can be written now. The v1 core does not call them. The core answers
   any request it does not implement with −32601, and treats −32601 from a bridge as
   NotSupported (§10).

## 2. Packaging and launch

### 2.1 Manifest

Each bridge lives in `<camdeck.exe dir>\bridges\<id>\` with a `bridge.toml`:

```toml
id = "fake"                       # [a-z0-9-]{1,32}, unique, used in device ids
name = "CamDeck fake bridge"
version = "1.0.0"                 # bridge's own semver
protocol = { min = "1.0", max = "1.2" }
exec = "camdeck-bridge-fake.exe"  # relative to the manifest directory
brands = ["Fake"]                 # display only
memory_limit_mb = 128             # optional; the core caps it at 256

# Manifest v2, all optional; a v1 manifest loads with the defaults.
display_name = "Fake"             # shown in the app; defaults to `name`
i18n_key = "fake"                 # reserved; the app catalogue is closed, not read yet
serial = { strip_prefix = "" }    # vendor id -> camera serial (LAN/cloud twin matching)
login = "password"                # none | password (default) | captcha_sms | app_key
```

The core MUST reject a manifest whose `exec` resolves outside the manifest directory.
Unknown keys and unknown `login` values are rejected.

The app builds every brand-specific string from these fields: the bridge list title, the
"Sign in to {display_name}" entry (shown when exactly one installed bridge has
`login != "none"`) and the "PTZ via {display_name} cloud" tile hint. `login = "none"`
hides the sign-in button; only `captcha_sms` shows captcha images in the login form.
`serial` is used only when `devices.list` gives no `serial`: the vendor id, minus
`strip_prefix`, is the serial; an empty remainder means none.

### 2.2 Process

- The core starts `<exec> --stdio` with no console window, inside a Job Object that kills the
  process tree when the core exits ([bridge §2.2]). The working directory is the bridge
  `dataDir`.
- A bridge MUST also accept `--stdio --fake`. In that mode it serves deterministic
  simulated devices with no network access. The conformance suite uses this mode (§13).
- A bridge MUST NOT open a window, show UI or read the console.
- When stdin reaches EOF (the core closed it or died), the bridge MUST exit within 3 s.

## 3. Transport

- **Framing.** LSP-style base protocol on stdin/stdout ([bridge §2.1]). Each message is
  `Content-Length: <n>\r\n\r\n<n bytes of UTF-8 JSON>`. `Content-Type` MAY be sent and is
  ignored. No other headers are defined.
- **Payload.** JSON-RPC 2.0 (requests, responses, notifications). Batches MUST NOT be sent.
- **stdout carries protocol only.** Any other byte on stdout is a protocol violation (§12).
- **stderr carries logs**, one JSON object per line:
  `{"ts":"<RFC3339>","level":"error|warn|info|debug|trace","msg":"...","fields":{...}}`.
  Lines longer than 8 KiB are truncated by the core. Non-JSON lines are kept as plain text.
  A bridge SHOULD honour the `logLevel` of `initialize` and write nothing below it (the SDK
  does, and defaults to `info`), because the core keeps at most 10 MB of bridge log per UTC
  day. When that cap is reached, or the log file cannot be written, the core warns once in
  the app log (`camdeck.<date>.log`) and keeps reading stderr so the bridge never blocks. After
  a write error it tries the file again every 30 s.
- **Limits.** A message MUST NOT exceed 4 MiB. A side MUST NOT have more than 64
  outstanding requests to the other.
- **Ids.** Request ids are integers or strings, unique per sender per process lifetime.
- **Concurrency.** A bridge MUST read stdin continuously and MUST be able to answer `$/ping`
  while other requests are in progress (for example a slow `login.submit`). Requests MAY be
  answered out of order.
- **Unparsable input.** A message that is not valid JSON MUST be answered with −32700 and
  `"id": null`; the receiver MUST stay alive. (The core additionally treats invalid JSON
  from a bridge as a protocol violation, §12.)
- **Unknown fields** in any object MUST be ignored by the receiver. Unknown notifications
  MUST be ignored. Unknown methods MUST be answered with −32601.

## 4. Lifecycle

```
core                                bridge
 |--- initialize ------------------->|
 |<-- result ------------------------|
 |--- initialized (notification) --->|
 |      ... normal operation ...     |
 |--- shutdown --------------------->|
 |<-- result (null) -----------------|
 |--- exit (notification) ---------->|   bridge exits with code 0
```

Before it has answered `initialize`, a bridge MUST NOT send anything except the response to
`initialize`. The core waits **10 s** for that response; on timeout it kills the process tree
and counts the start as a crash (§12). After `shutdown`, the core sends no more requests and
kills the process tree if it has not exited 3 s after `exit` ([bridge §2.6]).

### 4.1 `initialize` [v1]

Request params:

```json
{
  "protocolVersions": ["1.2", "1.1", "1.0"],
  "core": { "name": "CamDeck", "version": "0.1.0" },
  "locale": "vi-VN",
  "dataDir": "E:\\Applications\\CamDeck\\data\\bridges\\fake",
  "logLevel": "info",
  "features": ["settings"]
}
```

`protocolVersions` is ordered newest first. The bridge picks the highest version it
supports with the same MAJOR ([bridge §2.3]).

Result:

```json
{
  "protocolVersion": "1.2",
  "bridge": { "id": "fake", "name": "CamDeck fake bridge", "version": "1.0.0" },
  "capabilities": {
    "account": { "loginFlows": ["user_input"], "multiAccount": false },
    "devices": { "list": true, "changeNotifications": true },
    "live": { "kinds": ["rtsp"] },
    "ptz": { "continuous": true, "presets": true, "absolute": false, "relative": false },
    "snapshot": true,
    "audio": { "listen": true, "talk": false },
    "playback": { "sd": false, "cloud": false },
    "events": { "kinds": ["motion"] },
    "privacy": true,
    "nightVision": true
  },
  "features": ["settings"]
}
```

If no common version exists, the bridge MUST answer with error −32001 and
`data: {"supported": ["2.0"]}`. The core then marks the bridge `INCOMPATIBLE` and does not
restart it.

Bridge capabilities are an **upper bound**. Each device reports a subset (§6). The core
MUST NOT call a method whose capability is absent, and a bridge MUST answer −32010 if it
happens anyway.

### 4.2 Versioning

- `MAJOR.MINOR`. MINOR adds optional fields, methods, notifications, enum values or error
  codes. Anything else is a MAJOR change.
- Receivers ignore unknown fields (§3). A sender MUST NOT rely on the peer understanding a
  field introduced in a MINOR above the negotiated one.
- **1.1** gives the audio capability fields a meaning: `capabilities.audio` of `initialize`
  and the optional `audio: { listen, talk }` of a `WireDevice` (§6). `listen: true` means the
  stream's records may include audio (types `4`, `5`, `6`, §7.3) and the core may play them
  (ADR-0015). `talk` stays `false` in every bridge: `audio.talk.open` remains reserved (§8).
  The fields existed in 1.0 but were always `false` or absent.
  **Compatibility:** a core offers `["1.1", "1.0"]`. A bridge that only knows 1.0 answers
  `protocolVersion: "1.0"` and reports no `audio` on its devices; the core then maps the
  device to `Capabilities.audio = None` (no speaker button). A 1.0 core talking to a 1.1
  bridge is answered with 1.0 and ignores the extra `audio` values.
- **1.1** also moves `events.subscribe`/`events.unsubscribe`/`event` (renamed `event.alarm`)
  from [reserved] to [v1] and adds `events.list`/`events.picture` (ADR-0016). A bridge with
  no alarms reports no `events` capability and answers every `events.*` method with −32010,
  which the core treats as "this account has no alarms", the same fallback shape as `audio`
  above.
- **1.2** adds the capability v2 flags (§5.2) and `settings.get`/`settings.set` (§8.1),
  ADR-0018. Every new flag is optional and defaults to `false`, so a 1.1 message is a valid
  1.2 message and a 1.1 bridge simply reports none of them.
  **Compatibility:** a core offers `["1.2", "1.1", "1.0"]`. The core MUST NOT call
  `settings.*` on a device whose flag for that key is absent, which covers every 1.1 bridge.

### 4.3 Features (1.2)

`initialize` params MAY carry `features`, the optional features the core understands, and the
result MAY carry `features`, the subset the bridge will use. An absent or empty list means
none. The bridge MUST echo only features the core offered, and the core ignores any other.
A bridge MUST NOT send a method, notification or field gated by a feature that was not
negotiated, and the core MUST NOT call one either. Features are not versions: they let a
bridge opt in to optional work without a protocol MINOR per bridge.

| Feature | Gates |
|---|---|
| `settings` | `settings.get`, `settings.set` (§8.1) |

Behaviour from 1.0 and 1.1 (audio records, `event.alarm`) stays gated by the negotiated
version and the capabilities, not by a feature.

## 5. Common types

| Type | JSON shape |
|---|---|
| `DeviceId` | string `"<bridgeId>:<vendorDeviceId>"`, stable across restarts and re-logins ([bridge §2.4]). The prefix MUST equal the bridge's `id`. Inside the core the id is stored as `bridge:<bridgeId>:<vendorDeviceId>`; the `bridge:` prefix never appears on the wire |
| `AccountId` | string, chosen by the bridge, stable |
| `SessionId` | string, chosen by the bridge, unique per process lifetime |
| `StreamName` | `"main"` \| `"sub"` \| other string advertised by the device |
| `Secret` | `{"secret": "<value>"}`: the only shape in which a secret may appear (§10) |
| `CredentialRef` | string `"bridge/<bridgeId>/<accountId>/<name>"`; names a secret held by the core. Not a secret itself |
| `Timestamp` | RFC 3339 string, UTC |
| `Velocity` | number in `[-1.0, 1.0]` |

### 5.1 Device

```json
{
  "id": "fake:CAM-0001",
  "accountId": "acc-1",
  "name": "Fake camera 1",
  "manufacturer": "Fake", "model": "FK-1", "firmware": "1.0",
  "online": true,
  "capabilities": {
    "live": { "streams": [
      { "name": "main", "codec": "h265", "width": 2560, "height": 1440 },
      { "name": "sub",  "codec": "h264", "width": 640,  "height": 360 } ] },
    "ptz": { "continuous": true, "presets": true },
    "snapshot": true,
    "events": { "kinds": ["motion"] }
  }
}
```

An absent capability means "not supported". `codec` is one of `h264`, `h265`, `mjpeg`.
A device MAY also carry `serial` and `wifiSignal` (Wi-Fi signal strength in percent, 0–100,
when the vendor reports it). The core shows the serial masked and never logs it.

### 5.2 Capability v2 flags (1.2)

`initialize` capabilities (the bridge's upper bound) and each device's `capabilities` MAY
carry these flags next to the 1.1 objects. Each is optional; absent means `false`. A receiver
MUST ignore a flag it does not know, so a later MINOR can add more.

| Flag | Shape | Meaning | Setting key (§8.1) |
|---|---|---|---|
| `audio.listen` / `audio.talk` | bool | as in 1.1 | — |
| `events` | object | as in 1.1 | — |
| `ptz.presets` / `ptz.tapToPoint` | bool | presets as in 1.0; `tapToPoint`: the camera can centre on a point of the picture | — |
| `ptz.presetNames` | bool | additive optional flag within 1.2 (a host that does not know it ignores it, as above; no version bump): `ptz.presets.list` answers with the camera's preset names, read-only. Without `presets` the core MUST NOT call goto, set, rename or remove (ADR-0059) | — |
| `playback.sd` / `playback.cloud` | bool | as in 1.0 | — |
| `playback.sdCard` | bool, optional | additive (ADR-0049) | `true` card read, `false` no card, absent unknown |
| `privacy` | bool | lens cover / privacy mode | `privacy` |
| `siren` | bool | sound the siren | `siren` |
| `alarmLight` | bool | strobe or white light | `alarmLight` |
| `imageFlip` | bool | flip the picture | `imageFlip` |
| `nightVision` | bool | night vision mode | `nightVision` |
| `nightVisionModes` | string[] | optional list of canonical modes (`smart`, `color`, `ir`, `off`) supported by the device | — |
| `detectionSensitivity` | bool | motion detection sensitivity | `detectionSensitivity` |
| `humanDetection` | bool | human detection on/off | `humanDetection` |
| `vehicleDetection` | bool | vehicle detection on/off | `vehicleDetection` |
| `defenceMode` | bool | arm/disarm or a defence schedule mode | `defenceMode` |
| `tracking` | bool | motion tracking | `tracking` |
| `deviceSettings` | `{ reboot?, storage?, statusLed? }` | device maintenance | `statusLed` |
| `clipExport` | bool | export a recorded clip | — |

The v2 flags only add fields: `audio`, `ptz`, `playback` and `events` keep their 1.1 shape.

## 6. Accounts and devices

### 6.1 Login flow [v1 for `user_input`]

`login.start` → zero or more `login.submit` → `complete`, or `login.cancel` at any time.

- `login.start` params `{ "flow": "user_input" }`. Result: a **step**.
- `login.submit` params `{ "loginId": "...", "values": { "<field>": "<string or Secret>" } }`.
  Result: the next step.
- `login.cancel` params `{ "loginId": "..." }`. Result: `null`.

Step shapes ([bridge §2.4]):

```json
{ "loginId": "l1", "step": "user_input",
  "fields": [ { "name": "username", "label": "Username", "kind": "text" },
              { "name": "password", "label": "Password", "kind": "secret" } ],
  "error": null }
{ "loginId": "l1", "step": "display_and_wait",
  "display": { "kind": "qr|code|url", "value": "..." }, "expiresAt": "..." }
{ "loginId": "l1", "step": "complete",
  "accountId": "acc-1", "displayName": "user@example.com",
  "credentials": { "token": { "secret": "..." } } }
```

Field kinds are `text`, `secret` and `captcha`. A `captcha` field carries
`"image": { "mime": "image/png|image/jpeg", "data": "<standard base64 of the file>" }`; the UI
shows the picture above a plain-text input and a "Tải mã khác" button. Submitting the field
empty asks the bridge for a new picture (it returns the same step with a new `image`); a wrong
answer also returns the step with a new `image` and `error` set. Fields of `kind: "secret"` and
`kind: "captcha"` are submitted as `Secret` objects, and neither the answer nor the image is
logged. On `complete` the core stores
each `credentials` value in Credential Manager under `bridge/<bridgeId>/<accountId>/<name>`
and forgets the plaintext. If Credential Manager is unavailable, the account works for the
current run only and the UI says so; nothing is written to disk. `display_and_wait` is
**[reserved]**: v1 has no UI for it, so the core answers that step with `login.cancel` and
shows an error.

### 6.2 Account methods

| Method | Params | Result | Status |
|---|---|---|---|
| `account.connect` | `{ accountId, credentials: { <name>: Secret } }` | `null`; state arrives via `account.state` | [v1] |
| `account.disconnect` | `{ accountId }` | `null` (keeps credentials) | [v1] |
| `account.logout` | `{ accountId }` | `null`; the core deletes stored credentials | [v1] |

Notifications from the bridge:

- `account.state` `{ accountId, state, message?, blockAutoReconnect? }` [v1]. `state` is one
  of `CONNECTING`, `CONNECTED`, `TRANSIENT_DISCONNECT`, `BAD_CREDENTIALS`, `LOGGED_OUT`,
  `UNKNOWN_ERROR` ([bridge §2.9]).
- `account.credentialsUpdated` `{ accountId, ref?, credentials: { <name>: Secret } }` [v1].
  Sent when a token is refreshed. Without `ref` it replaces the account credentials. With
  `ref` (CamDeck extension, MINOR-compatible) it stores a named secret, such as a per-device
  stream password, under `bridge/<bridgeId>/<accountId>/<ref>`, which `auth.credentialRef`
  (§7.1) can then name. `ref` matches `[a-z0-9._-]{1,64}`.

### 6.3 Device methods

| Method | Params | Result | Status |
|---|---|---|---|
| `devices.list` | `{ accountId? }` | `{ devices: Device[] }` | [v1] |

Notification `devices.changed` `{ added: Device[], updated: Device[], removed: DeviceId[] }` [v1].

## 7. Live streams

### 7.1 `stream.open` [v1]

Params:

```json
{ "deviceId": "fake:CAM-0001", "stream": "sub", "prefer": ["rtsp"] }
```

`prefer` lists the descriptor kinds the core can play, best first. The core sends
`["rtsp", "pipe"]` together with `pipeName` (§7.3). A bridge MUST answer with a kind from
`prefer`, or −32010 if it has none. Optional `key?: Secret` (`{"secret": "..."}`,
MINOR-compatible) supplies a per-device encryption key or verification code entered by the
user; the core stores it in its `SecretStore`, and the bridge MUST NOT persist it and MUST
keep it out of stderr (scrubbed per §11).

Result:

```json
{
  "sessionId": "s-17",
  "kind": "rtsp",
  "url": "rtsp://192.0.2.10:554/Streaming/Channels/102",
  "auth": { "username": "admin", "credentialRef": "bridge/fake/acc-1/cam-0001" },
  "codec": "h264",
  "expiresAt": null
}
```

| Field | Rule |
|---|---|
| `kind` | `rtsp` [v1] · `pipe` [v1] (§7.3) · `hls`, `flv`, `webrtc-whep` [reserved] |
| `url` | MUST NOT contain userinfo or secret query values. Credentials go in `auth`. The core rejects a URL with userinfo: that call fails with Internal and the tile retries with backoff |
| `auth` | absent, `{username?, credentialRef}` or `{username?, secret: Secret}`. `username` is plain text, not a secret. `credentialRef` MUST name the account credentials or a secret the bridge stored with `account.credentialsUpdated`. `secret` is for short-lived values only (for example a signed token); the core keeps it in memory for that session and never stores it |
| `expiresAt` | when set, the core calls `stream.open` again before this time (make-before-break) and then `stream.close` on the old session. A bridge with no expiry omits the field (it is absent on the wire, not `null`) |

RTSP is always played over TCP (RTP interleaved, ADR-0004). There is no transport field. A
bridge whose camera needs UDP cannot be served in v1 and answers −32010.

### 7.2 Other stream methods

| Method / notification | Params | Status |
|---|---|---|
| `stream.close` (request) | `{ sessionId }` → `null` | [v1] |
| `stream.keepalive` (request) | `{ sessionId }` → `{ expiresAt? }`; −32602 for an unknown or ended session | [reserved] (a bridge MAY implement it) |
| `stream.ended` (notification, bridge → core) | `{ sessionId, reason: "expired\|offline\|kicked\|auth\|error", message? }` | [v1] |

On `stream.ended` the core treats the tile as disconnected and reconnects through
`stream.open` with backoff (architecture §4.9), **except** when `reason` is `"auth"`
(MINOR-compatible), emitted when a stream fails because the device verification code or
encryption key is wrong or missing. On `"auth"` the core does not retry automatically; instead
it prompts the user for the camera's verification code (a login-like per-camera prompt in the
UI) and reopens with `key`. While it retries, the tile shows `"offline"` as "camera offline"
and `"kicked"` as "opened elsewhere"; any other reason shows as a stream error. Session ids are scoped to one bridge
process: after a bridge restart the core never sends `stream.close` for a session id issued
by the previous process. A bridge MUST answer `stream.close` for an unknown session id with
`null` (idempotent).

### 7.3 `pipe` framing [v1]

For `kind: "pipe"` the **core** creates the named pipe
(`\\.\pipe\camdeck-<bridgeId>-<random>`, ACL limited to the current user) and passes its name
in the `stream.open` params as `pipeName`; the bridge connects as a client and writes. This
keeps pipe naming and access control on the core side. The bridge MUST accept only a name that
starts with `\.\pipe\camdeck-`, has no further `\` or `/` and is at most 200 characters
(else −32602). The `url` of the result is the same name and the core ignores it. The core
SHOULD listen again after the client disconnects, so a bridge that restarts its media process
can connect again and write a new codec config record first. Records: `[u32 len LE][u8 type][u64 pts_us LE][payload]`, where
`len` counts type + pts + payload. Types: `1` H.264 Annex B AU, `2` H.265 Annex B AU,
`3` codec config, `4` AAC, `5` G.711 µ-law, `6` G.711 A-law, `255` end ([bridge §2.5]).

## 8. PTZ, snapshot, events, audio, playback

| Method | Params → Result | Status |
|---|---|---|
| `ptz.move` | `{ deviceId, pan, tilt, zoom, timeoutMs }` → `null`. Velocities in `[-1,1]`. The bridge MUST stop the motion after `timeoutMs` (default 1000) without a new `ptz.move` ([bridge §2.6]). | [v1] |
| `ptz.stop` | `{ deviceId }` → `null` | [v1] |
| `ptz.point` | `{ deviceId, x, y }` → `null`. Normalized image coordinates in `[0, 1]` (`(0, 0)` top-left, `(1, 1)` bottom-right). Gated on `ptz.tapToPoint`. | [v1] (1.2) |
| `ptz.presets.list` | `{ deviceId }` → `{ presets: [{ id, name }] }`. Allowed when the device has `ptz.presets` or `ptz.presetNames`. | [v1] |
| `ptz.presets.goto` | `{ deviceId, presetId }` → `null` | [v1] |
| `ptz.presets.set` | `{ deviceId, presetId?, name? }` → `{ presetId }`. Saves the current camera position as a preset. Optional: bridges that do not support it answer −32010. | [v1] (optional) |
| `ptz.presets.remove` | `{ deviceId, presetId }` → `null`. Deletes a saved preset. Optional: bridges that do not support it answer −32010. | [v1] (optional) |
| `ptz.presets.rename` | `{ deviceId, presetId, name }` → `null`. Renames an existing preset without moving or overwriting its position. Optional and additive: it was added inside protocol 1.2 without a version bump, and a bridge that does not know it answers −32601 or −32010, which the host maps to not supported. A bridge whose vendor can only address presets by name must refuse an ambiguous (shared) name with a vendor error instead of guessing. The EZVIZ bridge's real HTTP client answers −32010 for set, rename and remove: its vendor endpoints are unverified, so names there stay in Peeper. | [v1] (optional) |
| `events.subscribe` | `{ deviceIds, kinds? }` → `{ subscriptionId }` | [v1] (ADR-0016, MINOR-compatible, 1.1) |
| `events.unsubscribe` | `{ subscriptionId }` → `null` | [v1] |
| `event.alarm` (notification, bridge → core) | `{ subscriptionId, alarm: Alarm }` | [v1] |
| `events.list` | `{ deviceId, limit, before?, after? }` (with `after` and `before` a bridge MAY answer `after <= at < before` from the vendor's own list instead of its cache, ADR-0037; one that ignores `after` answers as before and the core filters by time) → `{ alarms: Alarm[] }`, newest first | [v1] |
| `events.picture` | `{ deviceId, alarmId }` → `{ mime, data (base64, ≤ 2 MB decoded) }` or `{ mime, url, auth? }`, same shape as `snapshot.get`'s result | [v1] |
| `audio.talk.open` | `{ deviceId, codec }` → descriptor like `stream.open` | [reserved]: `audio.talk` stays `false` in every bridge, so it is never called |
| `playback.list` | `{ deviceId, from, to, source? }` → `{ segments: [{ from, to }] }` | [v1] |
| `playback.open` | `{ deviceId, from, to, source?, prefer, pipeName?, key? }` → descriptor like `stream.open` | [v1] |
| `settings.get` | `{ deviceId, key }` → `{ key, value }` | [v1] (1.2, §8.1) |
| `settings.set` | `{ deviceId, key, value }` → `{ key, value, unverified? }`, the value now in effect | [v1] (1.2, §8.1) |
| `device.reboot` | `{ deviceId }` → `null` | [v1] (1.2, §8.2) |
| `device.storage` | `{ deviceId }` → `{ cards: StorageCard[] }` | [v1] (1.2, §8.2) |

An `Alarm` is `{ id, deviceId, kind, at, hasPicture }`. `kind` is one of `motion`, `person`,
`vehicle`, `sound`, `doorbell`, or another vendor string the core does not yet name (shown as
`Other` on the core side, ADR-0016). `id` is unique and stable per device, so the core can
dedup an alarm it already has (for example after a reconnect replays recent history).
`events.subscribe` with an empty `deviceIds` subscribes to every device of the account; an
empty `kinds` subscribes to every kind the device reports. The core subscribes once, with
both empty, right after `account.connect` succeeds, and never calls `events.unsubscribe` in
v1 (the subscription ends when the bridge process does). A bridge MAY ignore `deviceIds`/
`kinds` it does not distinguish and send every alarm regardless; the core filters again
client-side against the user's per-camera/per-kind settings. A bridge with no alarms
(`capabilities.events` absent) answers every `events.*` method with −32010, which the core
treats as "this account has no alarms" and does not retry.

`from` and `to` are RFC 3339 UTC strings. `source` is `"sd"` (default) or `"cloud"`; a bridge
without it answers −32010. `playback.list` returns the recorded segments clipped to the
range, sorted and merged. `playback.open` plays `[from, to]` through the same descriptor,
optional `key?: Secret`, and `stream.ended` rules as live (§7). Seeking is a new `playback.open` with a new `from`; there
is no seek method. When the range has been played the bridge sends `stream.ended` with reason
`expired`. A bridge MAY cap the range (EZVIZ: 7 days, else −32602).

The core sends `ptz.move` again every 500 ms while the user holds a control, and `ptz.stop`
on release. The bridge's own timeout is only the safety net.

### 8.1 Settings (1.2)

`settings.get` and `settings.set` read and change one device setting. `key` is one of a closed
set; a new setting is a new key (a MINOR), not a new method. The value's JSON type is fixed
by the key:

| Key | Value | Flag |
|---|---|---|
| `privacy`, `siren`, `alarmLight`, `imageFlip`, `humanDetection`, `vehicleDetection`, `tracking`, `statusLed` | boolean (on/off) | the flag of the same name; `statusLed` is `deviceSettings.statusLed` |
| `detectionSensitivity` | integer 1–6 (vendor scale) | `detectionSensitivity` |
| `nightVision` | string (`smart`, `color`, `ir`, `off`) | `nightVision` |
| `defenceMode` | string, vendor mode name | `defenceMode` |

The core sends `settings.*` only when `settings` was negotiated (§4.3). It MUST NOT send a
key whose flag the device does not report, nor a value of the wrong
JSON type; it checks both before sending. A bridge answers −32010 for a key it does not
support on that device and −32602 for a wrong value. `settings.set` returns the value the
camera now uses, which MAY differ from the one sent (for example a clamped level).

A result MAY carry `unverified: true` (additive, omitted when false): the bridge wrote the value
but could not check the way it wrote it, so the read-back that matched is no proof the camera
reads the value the same way. The core logs it and the app MAY show a non-blocking hint; the
write is not refused or undone because of it. Legacy: it was added for an EZVIZ `detectionArea`
whose packed layout was a guess. That layout is confirmed now, so no bridge sets the field;
it stays in the protocol for other bridges.

When a bridge gets a `detectionArea` reply from the camera or cloud that it cannot turn into a
valid area, it answers −32050 with `vendorCode` naming the check that refused it, so the app can
say what went wrong. These codes are additive (no version change); the app shows any other
`vendorCode` as a plain vendor error.

| `vendorCode` | The reply |
|---|---|
| `area:noGrid` | holds no grid (width, height and area) |
| `area:gridSize` | has a width or height that is missing, not a number or out of range |
| `area:notMasks` | has an area that is neither decimal row masks nor base64 row words |
| `area:maskCount` | has a different number of row masks than the height (for base64 words: not exactly `height * 4` bytes) |
| `area:maskTooWide` | has a row mask with more bits than the width |

### 8.2 Device maintenance (1.2)

`device.reboot` restarts the device and returns once the vendor accepted the request; the
device then drops offline for a while. `device.storage` reads the state of each storage card.
Both are methods, not setting keys: a restart is an action with no value to read back, and
storage is a list of records, which does not fit one typed value per key (§8.1). The core
sends them only when the device reports `deviceSettings.reboot` / `deviceSettings.storage`;
a bridge answers −32010 otherwise.

A `StorageCard` is `{ index, name?, state, totalBytes?, freeBytes?, formatProgress? }`.
`state` is one of `normal`, `unformatted`, `formatting`, `absent`, `error`. Sizes are bytes
and only present when the vendor reports them. An empty `cards` list means the device reports
no card slot data. SD format is not part of 1.2.

## 9. Health

- `$/ping` (request, core → bridge) `{}` → `{}` [v1]. Sent every 10 s while `RUNNING`, with
  a 10 s reply timeout. A bridge MUST answer it concurrently with other work (§3).
- **Any** inbound message (response, notification or ping reply) resets the miss counter.
- While a `login.*` request is outstanding (up to its 60 s timeout), missed pings are not
  counted, so a bridge blocked inside a slow vendor login is not killed.
- Otherwise three missed answers in a row count as a hang (§12).
- `$/log` is not defined. Logs go to stderr.

### 9.1 Mapping to core traits (informative)

| Core trait call | Bridge method |
|---|---|
| `Provider::devices` | `devices.list` |
| `Provider::changes` | `devices.changed`, `account.state`, supervisor state |
| `LiveStream::open/close` | `stream.open` / `stream.close` |
| `Ptz::continuous_move/stop` | `ptz.move` (repeated) / `ptz.stop` |
| `Ptz::point` | `ptz.point` (gated on `ptz.tapToPoint`) |
| `Ptz::presets/goto_preset/set_preset/remove_preset/rename_preset` | `ptz.presets.list` / `ptz.presets.goto` / `ptz.presets.set` / `ptz.presets.remove` / `ptz.presets.rename` |
| `Snapshot::snapshot` | `snapshot.get` |
| `Events::list/picture` | `events.list` / `events.picture` |
| `ProviderEvent::Alarm` | `event.alarm` (after an implicit `events.subscribe` to every device/kind at account connect) |
| `BridgeProvider` login/account methods (inherent, not a core trait) | `login.*`, `account.*` |

ADR-0016: `events.*` moved from reserved to v1 once `camdeck-bridge-ezviz` had a real
implementation to call it. The core subscribes to every device and kind right after
`account.connect` succeeds; there is no per-tile subscribe/unsubscribe in v1 (the UI's
per-camera/per-kind notification settings filter client-side, not at the bridge).

## 10. Errors

JSON-RPC error objects. `message` is English and for logs. The core localizes from `code`
([bridge §2.7]).

| Code | Name | `data` | Core behaviour |
|---|---|---|---|
| −32601 | Method not found | — | **NotSupported**, same as −32010: hide the control. Never a protocol violation |
| −32700 / −32600 / −32602 | JSON-RPC standard | — | from the bridge in reply to a well-formed core request: protocol violation (§12) |
| −32001 | UnsupportedProtocolVersion | `{ supported: [..] }` | `INCOMPATIBLE`, no restart |
| −32010 | NotSupported | `{ capability }` | hide control |
| −32020 | AuthRequired | `{ accountId?, userAction? }` | ask the user |
| −32030 | DeviceOffline | `{ deviceId }` | tile "Offline", retry with backoff |
| −32031 | Timeout | — | retry |
| −32040 | RateLimited | `{ retryAfterMs }` | wait, then retry |
| −32050 | VendorError | `{ vendorCode?, vendorMessage? }` | show message (`area:*` codes: §8.1) |
| −32099 | Internal | — | retry with backoff |

## 11. Credentials and redaction

- A secret appears on the wire **only** as `{"secret": "..."}` ([bridge §2.8]). This lets the
  core mask secrets in protocol traces structurally.
- The bridge MUST NOT write any secret to stderr, to files in `dataDir` or to any other
  place. The core also scans bridge stderr for every secret it has sent to that bridge and
  masks it. A bridge that leaks fails conformance.
- `credentialRef` values are opaque names. They are not secrets.
- `username` values are not secrets; the core still logs them only at DEBUG.
- Tokens a bridge obtains or refreshes MUST be sent to the core with
  `account.credentialsUpdated`, not cached on disk.

## 12. Supervision (what the core does)

States ([bridge §2.9]): `STARTING`, `RUNNING`, `INCOMPATIBLE`, `CRASHED`, `BACKOFF`,
`DISABLED`.

| Event | Result |
|---|---|
| Process exit, `initialize` not answered in 10 s, 3 missed pings (§9), stdin write blocked for 5 s, protocol violation (non-protocol stdout, oversized frame, invalid JSON, > 64 outstanding requests) | kill the job → `CRASHED` → `BACKOFF` |
| Backoff | 1 s, doubling, capped at 5 min, ±20 % jitter. Reset after 10 min `RUNNING` |
| 5 crashes within 10 min | `DISABLED` until the user retries |
| Restart | replay `initialize`, `initialized`, then `account.connect` for each account with stored credentials that is not in `BAD_CREDENTIALS` or `blockAutoReconnect`. **Streams are not replayed** |
| Request timeout (10 s; `stream.open` / `playback.open` 15 s; `playback.list` / `login.*` 60 s) | that call fails with Timeout; no state change |
| stderr | lines cut at 8 KiB, 64 KiB/s rate cap with a drop marker, 10 MB per day per bridge; the log file holds one UTC day and the previous day is kept as `.log.1` |

An `rtsp` session that is already playing does not depend on the bridge process and keeps
playing during a restart. The tile calls `stream.open` again only when its own state machine
needs a new source (drop, stall, `expiresAt`, `stream.ended`). If the bridge is not
`RUNNING` at that moment, the tile waits in "bridge unavailable" until it is
(architecture §4.9).

## 13. Conformance

`camdeck-bridge-conformance --bridge <exe> [--fixture <file>]` starts `<exe> --stdio --fake`
and runs these checks ([bridge §2.10]). A bridge is conformant if all applicable checks pass.

1. Framing: valid Content-Length framing; nothing but protocol on stdout.
2. Every message validates against the JSON Schema.
3. `initialize` negotiation picks the highest common version. An offer of only `["99.0"]`
   yields −32001 with `data.supported`.
4. Unknown fields and unknown notifications are ignored; unknown methods yield −32601.
5. Login with the fixture's fake credentials reaches `complete`; `devices.list` returns
   devices with ids prefixed by `<bridgeId>:`, and device capabilities are a subset of
   bridge capabilities.
6. `stream.open` returns a descriptor of a kind from `prefer`, with no userinfo in the URL
   and `auth` in one of the allowed shapes. (Opening the descriptor and receiving a frame
   is a CamDeck integration test, not a conformance check.)
7. Calls on absent capabilities yield −32010.
8. A sentinel secret submitted at login never appears on stderr or in `dataDir`.
9. PTZ safety timeout. In `--fake` mode a bridge MUST send the notification
   `$/fake.ptzState { deviceId, moving: bool, at: Timestamp }` whenever a simulated device
   starts or stops moving. The check sends one `ptz.move` with `timeoutMs: 1000` and no
   follow-up, and passes if `moving: false` for that device arrives within 1500 ms of the
   move response. `$/fake.*` notifications MUST NOT be sent outside `--fake` mode; the core
   ignores them.
10. `shutdown` → `exit` ends the process with code 0 within 3 s.
11. A frame carrying invalid JSON yields a −32700 response with `"id": null`, and the bridge
    still answers `$/ping` afterwards.
12. Closing stdin ends the process within 3 s.
13. A header announcing a frame above 4 MiB (§3) ends the process before the body is read
    (the check never sends the body).
14. Features (§4.3): offered `["settings", "x-conformance-unknown"]`, the bridge echoes a
    subset and never the unknown one; offered none, it echoes none.
15. Events (§8): without `capabilities.events`, `events.subscribe` and `events.list` yield
    −32010. With it, `events.subscribe` returns a `subscriptionId`, `events.list` on a device
    with `events` returns well-formed alarms for that device, newest first, and
    `events.unsubscribe` succeeds.
16. Audio: `audio` flags are booleans, and `audio.talk.open` on a device without
    `audio.talk` yields −32010.
17. Detection area (1.3, §8.1), for a bridge with the `detectionArea` capability (else not
    applicable): on a device without `detectionArea`, `settings.get` of
    `detectionArea` yields −32010. On a device with it, the value is a valid area, a
    `settings.set` with the wrong `rows` yields −32602, and a second `settings.get` returns
    the area unchanged.

Check 4 also sends a sentinel value in the unknown method's params and fails if the error
echoes it. `camdeck-bridge-fake` (crate `camdeck-bridge-testkit`, which also builds
`camdeck-bridge-conformance`) is the reference implementation and MUST pass every check in
CI; so MUST every bridge in the workspace (`tests/conformance.rs` in its crate).

## 14. Example transcript (framing headers omitted)

```json
→ {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersions":["1.0"],"core":{"name":"CamDeck","version":"0.1.0"},"locale":"vi-VN","dataDir":"…","logLevel":"info"}}
← {"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"1.0","bridge":{"id":"fake","name":"CamDeck fake bridge","version":"1.0.0"},"capabilities":{"account":{"loginFlows":["user_input"]},"devices":{"list":true,"changeNotifications":true},"live":{"kinds":["rtsp"]},"ptz":{"continuous":true,"presets":true},"snapshot":true}}}
→ {"jsonrpc":"2.0","method":"initialized","params":{}}
→ {"jsonrpc":"2.0","id":2,"method":"account.connect","params":{"accountId":"acc-1","credentials":{"token":{"secret":"FAKE-TOKEN"}}}}
← {"jsonrpc":"2.0","id":2,"result":null}
← {"jsonrpc":"2.0","method":"account.state","params":{"accountId":"acc-1","state":"CONNECTED"}}
→ {"jsonrpc":"2.0","id":3,"method":"devices.list","params":{}}
← {"jsonrpc":"2.0","id":3,"result":{"devices":[{"id":"fake:CAM-0001","accountId":"acc-1","name":"Fake camera 1","online":true,"capabilities":{"live":{"streams":[{"name":"main","codec":"h265"},{"name":"sub","codec":"h264"}]},"ptz":{"continuous":true}}}]}}
→ {"jsonrpc":"2.0","id":4,"method":"stream.open","params":{"deviceId":"fake:CAM-0001","stream":"sub","prefer":["rtsp"]}}
← {"jsonrpc":"2.0","id":4,"result":{"sessionId":"s-1","kind":"rtsp","url":"rtsp://127.0.0.1:8554/fake1-sub","codec":"h264"}}
→ {"jsonrpc":"2.0","id":5,"method":"ptz.move","params":{"deviceId":"fake:CAM-0001","pan":0.5,"tilt":0,"zoom":0,"timeoutMs":1000}}
← {"jsonrpc":"2.0","id":5,"result":null}
→ {"jsonrpc":"2.0","id":6,"method":"ptz.stop","params":{"deviceId":"fake:CAM-0001"}}
← {"jsonrpc":"2.0","id":6,"result":null}
→ {"jsonrpc":"2.0","id":7,"method":"shutdown","params":null}
← {"jsonrpc":"2.0","id":7,"result":null}
→ {"jsonrpc":"2.0","method":"exit","params":null}
```

---

## Appendix A. Reference bridge: EZVIZ

`camdeck-bridge-ezviz` is the first real bridge. It uses `camdeck-bridge/1` as written above. It adds no field and no error code of its own; it needs protocol 1.1 to report `audio.listen` (§4.2) and answers 1.2, but reports no v2 control flags yet, so the core never sends it `settings.*`. It implements the `pipe` descriptor (§7.3), `stream.*` and `playback.*`. This appendix only records the values it chooses within the protocol.

Manifest: `id = "ezviz"`, `exec = "camdeck-bridge-ezviz.exe"`, installed at `<camdeck.exe dir>\bridges\ezviz\` (architecture §2.2).

**Capabilities** (`initialize` result)

| Area | Value |
|---|---|
| `account` | `loginFlows: ["user_input"]`, `multiAccount: true` |
| `devices` | `list: true`, `changeNotifications: true` |
| `ptz` | `continuous: true`, `presets: true` |
| `snapshot` | `false` |
| `live` | `kinds: ["pipe"]`; each device lists `main` and `sub` (H.264) |
| `playback` | `sd: true`, `cloud: false` |

**Login.** `login.start` with `flow: "user_input"` returns a `user_input` step with three fields:

| Field | Label | Secret |
|---|---|---|
| `account` | Email hoặc số điện thoại | no |
| `password` | Mật khẩu | yes |
| `region` | Khu vực (để trống nếu không rõ) | no |

When EZVIZ asks for a second factor, `login.submit` returns a second `user_input` step with one secret field, `smsCode`. A wrong code returns the same step again with `error` set. When sending the code (vendor code `1141`) or login itself (`1015`) needs a CAPTCHA, `login.submit` returns a `user_input` step with one `captcha` field, `imageCode`, labelled "Nhập mã trong ảnh", holding the image from EZVIZ (§6.1). The right answer retries the original request (the code is sent and the `smsCode` step follows, or login goes on); a wrong one returns a new image with an error. If the image cannot be fetched, the password step comes back with a Vietnamese error. If a submit fails before EZVIZ answers (`OFFLINE`, `TIMEOUT` or `RATE_LIMITED`), the bridge keeps the login on the same step, so the app shows that step again and the user can send it once more. Other vendor errors keep `data.vendorCode` for −32050 per §10. Wire details are in `docs/recon/ezviz-protocols.md` §8.7.

**Credentials.** The `complete` step carries the credential names `sessionId`, `refreshSessionId`, `apiDomain` and `featureCode`. The core stores them as in §6.1. The password is never stored. When the bridge refreshes the session it sends the new values with `account.credentialsUpdated`.

**Ids.**

- Account id: `ezv-` followed by the first 12 hex characters of the MD5 of the trimmed, lower-cased account name. The id is stable across logins and does not reveal the account name.
- Device id: `ezviz:<SERIAL>`. The core does not parse it. The camera serial is in `WireDevice.serial`, and the app matches cloud and LAN cameras on it.

**PTZ.** `ptz.move` follows §8 and keeps the safety rule: `timeoutMs` defaults to 1000 and is clamped to 100..=10000. The bridge sends the stop command itself when the timer ends. `ptz.stop` stops at once. The vector's dominant axis picks the direction, and its magnitude maps to EZVIZ speed 1..=10 (pyezvizapi's range). `ptz.point` sends `PUT /v3/iot-feature/action/{SERIAL}/Video_1/1/PTZManualCtrl/CtrlPTZ3DPosition` with `positionPoint: { x, y }` in `0.0..=1.0` for cameras that advertise `ptz.tapToPoint`.

**Presets.** The bridge implements the preset methods, so `initialize` reports `presets: true`. With the real cloud every PTZ device reports `ptz.presetNames: true`: `ptz.presets.list` reads the names from the cloud's preset list, a read-only call checked live under Q-13 (`docs/recon/ezviz-preset-names.md`). Names are stripped of control and bidi characters and capped at 64 characters. Goto, set, rename and remove stay unverified, so devices report `ptz.presets: false` and those methods return `NOT_SUPPORTED` unless the developer env flag turns them on. `--fake` fixtures have full presets.

**Audio.** The helper's PS stream carries G.711 or AAC audio next to the video. The bridge reports `audio: { listen: true, talk: false }` for every camera, because the EZVIZ device list has no audio flag. Audio records use the same PTS clock as video (§7.3). Talk is not offered: the H8c has no documented LAN backchannel (`docs/recon/ezviz-talk.md`).

**Live and SD playback.** Media comes from the separate 32-bit helper `ezviz-cas.exe` next to the bridge. The bridge spawns one helper per stream session (`live`, or `playback --begin --end` in unix seconds, or `search` for `playback.list`). It sends the request (session ids, feature code, serial, channel, stream) as one JSON line on the helper's stdin, never in argv or the environment. The helper connects to the core's pipe and writes §7.3 records. The bridge reads only the first line of its stderr (fixed text, secrets scrubbed, at most 160 characters) for the `message` of `stream.ended`.

- `stream.open`: `prefer` MUST contain `pipe` (else −32010) and `pipeName` is required. `stream` is `main` (EZVIZ stream 1) or `sub` (stream 2). Result: `{ sessionId: "s-<n>", kind: "pipe", url: <pipeName>, codec: "h264" }`, with `expiresAt` absent. An unknown device is −32602; a bridge started without a helper answers −32099.
- `stream.keepalive` answers `{}` for a live session and −32602 for an unknown or ended one. `stream.close` kills the helper and answers `null` after it is gone, also for an unknown id.
- Supervision: when a helper exits, the bridge starts it again after 0.5 s, 1 s and 2 s, re-reading the session id each time (except on an encryption-key auth failure, which ends immediately without respawning). A restarted live helper begins with a new codec config record; a restarted playback helper resumes from `[max(begin, last_delivered - overlap), end]` (with an overlap of 2 s) rather than replaying from `begin`. The fourth exit within 60 s ends the session with `stream.ended`, and so does the second helper in a row that exits within 5 s of its spawn with the same stderr reason (ADR-0021). `reason` is `offline` when the helper's message says so, `kicked` when it says kicked, `auth` when the encryption key is wrong or missing, else `error`. A playback helper that exits 0 ends with `expired` and `"playback range finished"`.
- `playback.list` runs `search` (60 s limit; −32050 on failure, −32031 on timeout). `playback.open` is `source: "sd"` only, stream 1, range 7 days at most.
- No snapshot: the cloud has no still-picture call, so `snapshot.get` is −32010 and devices report `snapshot: false`.
- Encrypted streams try the supplied `key` first, else the cloud `encryptkey`. If decryption fails (`Undecidable`), `ezviz-cas` exits with `"encryption key wrong or missing"`, the bridge emits `stream.ended` with `reason: "auth"` immediately (without respawning), and the UI offers a login-like `"Nhập mã xác minh"` prompt that saves the code in `SecretStore` and reopens the stream with `key`.
- On `shutdown` and at exit every helper is stopped.

**`--fake`.** `camdeck-bridge-ezviz --stdio --fake` replaces the HTTPS client with a fixture (`src/camdeck-bridge-ezviz/fixtures/fake.json`), so the conformance runner (§13) exercises the real session, device and PTZ code. In this mode the bridge also sends the notification `$/fake.ptzState` with `{ deviceId, moving, at }` on every PTZ start and stop, so the runner can check that a missing stop ends the motion within 1500 ms. It is for tests only, and a normal run never sends it. In this mode the helper is the bridge executable itself run as `camdeck-bridge-ezviz --fake-helper <live|playback|search>`: it writes a scripted H.264 stream (config, IDR, then P frames; the serial `FAKECRASH001` crashes after 3 records, `FAKEOFFLINE01` fails as offline) and a scripted `search` answer.
