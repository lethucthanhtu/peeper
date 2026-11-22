# Prior art and CamDeck bridge protocol proposal

Status: proposal (recon, task `task_1b551a302234`), 2026-11-22. No product code.
Scope: approach C from `AGENTS.md`, meaning in-process RTSP/ONVIF providers plus
out-of-process brand bridges over one versioned protocol.

Verification notes. Items marked **(verified)** were checked against the
upstream repo or docs on 2026-11-22. Items marked **(to verify)** come from
memory of the projects. Re-check them before an ADR depends on them.

---

## 1. Prior art

### 1.1 Summary table

| Project | License | Brand model | Process model | Media path | Relevance to CamDeck |
|---|---|---|---|---|---|
| **Scrypted** (koush/scrypted) | Per-directory; repo says licensing "will vary", some plugins pull GPL deps **(verified)** | One **plugin per brand** (ONVIF, Hikvision, Amcrest, Reolink, Tapo, Ring, Nest, …) that implements typed device *interfaces* (`VideoCamera`, `PanTiltZoom`, `Camera` (snapshot), `Intercom`, `MotionSensor`, …) | Server is "only the hosting and RPC mechanism for plugins" **(verified)**. Plugins run in separate worker processes (Node or Python) over an RPC channel and can be reloaded without restarting the server **(verified: hot redeploy)** | Plugins return a `MediaObject` such as an RTSP URL or FFmpeg input. A rebroadcast plugin fans it out | **Closest model to approach C.** Copy the interface-per-capability idea and the "plugin returns a media *source*, host plays it" rule |
| **go2rtc** (AlexxIT/go2rtc) | **MIT** **(verified)** | One **source scheme per protocol or brand**. Public: `rtsp`, `onvif`, `rtmp`, `webrtc`, `mpjpeg`. Private: `tapo`, `kasa`, `vigi`, `dvrip` (XMeye), `isapi` (Hikvision 2-way audio), `ring`, `nest`, `wyze`, `xiaomi`, `tuya`, `roborock`, `homekit`, `hass`, `doorbird`, `bubble`, `eseecloud`, `gopro`, `webtorrent`, … Scripts: `exec`, `ffmpeg`, `echo`, `expr` **(verified)** | Single Go binary. Config in YAML. HTTP API on `:1984`, RTSP server on `:8554` **(verified)**, plus WebRTC and an ONVIF *server* **(verified)** | Zero-copy restreamer. It **does not transcode** unless you pick an `ffmpeg:` source | **No `ezviz` or `imou` source (verified).** The README lists EZVIZ under camera feedback as having an "awful RTSP protocol implementation, many bugs in SDP" and calls Dahua a "reference implementation" **(verified)**. Plain RTSP covers both brands locally |
| **Frigate** (blakeblackshear/frigate) | **MIT**. Name and logo are trademarks **(verified)** | No brand plugins. Everything is ffmpeg/RTSP input, plus ONVIF for PTZ and autotracking **(to verify)** | Python app in Docker. **Embeds go2rtc** as its restream layer (`go2rtc:` section in config) **(to verify, well known)** | go2rtc restream, then ffmpeg decode for detection | Shows the "go2rtc as sidecar media bridge" pattern in production. It also shows the cost: two hops and Docker-oriented |
| **Home Assistant** camera + brand integrations | **Apache-2.0** **(to verify)** | **One integration per brand** (`onvif`, `amcrest`, `reolink`, `ezviz`, `tapo` via HACS, …) behind one `Camera` entity contract: `stream_source()` (returns RTSP URL), `async_camera_image()` (snapshot), feature flags (`CameraEntityFeature.STREAM`, `ON_OFF`), and separate PTZ via services **(to verify)** | Integrations run in-process (asyncio), so a bad integration can stall the whole event loop. Since 2024.11 HA ships go2rtc for WebRTC **(to verify)** | Integration returns a URL. Core `stream` component / go2rtc plays it | Copy the **"integration returns `stream_source`, core owns playback"** contract. Avoid in-process third-party code, which is the HA stability pain point that approach C solves with bridges |
| **Agent DVR / iSpy** (ispyconnect.com) | Proprietary, paid license/subscription for some features. **Not open source** as far as the docs show **(verified: "Purchase License", subscriptions; no source)** | Large **camera URL database** (brand → model → RTSP/HTTP path template) plus ONVIF discovery plus a few brand-tailored options (Hikvision, Reolink) **(verified)** | Single .NET server with a web UI. Windows/Linux/macOS/ARM **(verified)** | ffmpeg-based | Copy the **data-driven brand URL templates** (a JSON table, not code) for "generic RTSP" onboarding. Don't copy the code (closed) |
| **Beeper / mautrix bridgev2** (mautrix/go `bridgev2`) | **MPL-2.0** (mautrix-go) **(verified)** | One **`NetworkConnector` per network**. Per-account **`NetworkAPI`** (`Connect`, `Disconnect`, `IsLoggedIn`, `LogoutRemote`, `GetCapabilities`) **(to verify method list)** | Each bridge is its own process talking to the homeserver (appservice API). Beeper's `bbctl` runs and supervises them | Not media. Messages | Copy the **lifecycle and health model**: login flows as a step machine (`user_input`, `cookies`, `display_and_wait`, `complete`) **(verified type names)**, and **bridge state events** `STARTING`, `UNCONFIGURED`, `RUNNING`, `BRIDGE_UNREACHABLE`, `CONNECTING`, `BACKFILLING`, `CONNECTED`, `TRANSIENT_DISCONNECT`, `BAD_CREDENTIALS`, `UNKNOWN_ERROR`, `LOGGED_OUT` with fields `ttl`, `error`, `message`, `reason`, `info`, `user_action`, `block_auto_reconnect` **(verified)** |

### 1.2 Brand coverage relevant to the owner

| Brand | Local, documented path | Official cloud API | go2rtc source | Proposed CamDeck home |
|---|---|---|---|---|
| EZVIZ (H8c) | RTSP on port 554, user `admin` + device verification code, once enabled in the EZVIZ app. Exact path **to verify on device**. ONVIF support varies by model and firmware **(to verify)** | EZVIZ Open Platform (open.ezviz.com): live URL, PTZ, alarms | none (plain `rtsp`) | **In-process RTSP provider** for live. **EZVIZ bridge** (official Open Platform) only for PTZ/cloud features the LAN lacks. Bridge needs owner ToS sign-off |
| Imou | RTSP/ONVIF on many models (Dahua firmware) **(to verify per model)** | Imou Open API (open.imoulife.com) | none | In-process RTSP/ONVIF first. Imou bridge (official Open API) later |
| Dahua | RTSP `/cam/realmonitor?channel=1&subtype=0`, ONVIF Profile S/T, HTTP CGI API | n/a | `rtsp`, `onvif` | **In-process ONVIF provider** |
| Hikvision | RTSP, ONVIF, ISAPI (documented) | Hik-Connect | `rtsp`, `onvif`, `isapi` | In-process ONVIF, plus an ISAPI provider later if needed |
| TP-Link Tapo | RTSP + ONVIF (camera account) | none public | `tapo` (reverse-engineered local protocol) | In-process ONVIF. **Not** the `tapo` RE protocol (policy) |

### 1.3 What to copy, what to avoid

Copy:
1. **Capability interfaces, not brand classes** (Scrypted interfaces, HA entity features). The UI talks to `live`, `ptz`, `snapshot`, `audio`, `playback`, `discovery`, `events` only. This matches `AGENTS.md`.
2. **The provider returns a media source and the core plays it** (Scrypted `MediaObject`, HA `stream_source`, go2rtc). Media never goes through the control RPC.
3. **Pass-through media, no transcoding** (go2rtc). Decode exactly once, in the core, with hardware decode.
4. **Bridge state machine and login step machine** from mautrix bridgev2, nearly verbatim.
5. **Data-driven RTSP URL templates** (Agent DVR idea) for "generic RTSP camera" onboarding. Ship them as a JSON table that anyone can update.
6. **One process per bridge**, so crash isolation and restarts are per brand (Scrypted workers, Beeper bridges).

Avoid:
1. **Running third-party brand code in the core process** (HA): one hang freezes everything.
2. **Docker/Node/Python runtime requirements** (Frigate, Scrypted): CamDeck is a light native Windows app.
3. **Two-hop media** (camera → go2rtc → ffmpeg → app) when the core can pull RTSP directly. Each hop adds latency and RAM.
4. **Reverse-engineered private protocols** (go2rtc `tapo`, `wyze`, `xiaomi`, `ring`): `AGENTS.md` forbids them, and they carry ToS risk.
5. **Unbounded plugin APIs** (Scrypted's large SDK surface). Keep the protocol small and versioned.

### 1.4 Can CamDeck reuse go2rtc as an out-of-process media bridge?

Technically yes. go2rtc is MIT, a single static binary, passthrough by default, and exposes `rtsp://127.0.0.1:8554/<name>` plus an HTTP API (`/api/streams`, frame snapshot endpoint, WebRTC/MSE over `/api/ws`) **(API paths to verify)**. A thin **`camdeck-bridge-go2rtc` shim** could speak the CamDeck protocol on stdio, write a go2rtc YAML, run go2rtc as a child, and answer `stream.open` with the go2rtc RTSP URL.

Recommendation: **not in v1.** Keep it as an option for a later brand that only go2rtc supports.
- For the owner's cameras (EZVIZ, Imou, Dahua) go2rtc adds nothing over plain RTSP/ONVIF, which the core does in-process. It would add one process, tens of MB of RAM (to measure) and one media hop.
- Its useful extra sources are mostly reverse-engineered (`tapo`, `wyze`, `xiaomi`, `ring`, `dvrip`). Enabling them crosses the `AGENTS.md` rule. That is a legal/ToS decision, so it needs the owner.
- If adopted later, enable only an allow-list of sources (`rtsp`, `onvif`, `isapi`, `nest` (official SDM), `homekit`, `hass`, `webrtc`/`whep`). Generate config only from that list.

Licensing implications:

| Component | License | Implication for CamDeck |
|---|---|---|
| go2rtc | MIT | Can be bundled or downloaded. Ship the MIT notice in `THIRD_PARTY_NOTICES`. No copyleft. Running it as a separate process keeps it a clean "aggregate" either way |
| Scrypted plugins | Varies, some GPL deps | **Don't copy code.** Ideas and interface names only |
| Frigate | MIT, trademarks reserved | Code reuse is possible but unlikely to be needed. Don't use the name or logo |
| Home Assistant | Apache-2.0 | Code reuse is possible with NOTICE. Brand integrations often wrap libraries under other licenses, so check each one |
| mautrix-go | MPL-2.0 (file-level copyleft) | We copy **concepts** (state names), not code. If code is copied, those files stay MPL-2.0 |
| Agent DVR | Proprietary | Ideas only |
| Vendor SDKs / DLLs from EZVIZ Studio | Proprietary | **Forbidden** by `AGENTS.md` |

Bridges are separate executables talking over a pipe. A GPL bridge would therefore not force the core's license, though the owner should still decide which bridge licenses are acceptable to distribute.

---

## 2. Bridge protocol proposal (`camdeck-bridge/1`)

### 2.1 Transport

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| **stdio + JSON-RPC 2.0** (LSP-style `Content-Length` framing) | No ports, no firewall prompt, no auth on the channel (only the parent holds the pipes), child dies with the parent (Job Object), works in any language, easy to record and replay for tests. Same proven pattern as LSP and MCP | Text encoding overhead (irrelevant: control plane only). stdout must be kept clean (logs go to stderr) | **Recommended** |
| gRPC over named pipe | Strong typing, codegen, streaming | Heavy toolchain for bridge authors, named-pipe gRPC on Windows is uncommon, pipe needs an ACL and a name | Rejected for v1 |
| Local HTTP + WebSocket | Familiar, debuggable with a browser | Needs a port and a token, so any local process can try to connect. Firewall prompts. More attack surface | Rejected (use only for *media* when unavoidable) |

Rules:
- Framing: `Content-Length: N\r\n\r\n<UTF-8 JSON>`, the same as LSP. It is robust against stray newlines.
- **stdout carries protocol messages only.** Bridges log to **stderr** as JSON lines. The core captures stderr into the bridge log with secret redaction.
- Message schemas are defined in **JSON Schema** (`protocol/camdeck-bridge-1.schema.json`). Rust types are generated from it. That schema is the single source of truth.
- Media **never** travels over this channel (see 2.5).

### 2.2 Bridge manifest and launch

Each bridge ships a `bridge.toml` next to its executable:

```toml
id = "ezviz-open"              # stable, unique
name = "EZVIZ (Open Platform)"
version = "0.1.0"
protocol = ">=1.0, <2.0"       # protocol range
exec = "camdeck-bridge-ezviz.exe"
brands = ["ezviz"]
```

The core launches the bridge with `exec --stdio`. The child runs in a Windows **Job Object** with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` and an optional memory cap. If the core dies, the bridge dies too, and no orphan processes are left.

### 2.3 Handshake: version and capability negotiation

The core sends `initialize` first. The bridge must not send anything before it.

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{
  "protocolVersions":["1.1","1.0"],
  "core":{"name":"CamDeck","version":"0.3.0"},
  "locale":"vi-VN",
  "dataDir":"C:\\Users\\u\\AppData\\Local\\CamDeck\\bridges\\ezviz-open",
  "features":["login.display_and_wait","events.push"]
}}
```

```json
{"jsonrpc":"2.0","id":1,"result":{
  "protocolVersion":"1.0",
  "bridge":{"id":"ezviz-open","name":"EZVIZ (Open Platform)","version":"0.1.0"},
  "capabilities":{
    "account":{"loginFlows":[{"id":"appkey","name":"App key + secret"}]},
    "device":["live","ptz","snapshot","events"],
    "media":["rtsp","hls"],
    "ptz":{"continuous":true,"presets":true,"absolute":false}
  }
}}
```

Then the core sends `initialized` (a notification).

Versioning rules:
- `MAJOR.MINOR`. A **minor** version only adds optional fields or methods. Receivers **must ignore unknown fields**. A **major** version can break.
- The core lists the versions it supports, newest first. The bridge picks the highest one it implements. If they share none, the bridge returns error `-32001 UnsupportedProtocolVersion` with `data.supported`. The core then marks the bridge `INCOMPATIBLE` and does not restart it.
- Bridge capabilities are the **upper bound**. Each device also reports its own subset (an H8c has PTZ, a bullet camera does not). The UI only shows controls for capabilities that the *device* reports.

### 2.4 Accounts and device sync

Accounts follow the mautrix login step machine.

| Method / notification | Direction | Purpose |
|---|---|---|
| `login.start {flowId}` → `LoginStep` | core→bridge | Start a login. The step type is `user_input` (fields with `type: text, password, code`), `display_and_wait` (QR or URL to open), or `complete` |
| `login.submit {loginId, input}` → `LoginStep` | core→bridge | Send the next step's input |
| `login.cancel {loginId}` | core→bridge | Abort |
| `account.connect {accountId, credentials}` | core→bridge | Bring an account online with credentials from the core's store (2.8) |
| `account.disconnect {accountId}` | core→bridge | Go offline |
| `account.logout {accountId}` | core→bridge | Revoke remotely if possible, then forget |
| `devices.list {accountId}` → `Device[]` | core→bridge | Full snapshot of the device list |
| `devices.changed {accountId, added, removed, updated}` | bridge→core (notification) | Delta updates |
| `account.state {accountId, state, ...}` | bridge→core (notification) | Health (2.9) |
| `account.credentialsUpdated {accountId, credentials}` | bridge→core (notification) | Rotated or refreshed token for the core to store |

`Device`:

```json
{"id":"ezviz:BD1234567","accountId":"acc-1","name":"Cổng trước","model":"H8c",
 "online":true,"capabilities":["live","ptz","snapshot","events"],
 "streams":[{"id":"main","codec":"h265","width":2304,"height":1296},
            {"id":"sub","codec":"h264","width":640,"height":360}],
 "ptz":{"continuous":true,"presets":true}}
```

Device IDs are `<bridgeId-or-brand>:<vendorId>`, stable across restarts.

### 2.5 Live stream hand-off (no double decoding)

`stream.open` returns a **source descriptor**. The core opens it with its own RTSP/demux stack and decodes once with hardware decode (D3D11VA / Media Foundation). Bridges **must not transcode**. If a vendor stream needs repackaging (for example, raw frames from a vendor API), the bridge repackages; it does not decode.

Allowed descriptor kinds, in order of preference:

| `kind` | Meaning | When |
|---|---|---|
| `rtsp` | `url` that the core pulls directly (camera LAN URL or a bridge-local `rtsp://127.0.0.1:<port>/…`) | Default. Cheapest. Includes `transport: tcp/udp` and an optional `auth` reference (2.8) |
| `hls` / `flv` / `webrtc-whep` | HTTP(S) URL from an official cloud API | Cloud-only brands |
| `pipe` | A Windows named pipe `\\.\pipe\camdeck-<random>` carrying **Annex-B H.264/H.265 access units** in a tiny framed container (`[u32 len][u8 type][u64 pts_us][payload]`), plus optional AAC/G.711 audio | The bridge gets elementary streams some other way. The pipe is created by the core with an ACL for the bridge's process only |

```json
{"jsonrpc":"2.0","id":7,"method":"stream.open","params":{"deviceId":"ezviz:BD1234567","stream":"main","prefer":["rtsp","pipe","hls"]}}
{"jsonrpc":"2.0","id":7,"result":{"sessionId":"s-9f2","kind":"rtsp",
  "url":"rtsp://192.168.1.20:554/ch1/main","transport":"tcp",
  "auth":{"credentialRef":"acc-1/device-BD1234567"},
  "codec":"h265","expiresAt":null}}
```

- `stream.close {sessionId}` releases bridge-side resources.
- `stream.keepalive {sessionId}` is needed only if the descriptor has `expiresAt` (cloud URLs).
- `stream.ended {sessionId, reason}` is a bridge→core notification. The core may call `stream.open` again.

### 2.6 PTZ, snapshot, audio, events, playback

| Method | Params → result | Notes |
|---|---|---|
| `ptz.move` | `{deviceId, pan, tilt, zoom}` with each value in −1..1 (velocity) → `{}` | Continuous move. The core **always** follows with `ptz.stop`. Bridges should auto-stop after `timeoutMs` (default 1000) as a safety net against a lost `stop` |
| `ptz.stop` | `{deviceId}` | |
| `ptz.presets.list` / `ptz.presets.goto` / `ptz.presets.set` / `ptz.presets.remove` | `{deviceId, presetId?, name?}` | |
| `snapshot.get` | `{deviceId, maxWidth?}` → `{kind:"url", url}` or `{kind:"inline", mime:"image/jpeg", dataB64}` | Inline is capped at 2 MB. Otherwise use a URL or a file in `dataDir` |
| `audio.talk.open` | `{deviceId}` → descriptor (`rtsp-backchannel`, `pipe` with G.711/AAC, or vendor URL) | Two-way audio. Later milestone |
| `events.subscribe` / `events.unsubscribe` | `{deviceId, kinds:["motion","person","doorbell","online"]}` | |
| `event` (notification, bridge→core) | `{deviceId, kind, at, active, data?}` | |
| `playback.search` / `playback.open` | Time range → segments / descriptor | Later milestone |
| `$/ping` | `{}` → `{}` | Liveness |
| `shutdown` → `exit` | | Graceful stop. The core kills the process after 3 s |

### 2.7 Errors

JSON-RPC error objects. Codes −32700..−32600 are standard. CamDeck codes:

| Code | Name | Retry? | `data` |
|---|---|---|---|
| −32001 | `UnsupportedProtocolVersion` | no | `{supported:[...]}` |
| −32010 | `NotSupported` (capability not available on this device) | no | `{capability}` |
| −32020 | `AuthRequired` / `BadCredentials` | no (user action) | `{accountId, userAction:"relogin"}` |
| −32030 | `DeviceOffline` | yes, with backoff | `{deviceId}` |
| −32031 | `Timeout` | yes | |
| −32040 | `RateLimited` | yes, after `retryAfterMs` | `{retryAfterMs}` |
| −32050 | `VendorError` | maybe | `{vendorCode, vendorMessage}` (no secrets) |
| −32099 | `Internal` | yes | |

Every error carries a short English `message` for logs. The UI maps codes to Vietnamese strings, so bridges never localise.

### 2.8 Credentials

- The **core owns secrets** (Windows Credential Manager / DPAPI). Bridges get **no** persistent storage for secrets. `dataDir` is for non-secret cache only.
- `account.connect` passes only that account's credentials, over the stdio pipe, which no other process can read. Secret fields are wrapped as `{"secret":"..."}` so the core's logger and the conformance tool can find and redact them.
- Tokens refreshed by the bridge go back through `account.credentialsUpdated`, and the core stores them. The bridge keeps them in memory only.
- Stream auth: descriptors reference credentials (`auth.credentialRef`) instead of embedding `user:pass@` in URLs. The core resolves the reference itself when it opens RTSP. This keeps camera passwords and verification codes out of bridge logs and URLs.
- Bridges must never write secrets to stderr. The conformance suite checks this (2.10).

### 2.9 Supervision and health

States (mautrix names, two levels):
- Bridge process: `STARTING → RUNNING`, or `INCOMPATIBLE`, `CRASHED`, `BACKOFF`, `DISABLED`.
- Account (`account.state`): `CONNECTING`, `CONNECTED`, `TRANSIENT_DISCONNECT`, `BAD_CREDENTIALS`, `LOGGED_OUT`, `UNKNOWN_ERROR`, with `ttl`, `message`, `userAction`, and `blockAutoReconnect`.

Supervisor policy (core):

| Event | Action |
|---|---|
| Process exit, or no `$/ping` reply in 3 × 10 s | Kill the Job, mark `CRASHED`, restart with exponential backoff 1 s, 2 s, 4 s … capped at 5 min, with ±20 % jitter |
| 5 crashes in 10 min | `DISABLED` until the user retries (circuit breaker). Show the bridge log path |
| Restart succeeds | Replay `initialize`, then `account.connect` for every account, then reopen the active streams |
| `BAD_CREDENTIALS` | Do not auto-reconnect. Ask the user to log in again |
| Bridge memory above its Job limit | The OS kills it, and the normal crash path applies |

Crash isolation: separate process, Job Object, no shared memory. A pipe media session dies with its bridge. An `rtsp` session that points at the camera keeps playing even while the bridge restarts.

### 2.10 Conformance test suite

Ship `camdeck-bridge-conformance` (Rust, in this repo). It plays the core against any bridge executable:

```
camdeck-bridge-conformance --bridge path\to\bridge.exe --fixture fixtures\fake-account.json
```

Each bridge must provide a **fake mode** (for example `--stdio --fake`) backed by a simulated vendor, with fake credentials only. The suite checks:

1. Handshake: valid `initialize`; newest common version chosen; `-32001` on an unknown major; nothing on stdout before `initialize`; unknown fields ignored.
2. Schema: every message validates against the JSON Schema.
3. Unknown method returns `-32601`, and malformed JSON returns `-32700` without a crash (small fuzz corpus).
4. Capability honesty: every advertised capability answers without `NotSupported`; non-advertised ones return `NotSupported`.
5. Login and account flows: login step machine to `complete`, `devices.list`, `devices.changed` delta consistency.
6. Streams: the descriptor opens with the core's demuxer (retina for RTSP, the pipe reader for `pipe`); first keyframe within 5 s; codec matches the declared one; `stream.close` frees it.
7. PTZ: `move` → `stop`; auto-stop fires when `stop` is withheld.
8. Secret hygiene: a sentinel fake secret must never appear on stderr, in `dataDir`, or in any URL.
9. Lifecycle: `shutdown`/`exit` within 3 s; idle RAM reported (informational).
10. Robustness: the bridge survives the core closing stdin and exits cleanly.

The same suite runs in CI for every bridge, and the core's integration tests use a reference **`camdeck-bridge-fake`** bridge.

---

## 3. Generic ONVIF provider (in-process) — scope

### 3.1 Milestones

| Milestone | Feature | ONVIF operations | Profile |
|---|---|---|---|
| **O1 Discovery** | WS-Discovery | UDP multicast `239.255.255.250:3702`, `Probe` with `Types=dn:NetworkVideoTransmitter` (and `tds:Device`), parse `ProbeMatches` → `XAddrs`, scopes (name, hardware). Also allow manual IP entry, because multicast is often blocked or the Windows firewall prompts | Core |
| **O1** | Device info and services | `GetSystemDateAndTime` (clock offset, needed for UsernameToken), `GetDeviceInformation`, `GetServices` (fall back to `GetCapabilities` on old devices) | S |
| **O2 Live** | Profiles and stream | Media1 `GetProfiles`, `GetStreamUri` (`RTP-Unicast` + `RTSP`). Prefer Media2 `GetProfiles`/`GetStreamUri` when advertised (H.265) | S / T |
| **O2** | Snapshot | `GetSnapshotUri`, then HTTP GET with digest auth. Fallback: grab a keyframe from the live stream | S |
| **O3 PTZ** | Continuous and presets | `GetNodes`/`GetConfigurations` (ranges), `ContinuousMove` (with `Timeout`), `Stop`, `GetPresets`, `GotoPreset`, `SetPreset`, `RemovePreset` | S |
| **O4 Events** | Motion | `CreatePullPointSubscription`, `PullMessages` long-poll loop, `Renew`, `Unsubscribe`. Topics: `tns1:VideoSource/MotionAlarm`, `tns1:RuleEngine/CellMotionDetector/Motion`, plus vendor topics mapped when known | S / T |
| Later | Two-way audio | RTSP backchannel (`Require: www.onvif.org/ver20/backchannel`) | T |
| Later | Absolute/relative PTZ, imaging, playback | `AbsoluteMove`, `RelativeMove`; Imaging; Profile G `FindRecordings`/`GetReplayUri` | S / G |
| Out of scope | Configuration writes (encoder settings, users, network) | — | — |

### 3.2 Authentication

| Layer | Mechanism | Notes |
|---|---|---|
| SOAP | **WS-Security UsernameToken, PasswordDigest**: `Base64(SHA1(nonce + created + password))` | Apply the clock offset from `GetSystemDateAndTime` to `created`, or devices with skewed clocks reject requests. Try unauthenticated `GetSystemDateAndTime` first |
| HTTP | **Digest** (RFC 7616, MD5 and SHA-256) with a Basic fallback only on explicit opt-in | Some firmwares need HTTP digest *instead of* or *in addition to* UsernameToken. Try UsernameToken first, then digest on a 401 |
| RTSP | Digest/Basic as challenged | Credentials are injected by the core from the secret store and never kept in persisted URLs |
| Transport | HTTP on the LAN is typical. Support HTTPS with self-signed certificates via per-device certificate pinning (TOFU) | |

### 3.3 Implementation notes

- RTSP client: **retina** (scottlamb/retina, MIT/Apache-2.0, used by Moonfire NVR) **(to verify license)**. It is pure Rust and copes with quirky cameras, which matters given go2rtc's note about EZVIZ SDP bugs.
- ONVIF SOAP: consider **lumeohq/onvif-rs** (MIT **(to verify)**) or a small hand-written client covering only the operations above. The surface is small, so a focused client with recorded-response tests is probably lighter than full WSDL codegen. Decide this in an ADR.
- Tests: record real SOAP request/response pairs (with credentials stripped) from the owner's cameras as fixtures, plus a fake ONVIF HTTP server in integration tests. No real credentials in fixtures.
- Quirk table: per-model overrides (for example "ignore Media2", "snapshot needs digest") kept as data, like Agent DVR's URL database.

---

## 4. Recommendations (for ADRs)

1. ADR: bridge protocol `camdeck-bridge/1` = JSON-RPC 2.0 over stdio with LSP framing, a JSON Schema as the source of truth, and media out of band as descriptors.
2. ADR: core owns secrets; credentials are passed per account; `credentialRef` for stream auth.
3. ADR: supervisor = Job Object + exponential backoff + circuit breaker + mautrix-style state names.
4. ADR: no go2rtc dependency in v1; possible later through a shim bridge with an allow-list of sources (needs owner sign-off).
5. Build order: in-process RTSP provider → ONVIF O1–O3 → `camdeck-bridge-fake` + conformance suite → O4 events → first real bridge (EZVIZ Open Platform or Imou Open API, **after owner ToS sign-off**).

Escalations for the owner:
- (a) Use of the EZVIZ and Imou official cloud APIs (account and appKey registration, ToS).
- (b) Whether any reverse-engineered go2rtc sources may ever be enabled.

## Sources

- go2rtc: https://github.com/AlexxIT/go2rtc (README: sources list, ports 1984/8554, ONVIF server/client, camera feedback; MIT)
- Scrypted: https://github.com/koush/scrypted and https://github.com/koush/scrypted/blob/main/LICENSE.md (per-directory licensing, GPL note)
- Frigate: https://github.com/blakeblackshear/frigate (MIT, trademarks); go2rtc integration: https://docs.frigate.video/guides/configuring_go2rtc
- Home Assistant camera entity: https://developers.home-assistant.io/docs/core/entity/camera/ ; ONVIF integration: https://www.home-assistant.io/integrations/onvif/ ; EZVIZ integration: https://www.home-assistant.io/integrations/ezviz/
- Agent DVR: https://www.ispyconnect.com/docs/agent/about
- mautrix bridgev2: https://pkg.go.dev/maunium.net/go/mautrix/bridgev2 and https://pkg.go.dev/maunium.net/go/mautrix/bridgev2/status (MPL-2.0; state constants)
- JSON-RPC 2.0: https://www.jsonrpc.org/specification ; LSP base protocol framing: https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#baseProtocol
- ONVIF specs: https://www.onvif.org/profiles/profile-s/ , https://www.onvif.org/profiles/profile-t/ , https://www.onvif.org/specs/core/ONVIF-Core-Specification.pdf (WS-Discovery, UsernameToken, events/PullPoint), PTZ service spec https://www.onvif.org/specs/srv/ptz/ONVIF-PTZ-Service-Spec.pdf
- EZVIZ Open Platform: https://open.ezviz.com ; Imou Open API: https://open.imoulife.com
- retina RTSP: https://github.com/scottlamb/retina ; onvif-rs: https://github.com/lumeohq/onvif-rs
