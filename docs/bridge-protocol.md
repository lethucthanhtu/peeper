# camdeck-bridge/1 — bridge protocol specification

Status: normative, version **1.0** (2026-11-22). Source: [prior-art-and-bridge-protocol §2]
(`docs/recon/prior-art-and-bridge-protocol.md`), adopted by ADR-0003 and ADR-0010.
Machine-readable source of truth: `src/camdeck-bridge-proto/schema/camdeck-bridge-1.schema.json`
(JSON Schema 2020-12). If this text and the schema disagree, the schema wins and this text is
a bug.

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119.

"Core" means `camdeck.exe` (the `camdeck-bridge-host` crate). "Bridge" means a separate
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
   specified so bridges can be written now. The v1 core does not call them yet and answers
   unexpected ones with −32601.

## 2. Packaging and launch

### 2.1 Manifest

Each bridge lives in `<camdeck.exe dir>\bridges\<id>\` with a `bridge.toml`:

```toml
id = "fake"                       # [a-z0-9-]{1,32}, unique, used in device ids
name = "CamDeck fake bridge"
version = "1.0.0"                 # bridge's own semver
protocol = { min = "1.0", max = "1.0" }
exec = "camdeck-bridge-fake.exe"  # relative to the manifest directory
brands = ["Fake"]                 # display only
memory_limit_mb = 128             # optional; the core caps it at 256
```

The core MUST reject a manifest whose `exec` resolves outside the manifest directory.

### 2.2 Process

- The core starts `<exec> --stdio` with no console window, inside a Job Object that kills the
  process tree when the core exits ([bridge §2.2]). The working directory is the bridge
  `dataDir`.
- A bridge MUST also accept `--stdio --fake`. In that mode it serves deterministic
  simulated devices with no network access. The conformance suite uses this mode (§13).
- A bridge MUST NOT open a window, show UI or read the console.

## 3. Transport

- **Framing.** LSP-style base protocol on stdin/stdout ([bridge §2.1]). Each message is
  `Content-Length: <n>\r\n\r\n<n bytes of UTF-8 JSON>`. `Content-Type` MAY be sent and is
  ignored. No other headers are defined.
- **Payload.** JSON-RPC 2.0 (requests, responses, notifications). Batches MUST NOT be sent.
- **stdout carries protocol only.** Any other byte on stdout is a protocol violation (§12).
- **stderr carries logs**, one JSON object per line:
  `{"ts":"<RFC3339>","level":"error|warn|info|debug|trace","msg":"...","fields":{...}}`.
  Lines longer than 8 KiB are truncated by the core. Non-JSON lines are kept as plain text.
- **Limits.** A message MUST NOT exceed 4 MiB. A side MUST NOT have more than 64
  outstanding requests to the other.
- **Ids.** Request ids are integers or strings, unique per sender per process lifetime.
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
`initialize`. After `shutdown`, the core sends no more requests and kills the process tree
if it has not exited 3 s after `exit` ([bridge §2.6]).

### 4.1 `initialize` [v1]

Request params:

```json
{
  "protocolVersions": ["1.0"],
  "core": { "name": "CamDeck", "version": "0.1.0" },
  "locale": "vi-VN",
  "dataDir": "C:\\Users\\me\\AppData\\Roaming\\CamDeck\\bridges\\fake",
  "logLevel": "info"
}
```

`protocolVersions` is ordered newest first. The bridge picks the highest version it
supports with the same MAJOR ([bridge §2.3]).

Result:

```json
{
  "protocolVersion": "1.0",
  "bridge": { "id": "fake", "name": "CamDeck fake bridge", "version": "1.0.0" },
  "capabilities": {
    "account": { "loginFlows": ["user_input"], "multiAccount": false },
    "devices": { "list": true, "changeNotifications": true },
    "live": { "kinds": ["rtsp"] },
    "ptz": { "continuous": true, "presets": true, "absolute": false, "relative": false },
    "snapshot": true,
    "audio": { "listen": false, "talk": false },
    "playback": { "sd": false, "cloud": false },
    "events": { "kinds": ["motion"] }
  }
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

## 5. Common types

| Type | JSON shape |
|---|---|
| `DeviceId` | string `"<bridgeId>:<vendorDeviceId>"`, stable across restarts and re-logins ([bridge §2.4]) |
| `AccountId` | string, chosen by the bridge, stable |
| `SessionId` | string, chosen by the bridge, unique per process lifetime |
| `StreamName` | `"main"` \| `"sub"` \| other string advertised by the device |
| `Secret` | `{"secret": "<value>"}`: the only shape in which a secret may appear (§10) |
| `CredentialRef` | string; names a secret held by the core |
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

Fields of `kind: "secret"` are submitted as `Secret` objects. On `complete` the core stores
each `credentials` value in Credential Manager and forgets the plaintext. `display_and_wait`
is **[reserved]**: v1 has no UI for it.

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
  stream password, under `bridge/<bridgeId>/<accountId>/<ref>`, which `credentialRef`
  can then name.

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

`prefer` lists the descriptor kinds the core can play, best first. The v1 core always sends
`["rtsp"]`. A bridge MUST answer with a kind from `prefer`, or −32010 if it has none.

Result:

```json
{
  "sessionId": "s-17",
  "kind": "rtsp",
  "url": "rtsp://192.0.2.10:554/Streaming/Channels/102",
  "transport": "tcp",
  "auth": { "credentialRef": "bridge/fake/acc-1/cam-0001" },
  "codec": "h264",
  "expiresAt": null
}
```

| Field | Rule |
|---|---|
| `kind` | `rtsp` [v1] · `hls`, `flv`, `webrtc-whep`, `pipe` [reserved] |
| `url` | MUST NOT contain userinfo or secret query values. Credentials go in `auth` |
| `transport` | `tcp` (default) or `udp`; rtsp only |
| `auth` | absent, `{credentialRef}` or `{secret: Secret}` (only if the secret is short-lived, for example a signed token) |
| `expiresAt` | when set, the core calls `stream.open` again before this time |

### 7.2 Other stream methods

| Method / notification | Params | Status |
|---|---|---|
| `stream.close` (request) | `{ sessionId }` → `null` | [v1] |
| `stream.keepalive` (request) | `{ sessionId }` → `{ expiresAt }` | [reserved] |
| `stream.ended` (notification, bridge → core) | `{ sessionId, reason: "expired\|offline\|kicked\|error", message? }` | [v1] |

On `stream.ended` the core treats the tile as disconnected and reconnects through
`stream.open` with backoff.

### 7.3 `pipe` framing [reserved]

For `kind: "pipe"` the result has `pipeName` (`\\.\pipe\camdeck-<bridgeId>-<sessionId>`),
created by the bridge. Records: `[u32 len LE][u8 type][u64 pts_us LE][payload]`, where
`len` counts type + pts + payload. Types: `1` H.264 Annex B AU, `2` H.265 Annex B AU,
`3` codec config, `4` AAC, `5` G.711 µ-law, `6` G.711 A-law, `255` end ([bridge §2.5]).

## 8. PTZ, snapshot, events, audio, playback

| Method | Params → Result | Status |
|---|---|---|
| `ptz.move` | `{ deviceId, pan, tilt, zoom, timeoutMs }` → `null`. Velocities in `[-1,1]`. The bridge MUST stop the motion after `timeoutMs` (default 1000) without a new `ptz.move` ([bridge §2.6]). | [v1] |
| `ptz.stop` | `{ deviceId }` → `null` | [v1] |
| `ptz.presets.list` | `{ deviceId }` → `{ presets: [{ id, name }] }` | [v1] |
| `ptz.presets.goto` | `{ deviceId, presetId }` → `null` | [v1] |
| `ptz.presets.set` / `ptz.presets.remove` | `{ deviceId, presetId?, name? }` → `{ presetId }` / `null` | [reserved] |
| `snapshot.get` | `{ deviceId, maxWidth? }` → `{ mime, data (base64, ≤ 2 MB decoded) }` or `{ mime, url, auth? }` | [v1] |
| `events.subscribe` | `{ deviceIds, kinds }` → `{ subscriptionId }` | [reserved] |
| `events.unsubscribe` | `{ subscriptionId }` → `null` | [reserved] |
| `event` (notification) | `{ subscriptionId, deviceId, kind, at, data? }` | [reserved] |
| `audio.talk.open` | `{ deviceId, codec }` → descriptor like `stream.open` | [reserved] |
| `playback.list` / `playback.open` | `{ deviceId, from, to, source: "sd\|cloud" }` → segments / descriptor | [reserved] |

The core sends `ptz.move` again every 500 ms while the user holds a control, and `ptz.stop`
on release. The bridge's own timeout is only the safety net.

## 9. Health

- `$/ping` (request, core → bridge) `{}` → `{}` [v1]. Sent every 10 s while `RUNNING`.
  Three missed answers in a row (10 s each) count as a hang (§12).
- `$/log` is not defined. Logs go to stderr.

### 9.1 Mapping to core traits (informative)

| Core trait call | Bridge method |
|---|---|
| `Provider::devices` | `devices.list` |
| `Provider::changes` | `devices.changed`, `account.state`, supervisor state |
| `LiveStream::open/close` | `stream.open` / `stream.close` |
| `Ptz::continuous_move/stop` | `ptz.move` (repeated) / `ptz.stop` |
| `Ptz::presets/goto_preset` | `ptz.presets.list` / `ptz.presets.goto` |
| `Snapshot::snapshot` | `snapshot.get` |
| `Events::subscribe` | `events.subscribe` + `event` |

## 10. Errors

JSON-RPC error objects. `message` is English and for logs. The core localizes from `code`
([bridge §2.7]).

| Code | Name | `data` | Core behaviour |
|---|---|---|---|
| −32700 / −32600 / −32601 / −32602 | JSON-RPC standard | — | −32601 → NotSupported; others → protocol violation if sent by the bridge in a response it should understand |
| −32001 | UnsupportedProtocolVersion | `{ supported: [..] }` | `INCOMPATIBLE`, no restart |
| −32010 | NotSupported | `{ capability }` | hide control |
| −32020 | AuthRequired | `{ accountId?, userAction? }` | ask the user |
| −32030 | DeviceOffline | `{ deviceId }` | tile "Offline", retry with backoff |
| −32031 | Timeout | — | retry |
| −32040 | RateLimited | `{ retryAfterMs }` | wait, then retry |
| −32050 | VendorError | `{ vendorCode?, vendorMessage? }` | show message |
| −32099 | Internal | — | retry with backoff |

## 11. Credentials and redaction

- A secret appears on the wire **only** as `{"secret": "..."}` ([bridge §2.8]). This lets the
  core mask secrets in protocol traces structurally.
- The bridge MUST NOT write any secret to stderr, to files in `dataDir` or to any other
  place. The core also scans bridge stderr for every secret it has sent to that bridge and
  masks it. A bridge that leaks fails conformance.
- `credentialRef` values are opaque names. They are not secrets.
- Tokens a bridge obtains or refreshes MUST be sent to the core with
  `account.credentialsUpdated`, not cached on disk.

## 12. Supervision (what the core does)

States ([bridge §2.9]): `STARTING`, `RUNNING`, `INCOMPATIBLE`, `CRASHED`, `BACKOFF`,
`DISABLED`.

| Event | Result |
|---|---|
| Process exit, 3 missed pings, protocol violation (non-protocol stdout, oversized frame, invalid JSON, > 64 outstanding requests) | kill the job → `CRASHED` → `BACKOFF` |
| Backoff | 1 s, doubling, capped at 5 min, ±20 % jitter. Reset after 10 min `RUNNING` |
| 5 crashes within 10 min | `DISABLED` until the user retries |
| Restart | replay `initialize`, `initialized`, `account.connect` for each stored account, `stream.open` for each active bridge session |
| Request timeout (10 s; `stream.open` 15 s; `login.*` 60 s) | that call fails with Timeout; no state change |

An `rtsp` session that is already playing does not depend on the bridge process and keeps
playing during a restart.

## 13. Conformance

`camdeck-bridge-conformance --bridge <exe> [--fixture <file>]` starts `<exe> --stdio --fake`
and runs these checks ([bridge §2.10]). A bridge is conformant if all applicable checks pass.

1. Framing: valid Content-Length framing; nothing but protocol on stdout.
2. Every message validates against the JSON Schema.
3. `initialize` negotiation picks the highest common version. An offer of only `["99.0"]`
   yields −32001 with `data.supported`.
4. Unknown fields and unknown notifications are ignored; unknown methods yield −32601.
5. Login with the fixture's fake credentials reaches `complete`; `devices.list` returns
   devices with ids prefixed by the bridge id, and device capabilities are a subset of
   bridge capabilities.
6. `stream.open` returns a descriptor of a kind from `prefer`, with no userinfo in the URL.
   If MediaMTX is available, the core opens it and receives a frame.
7. Calls on absent capabilities yield −32010.
8. A sentinel secret submitted at login never appears on stderr or in `dataDir`.
9. `ptz.move` without a follow-up stops within `timeoutMs` + 500 ms (as reported by the fake device).
10. `shutdown` → `exit` ends the process with code 0 within 3 s.

`camdeck-bridge-fake` is the reference implementation and MUST pass all 10 checks in CI.

## 14. Example transcript (framing headers omitted)

```json
→ {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersions":["1.0"],"core":{"name":"CamDeck","version":"0.1.0"},"locale":"vi-VN","dataDir":"…","logLevel":"info"}}
← {"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"1.0","bridge":{"id":"fake","name":"CamDeck fake bridge","version":"1.0.0"},"capabilities":{"account":{"loginFlows":["user_input"]},"devices":{"list":true,"changeNotifications":true},"live":{"kinds":["rtsp"]},"ptz":{"continuous":true,"presets":true},"snapshot":true}}}
→ {"jsonrpc":"2.0","method":"initialized","params":{}}
→ {"jsonrpc":"2.0","id":2,"method":"account.connect","params":{"accountId":"acc-1","credentials":{"token":{"secret":"FAKE-TOKEN"}}}}
← {"jsonrpc":"2.0","id":2,"result":null}
← {"jsonrpc":"2.0","method":"account.state","params":{"accountId":"acc-1","state":"CONNECTED"}}
→ {"jsonrpc":"2.0","id":3,"method":"devices.list","params":{}}
← {"jsonrpc":"2.0","id":3,"result":{"devices":[{"id":"fake:CAM-0001","accountId":"acc-1","name":"Fake camera 1","online":true,"capabilities":{"live":{"streams":[{"name":"main"},{"name":"sub"}]},"ptz":{"continuous":true}}}]}}
→ {"jsonrpc":"2.0","id":4,"method":"stream.open","params":{"deviceId":"fake:CAM-0001","stream":"sub","prefer":["rtsp"]}}
← {"jsonrpc":"2.0","id":4,"result":{"sessionId":"s-1","kind":"rtsp","url":"rtsp://127.0.0.1:8554/fake1-sub","transport":"tcp","codec":"h264"}}
→ {"jsonrpc":"2.0","id":5,"method":"ptz.move","params":{"deviceId":"fake:CAM-0001","pan":0.5,"tilt":0,"zoom":0,"timeoutMs":1000}}
← {"jsonrpc":"2.0","id":5,"result":null}
→ {"jsonrpc":"2.0","id":6,"method":"ptz.stop","params":{"deviceId":"fake:CAM-0001"}}
← {"jsonrpc":"2.0","id":6,"result":null}
→ {"jsonrpc":"2.0","id":7,"method":"shutdown","params":null}
← {"jsonrpc":"2.0","id":7,"result":null}
→ {"jsonrpc":"2.0","method":"exit","params":null}
```
