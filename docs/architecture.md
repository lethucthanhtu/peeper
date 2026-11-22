# CamDeck architecture

Status: accepted for v1 (2026-11-22). Design: `docs/superpowers/specs/2026-11-22-camdeck-design.md`.
Decisions: `docs/adr/`. Bridge wire format: `docs/bridge-protocol.md`.

This document fixes the module boundaries and the provider seams. AGENTS.md forbids
abstractions beyond the seams defined here, so anything not listed below is an
implementation detail of one crate.

Citation style: `[recon-file §n]` points to `docs/recon/<recon-file>.md`, section n.
Short names: `studio` = ezviz-studio-inspection, `ezviz` = ezviz-protocols,
`imou` = imou-protocols, `stack` = rust-stack, `bridge` = prior-art-and-bridge-protocol.

---

## 1. Shape of the system

CamDeck is one Windows process (`camdeck.exe`). It holds:

- **In-process providers** for standard LAN protocols. v1 has one: `lan`, which covers RTSP
  plus ONVIF. Most cameras use these protocols, and the owner's H8c supports them
  ([studio §0] RtspSupport=1, PtzSupport=1; [ezviz §6]; [imou §6 conclusion 1]).
- **Out-of-process bridges** for proprietary or cloud brands. Each bridge is a separate
  executable that speaks `camdeck-bridge/1` over stdio, and the core supervises it
  ([bridge §2]). v1 ships only the protocol, the supervisor and a reference fake bridge.
- **One media pipeline** that every live source flows into. A provider (in-process or
  bridge) only returns a *source descriptor*. The core does all demux and decode itself, so
  nothing is decoded twice ([bridge §1.3, §2.5]).
- **One capability model**. The UI sees capabilities and never brands ([imou §6]).

```mermaid
flowchart LR
  subgraph camdeck.exe
    UI["camdeck-app<br/>eframe/egui (glow)<br/>grid · PTZ pad · settings"]
    CORE["camdeck-core<br/>capability traits · ids · errors"]
    CFG["camdeck-config<br/>TOML · keyring · Studio importer"]
    MEDIA["camdeck-media<br/>retina RTSP · FFmpeg D3D11VA · frame slots"]
    LAN["camdeck-lan<br/>Provider 'lan': ONVIF SOAP · WS-Discovery · URL presets"]
    HOST["camdeck-bridge-host<br/>supervisor · Job Object · BridgeProvider"]
    PROTO["camdeck-bridge-proto<br/>JSON-RPC types · framing · schema"]
  end
  BR["bridge process(es)<br/>e.g. camdeck-bridge-fake.exe"]
  CAM["IP camera<br/>RTSP 554 · ONVIF 80"]
  KR[("Windows Credential Manager")]
  FS[("%APPDATA%\\CamDeck<br/>config.toml · layout.toml")]

  UI --> CORE
  UI --> MEDIA
  UI --> CFG
  UI --> LAN
  UI --> HOST
  LAN --> CORE
  HOST --> CORE
  HOST --> PROTO
  MEDIA --> CORE
  CFG --> CORE
  CFG --> KR
  CFG --> FS
  HOST <-- "stdio JSON-RPC (control only)" --> BR
  LAN -- "SOAP/HTTP digest" --> CAM
  MEDIA -- "RTSP over TCP (media)" --> CAM
  BR -. "vendor/cloud API (later)" .-> CLOUD[(vendor cloud)]
```

---

## 2. Cargo workspace

The repository root holds a virtual `Cargo.toml` workspace. Following AGENTS.md, production
crates live in `src/<crate>/` and cross-crate integration tests live in `tests/`
(a test-only package, `camdeck-tests`). Unit tests stay inline in `#[cfg(test)]` modules.

| Crate (path) | Kind | Responsibility (one line) | Allowed workspace deps | Allowed external deps |
|---|---|---|---|---|
| `camdeck-core` (`src/camdeck-core`) | lib | Capability model (traits and types), ids, error model, `SecretString`, redaction helpers. **No I/O.** | — | `thiserror`, `serde`, `async-trait`, `futures-core`, `secrecy`, `url` |
| `camdeck-media` (`src/camdeck-media`) | lib | Opens a `SourceDescriptor`, demuxes RTSP with retina, decodes with FFmpeg D3D11VA, publishes the latest frame per tile, takes snapshots of the displayed frame, reconnects. | core | `retina`, `ffmpeg-next`, `tokio`, `windows`, `tracing` |
| `camdeck-lan` (`src/camdeck-lan`) | lib | The in-process provider `lan`: thin ONVIF SOAP client (device, media, PTZ), WS-Discovery, brand URL presets as data, capability probing. | core | `reqwest`, `diqwest`, `quick-xml`, `tokio`, `uuid`, `tracing` |
| `camdeck-bridge-proto` (`src/camdeck-bridge-proto`) | lib | `camdeck-bridge/1` message types, Content-Length framing codec, JSON Schema, error codes. Third-party Rust bridges depend on this crate **only**. | — | `serde`, `serde_json`, `tokio` (io-util only), `thiserror` |
| `camdeck-bridge-host` (`src/camdeck-bridge-host`) | lib | Finds manifests, spawns bridges inside a Job Object, runs the JSON-RPC client, the supervisor state machine, backoff and circuit breaker, and the `BridgeProvider` adapter that implements the core traits. | core, bridge-proto | `tokio`, `windows`, `toml`, `tracing` |
| `camdeck-config` (`src/camdeck-config`) | lib | `config.toml` / `layout.toml` load and atomic save, the keyring-backed secret store, and the one-time EZVIZ Studio importer. | core | `serde`, `toml`, `keyring`, `rusqlite` (bundled, read-only), `tracing` |
| `camdeck-app` (`src/camdeck-app`) | bin `camdeck.exe` | eframe UI, composition root (wires providers, media and config), logging setup. The only crate that knows every other crate. | all libs above | `eframe` (glow, accesskit), `tracing-subscriber`, `tracing-appender`, `anyhow` |
| `camdeck-bridge-fake` (`src/camdeck-bridge-fake`) | bin | Reference bridge with simulated devices and fake credentials. Points streams at a MediaMTX URL. Has fault switches (`--crash-after`, `--hang`, `--stdout-garbage`, `--leak-secret`) for supervisor tests. | bridge-proto | `tokio`, `serde_json` |
| `camdeck-bridge-conformance` (`src/camdeck-bridge-conformance`) | bin | Plays the core against any bridge executable and runs the 10 checks of [bridge §2.10]. | bridge-proto, media (to open the descriptors it receives) | `tokio`, `jsonschema`, `clap` |
| `camdeck-tests` (`tests/`) | test-only | Integration tests that cross crate or I/O boundaries (MediaMTX, wiremock, bridge supervision, perf probes). | all | `wiremock`, `tokio` |

Why this split and no finer one:

- **core has no I/O.** The UI, the providers and the bridge adapter all share the same
  traits, and core can be tested in milliseconds ([imou §6]: the UI only sees capabilities).
- **media is its own crate** because it is the only place with unsafe FFI (FFmpeg, D3D11),
  and it is the hot path that the RAM budget depends on ([stack "Decode"]).
- **lan holds both RTSP and ONVIF.** For a LAN camera these are one device: ONVIF
  `GetStreamUri` yields the RTSP URL, and URL presets are the fallback when ONVIF is off
  ([ezviz §1.2], [imou §6 conclusion 1]). Two crates would just pass a URL across.
- **bridge-proto is separate from bridge-host** so a bridge author does not pull in the
  supervisor, the Windows Job Object code or the core ([bridge §2.1]: any language,
  any author).
- **config owns secrets** so that exactly one crate touches the keyring, and it serializes
  writes ([stack "Secrets"], keyring issue #20).
- Not created: a separate `onvif`, `discovery`, `rtsp`, `ui-widgets`, `logging` or `utils`
  crate. Split one out only when a second consumer appears.

Dependency rules, enforced in CI with `cargo deny` bans and a workspace dep check:

- No crate except `camdeck-app` depends on `eframe`/`egui`.
- No crate except `camdeck-media` and `camdeck-bridge-host` uses `unsafe`. Everywhere else,
  `#![forbid(unsafe_code)]`.
- `camdeck-bridge-proto` depends on no other workspace crate.
- FFmpeg comes from `ffmpeg-sys-next` linked against a prebuilt LGPL shared build
  (`FFMPEG_DIR`), with the `build` feature off and `build-license-gpl` never set
  ([stack "License notes", "Build prerequisites"]).

---

## 3. Capability model

The model follows [imou §6] (live, ptz, snapshot, audio, playback, discovery, events, with
sub-flags probed per device) and [bridge §2.3] (provider capabilities are an upper bound,
and each device reports its own subset). These are the provider seams. In v1 the UI uses
`Live`, `Ptz` and `Snapshot`. `Discovery` is used by `lan` only. `Events` is defined so the
bridge mapping is complete, but v1 has no event UI. Audio and playback have only
capability flags in v1, and no trait yet (adding a trait now would be speculative).

```rust
// camdeck-core — signatures only. All futures are Send. Traits are object-safe via async-trait.

/// "lan", "bridge:<bridgeId>".
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProviderId(pub Arc<str>);

/// "<providerId>:<vendor-or-local-id>", stable across restarts ([bridge §2.4]).
/// lan devices use a UUID minted at add time: "lan:6f1c…".
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub Arc<str>);

/// Key into the secret store. Never contains the secret itself ([bridge §2.8]).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CredentialRef(pub Arc<str>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CapabilityKind { Live, Ptz, Snapshot, Audio, Playback, Discovery, Events }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StreamId { Main, Sub, Other(Arc<str>) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec { H264, H265, Mjpeg }

#[derive(Clone, Debug, Default)]
pub struct Capabilities {
    pub live: Option<LiveCaps>,
    pub ptz: Option<PtzCaps>,
    pub snapshot: Option<SnapshotCaps>,
    pub audio: Option<AudioCaps>,       // v1: reported, not used by the UI
    pub playback: Option<PlaybackCaps>, // v1: always None for `lan`
    pub events: Option<EventCaps>,      // v1: None for `lan` (ONVIF O4 is later)
    pub probed_at: Option<SystemTime>,  // None = not probed yet → UI shows only Live
}
pub struct LiveCaps   { pub streams: Vec<StreamInfo> }
pub struct StreamInfo { pub id: StreamId, pub codec: Option<Codec>, pub width: Option<u32>, pub height: Option<u32> }
pub struct PtzCaps    { pub continuous: bool, pub presets: bool, pub absolute: bool, pub relative: bool }
pub struct SnapshotCaps { pub device_side: bool }   // false: core grabs the displayed frame
pub struct AudioCaps  { pub listen: bool, pub talk: bool }
pub struct PlaybackCaps { pub sd: bool, pub cloud: bool }
pub struct EventCaps  { pub kinds: Vec<EventKind> }

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub name: String, pub manufacturer: Option<String>, pub model: Option<String>,
    pub firmware: Option<String>, pub online: bool,
}

/// What a provider hands to the media pipeline. Mirrors the bridge descriptor ([bridge §2.5]).
#[derive(Clone, Debug)]
pub enum SourceDescriptor {
    Rtsp {
        url: RtspUrl,                  // RtspUrl rejects userinfo at construction
        transport: RtspTransport,      // Tcp (default) | Udp
        auth: Option<CredentialRef>,   // resolved by the core, never by the provider's caller
        codec_hint: Option<Codec>,
        quirks: QuirkSet,              // data from the preset/quirk table ([bridge §3.3])
    },
    // Reserved; v1 media returns Error::NotSupported for these:
    Pipe { name: String },
    Http { kind: HttpKind, url: Url, expires_at: Option<SystemTime> }, // hls | flv | webrtc-whep
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn id(&self) -> &ProviderId;
    /// Upper bound of what any device of this provider can do.
    fn capabilities(&self) -> ProviderCapabilities;
    /// Devices this provider currently knows (from config for `lan`, from devices.list for bridges).
    async fn devices(&self) -> Result<Vec<Arc<dyn Device>>, Error>;
    /// Add a device the user entered by hand. Bridges return NotSupported (they add via login).
    async fn add_device(&self, spec: DeviceSpec) -> Result<Arc<dyn Device>, Error>;
    async fn remove_device(&self, id: &DeviceId) -> Result<(), Error>;
    fn discovery(&self) -> Option<&dyn Discovery> { None }
    /// Device added/removed/updated/online-state, provider health. Never ends while the provider lives.
    fn changes(&self) -> BoxStream<'static, ProviderEvent>;
}

#[async_trait]
pub trait Device: Send + Sync {
    fn id(&self) -> &DeviceId;
    fn info(&self) -> DeviceInfo;
    /// Last probed set; cheap, no I/O.
    fn capabilities(&self) -> Capabilities;
    /// Probe the device and store the result ([imou §6 conclusion 2]: probe, do not assume).
    async fn probe(&self) -> Result<Capabilities, Error>;
    fn live(&self) -> Option<&dyn LiveStream> { None }
    fn ptz(&self) -> Option<&dyn Ptz> { None }
    fn snapshot(&self) -> Option<&dyn Snapshot> { None }
    fn events(&self) -> Option<&dyn Events> { None }
}

#[async_trait]
pub trait LiveStream: Send + Sync {
    /// Returns where to pull media from. The provider never touches media bytes.
    async fn open(&self, stream: StreamId) -> Result<StreamSession, Error>;
    async fn close(&self, session: &SessionId) -> Result<(), Error>;
}
pub struct StreamSession { pub id: SessionId, pub source: SourceDescriptor }

#[derive(Clone, Copy, Debug)]
pub struct PtzVelocity { pub pan: f32, pub tilt: f32, pub zoom: f32 } // each in -1.0..=1.0

#[async_trait]
pub trait Ptz: Send + Sync {
    /// Continuous move. Callers always follow with `stop`; `timeout` is the device-side safety net.
    async fn continuous_move(&self, v: PtzVelocity, timeout: Duration) -> Result<(), Error>;
    async fn stop(&self) -> Result<(), Error>;
    async fn presets(&self) -> Result<Vec<Preset>, Error>;          // NotSupported unless caps.presets
    async fn goto_preset(&self, id: &PresetId) -> Result<(), Error>;
}

#[async_trait]
pub trait Snapshot: Send + Sync {
    /// Device-side snapshot (ONVIF GetSnapshotUri, bridge snapshot.get). Optional:
    /// the default snapshot path is the displayed frame ([imou §6 conclusion 4]).
    async fn snapshot(&self, max_width: Option<u32>) -> Result<Image, Error>; // Image { mime, bytes }
}

#[async_trait]
pub trait Discovery: Send + Sync {
    /// One scan round; results are candidates, not devices, until the user adds them.
    async fn scan(&self, timeout: Duration) -> Result<Vec<DiscoveredDevice>, Error>;
}
pub struct DiscoveredDevice {
    pub endpoint: Url,               // ONVIF XAddr
    pub manufacturer: Option<String>, pub model: Option<String>, pub name: Option<String>,
    pub suggested_preset: Option<PresetKey>, // chosen from Manufacturer ([imou §6] discovery row)
}

pub trait Events: Send + Sync {
    fn subscribe(&self, kinds: &[EventKind]) -> Result<BoxStream<'static, DeviceEvent>, Error>;
}
```

Rules on these seams:

1. The UI renders a control only if the **device** capability says so ([bridge §2.3]).
   Capabilities that are not probed are treated as absent, except `live`.
2. `SourceDescriptor` never contains a secret. The media pipeline resolves `auth` through the
   `SecretStore` (§6) at connect time and keeps the secret only inside the retina session
   ([bridge §2.8], [bridge §3.2] RTSP row).
3. A provider never decodes, transcodes or proxies media ([bridge §1.3, §2.5]).
4. `BridgeProvider` maps 1:1 onto `camdeck-bridge/1` methods (see `docs/bridge-protocol.md` §9).

---

## 4. Media pipeline

The design follows the v1 path in [stack "Decode and the path to the screen"]:
retina → Annex B access units → FFmpeg D3D11VA → one GPU copy into a glow texture
→ `egui::Image`.

### 4.1 Threads

| Thread | Count | Work |
|---|---|---|
| UI (main) | 1 | eframe event loop. Uploads/binds the newest frame per visible tile on repaint. Never blocks on I/O. |
| tokio runtime | 2 workers (`worker_threads(2)`) | retina sessions, ONVIF HTTP, WS-Discovery, bridge stdio, keyring calls through `spawn_blocking`. |
| Decoder | 1 per open stream | Blocking FFmpeg `send_packet`/`receive_frame` on a shared D3D11 device. Plain `std::thread` so a slow decode cannot stall the async workers. |
| Log writer | 1 | `tracing-appender` non-blocking writer. |

One `ID3D11Device` is created at startup with multithread protection on
(`ID3D10Multithread::SetMultithreadProtected`). All decoders share it through an
`AVHWDeviceContext` that CamDeck owns ([stack "Decode"]: "whose `ID3D11Device` the
caller owns").

### 4.2 Frame path

1. **Connect.** `camdeck-media::open(descriptor)` resolves the `CredentialRef`, creates a
   retina session over **RTP/TCP interleaved** (never UDP, since retina has no reorder
   buffer; [stack "RTSP"]), and sets the session options from the descriptor's `QuirkSet`
   (EZVIZ SDP leniency, [ezviz §1.3]).
2. **Demux.** A tokio task reads `retina::codec::VideoFrame`s (Annex B, H.264 or H.265)
   and pushes them into a **bounded** `std::sync::mpsc::sync_channel(32)` to the decoder thread.
3. **Decode.** The decoder thread feeds FFmpeg (`hw_device_ctx` = shared D3D11VA). The
   output frame is an `ID3D11Texture2D` array slice (NV12, or P010 for 10-bit HEVC).
4. **Convert + scale (GPU).** An `ID3D11VideoProcessor` blits the slice into the tile's
   **BGRA render texture at tile size** (not source size). This is the single GPU copy that
   [stack] budgets. Scaling to tile size is what keeps 16 tiles affordable.
5. **Hand-off.** The tile texture is a DXGI shared texture opened in GL through
   `WGL_NV_DX_interop2` and registered with egui via `egui_glow::Painter::register_native_texture`.
   The decoder publishes `(frame_seq, pts, size)` into the tile's `FrameSlot`
   (`Mutex<Option<FrameMeta>>`, latest-wins) and calls `ctx.request_repaint()`.
   Interop locks (`wglDXLockObjectsNV`) are held only around the UI's draw.
6. **Draw.** On repaint the UI paints `egui::Image` with that texture id.

If `WGL_NV_DX_interop2` is missing or fails on the target GPU, the fallback is a CPU readback
of the **tile-sized** BGRA texture into an egui `TextureHandle`. That costs about 2 MB per tile
at 960×540, not 14 MB per frame at 2560×1440. If even that fails the RAM/CPU budget, the
first spike's exit rule applies: switch eframe to wgpu and re-measure ([stack "What to measure
first", "UI"]). This choice is a **spike gate**, not a design fork, and is recorded in ADR-0005.

### 4.3 Back-pressure

- **Network → decoder.** The channel is bounded at 32 access units. If it is full, the demux
  task enters *skip-to-IDR*: it drops access units until the next keyframe, then resumes.
  Dropping non-key frames alone would corrupt the picture, so whole GOP tails are dropped.
- **Decoder → UI.** Latest-wins. The `FrameSlot` holds one frame, and a new one overwrites
  an unshown one. The UI never queues frames, so a slow UI costs dropped frames, not memory.
- **Hidden tiles.** For tiles that are scrolled out, minimised or behind a fullscreen tile,
  the decoder keeps running so reconnect stays warm, but step 4 is skipped. Grid pages that
  are not visible close their streams after 30 s.
- **No A/V sync and no audio playback in v1** (not in scope). Presentation is "as decoded".
  EZVIZ wallclock quirks ([ezviz §1.3]) therefore do not affect v1.

### 4.4 Main/sub switching

Selection rule, evaluated when the tile size changes and stable for 500 ms:

- Tile height in physical pixels ≤ 1.5 × sub height (or ≤ 720 px when sub height is
  unknown) → `Sub`. Otherwise `Main`.
- Layout 1×1 and fullscreen → `Main`. Layouts 3×3 and 4×4 → always `Sub`.
- **Make-before-break.** Open the new stream, keep drawing the old texture until the new
  stream has decoded its first frame, then close the old session. The user never sees black.
- A device without a sub stream stays on `Main` and is scaled on the GPU (step 4).

Sub streams are H.264 on Imou and are the HA default on EZVIZ ([imou §1], [ezviz §1.2]).
This keeps the many-tile layouts on cheap decode.

### 4.5 Reconnect

- Every error from retina or the decoder, and a stall (no frame for 10 s), triggers a
  reconnect. The library does not reconnect by itself ([stack "RTSP"]: reconnect is the
  app's job).
- Backoff: 1 s, 2 s, 4 s … capped at 30 s, ±20 % jitter, reset after 60 s of healthy
  playback. Tile states: `Connecting → Live → Reconnecting(n, next_at) → Live`, plus
  `AuthFailed`, which stops retrying and asks for the secret. RTSP 401 → AuthFailed.
- `Offline` from ONVIF probes does not stop RTSP retries. Media and control fail separately.

### 4.6 RAM budget

Target: **private working set < 80 MB with two live 2K streams**, measured as Task
Manager "Memory (private working set)" after 60 s. Budget per part:

| Part | Budget | Basis |
|---|---|---|
| eframe/glow window, fonts, egui state | ≤ 35 MB | ~31 MB TM idle eframe/glow [stack "UI"] |
| tokio, reqwest, tracing, config, FFmpeg DLL images | ≤ 12 MB | Estimate; first spike measures it |
| Per live stream: retina buffers + 32-AU queue + FFmpeg decoder context (CPU side) | ≤ 12 MB | 2K H.265 at ≤ 4 Mbps: 32 AUs ≈ 1 MB; decoder contexts are mostly GPU-resident |
| Tile texture (GPU memory, not counted in private WS) | ~2–15 MB GPU | BGRA at tile size |
| **Total, 2 streams** | **≤ 71 MB** | 9 MB margin |

GPU process memory is recorded too, but it does not count against the 80 MB target. The
first spike must confirm the per-stream figure. If it does not hold, the per-stream queue
depth and the decoder `extra_hw_frames` are the first knobs to turn ([stack "What to measure first"]).

### 4.7 Cold start (< 1 s to first painted window)

- FFmpeg DLLs are **delay-loaded** (`/DELAYLOAD:avcodec-*.dll` etc.), so the window paints
  before FFmpeg is mapped.
- Startup reads `config.toml` and `layout.toml` (a few KB), paints the grid skeleton with
  device names, then starts the stream opens in the background.
- Keyring reads happen per stream open, not at startup. Bridges spawn after the first paint.
  WS-Discovery runs only when the user opens "Add camera".
- Definition: from process creation to the first `eframe` frame presented. Time-to-first-video
  is logged as a separate metric with no v1 target.

---

## 5. Bridge host

Normative wire format: `docs/bridge-protocol.md`. This section covers the core side
([bridge §2.2, §2.9]).

### 5.1 Finding and spawning

- Bridges are found at `<camdeck.exe dir>\bridges\<id>\bridge.toml` (manifest, [bridge §2.2]).
  A bridge runs only if `config.toml` has `[bridges.<id>] enabled = true`. v1 release builds
  ship **no** bridges; the fake one exists for tests and dev builds only.
- Spawn uses `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_JOB_LIST`, so the child is inside
  its Job Object from its first instruction (no spawn/assign race). Flags are
  `CREATE_NO_WINDOW` and `CREATE_UNICODE_ENVIRONMENT`. The command line is `<exec> --stdio`.
  The working dir is `%APPDATA%\CamDeck\bridges\<id>\` (the bridge `dataDir`, which
  holds no secrets). The environment is minimal: no inherited `CAMDECK_*` variables.
- One Job Object per bridge, with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`,
  `JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION` (no WER dialog),
  `JOB_OBJECT_LIMIT_PROCESS_MEMORY` (default 256 MB; a manifest may ask for less) and
  `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` = 8.
  If `camdeck.exe` dies, Windows closes the job handle and every bridge process dies with it.
- stdin/stdout are anonymous pipes for framed JSON-RPC. stderr is read line by line (lines
  capped at 8 KiB), passed through the redactor (§7) and written to
  `logs\bridge-<id>.log`.

### 5.2 Isolation guarantees (a crashing bridge never crashes the app)

- No shared memory, no DLL loading, no callback into bridge code. Only bytes on pipes.
- The reader task enforces limits: frames ≤ 4 MiB (an inline snapshot is ≤ 2 MB of base64,
  [bridge §2.6]), a valid UTF-8 JSON object, and no more than 64 outstanding requests per
  bridge. A violation counts as a crash (kill job → `CRASHED`). It is never a panic in the core.
- Each request has a timeout: 10 s by default, 15 s for `stream.open`, 60 s for `login.*`.
  A timeout fails only that call (`Error::Timeout`).
- All bridge-host code runs in tokio tasks under `catch_unwind` boundaries, and their
  failures are surfaced as `ProviderEvent::Health`. The UI shows the bridge state, and
  its devices show "bridge unavailable".
- `rtsp` descriptors point at the camera, so live tiles keep playing while their bridge
  restarts ([bridge §2.9]).

### 5.3 Supervisor state machine

```
STARTING ──initialize ok──▶ RUNNING
STARTING ──-32001──────────▶ INCOMPATIBLE   (no restart; shown in settings)
RUNNING  ──exit / 3 missed $/ping (10 s apart) / protocol violation──▶ CRASHED
CRASHED  ──▶ BACKOFF(delay) ──timer──▶ STARTING
any      ──5 crashes in 10 min──▶ DISABLED (until the user presses Retry; shows log path)
RUNNING  ──user disables / app exit──▶ shutdown → exit, kill job after 3 s
```

- Backoff: 1 s, 2 s, 4 s … capped at 5 min, ±20 % jitter ([bridge §2.9]).
- Restart replay: `initialize` → `initialized` → `account.connect` for each account with
  stored credentials → `stream.open` for every tile that was live on a bridge descriptor.
- Accounts in `BAD_CREDENTIALS` or with `blockAutoReconnect` are not replayed; the UI asks
  the user to log in again.
- Clock, randomness and the process launcher are injected (`trait Clock`, `trait Spawner`
  internal to the crate), so backoff and the breaker are unit-tested without real time.

---

## 6. Config and secret store

### 6.1 Files

| Path | Content | Writer |
|---|---|---|
| `%APPDATA%\CamDeck\config.toml` | `version`, cameras (id, name, provider, host, ports, username, preset, stream overrides, quirk overrides), bridges enable flags, snapshot dir, log level | `camdeck-config`, atomic (`.tmp` + `ReplaceFileW`) |
| `%APPDATA%\CamDeck\layout.toml` | `version`, grid size (1/4/9/16), page → tile → device id, fullscreen tile | same |
| `%APPDATA%\CamDeck\import-done.toml` | Marker plus a summary of the one-time Studio import | importer |
| `%APPDATA%\CamDeck\logs\` | `camdeck.log.YYYY-MM-DD`, `bridge-<id>.log` | tracing |
| `%APPDATA%\CamDeck\bridges\<id>\` | Bridge `dataDir` (non-secret cache) | bridge |

All runtime data stays under `%APPDATA%\CamDeck`, as the owner requires. Moving logs and
caches to the non-roaming `%LOCALAPPDATA%` is an open owner decision (design spec). The `CAMDECK_HOME` env var overrides the
root for tests and portable dev runs. The install location of `camdeck.exe` is the user's
choice (portable folder or installer path, an E:-drive path by default for the owner) and
holds no state. Reasons for TOML over the alternatives: ADR-0008.

```toml
# config.toml (example, fake values)
version = 1

[[camera]]
id       = "lan:6f1c2a7e-0d7b-4a51-9a43-2b8f8d1e9c10"
name     = "Cổng trước"
provider = "lan"
preset   = "ezviz-h8c"            # data-driven URL templates + quirks
host     = "192.168.1.20"
rtsp_port  = 554
onvif_port = 80
username = "admin"               # not secret
# password: Credential Manager, target "camdeck/lan:6f1c2a7e-…"

[snapshots]
dir = 'C:\Users\me\Pictures\CamDeck'   # importer may seed from Studio PhotoPath
```

Presets are compiled-in data (`camdeck-lan/presets.toml`, `include_str!`), never code
([bridge §1.3] "data-driven URL templates"):

| Preset | Main | Sub | Notes / source |
|---|---|---|---|
| `ezviz-h8c` | `/Streaming/Channels/101` | `/Streaming/Channels/102` | User `admin`, secret = 6-char verification code. RTSP must be enabled and Image Encryption turned OFF in the EZVIZ app. Quirks: lenient SDP. ONVIF port 80, firmware ≥ V5.3.8 ([ezviz §0, §1.1–1.3]) |
| `dahua-imou` | `/cam/realmonitor?channel=1&subtype=0` | `…&subtype=1` | User `admin`, secret = safety code. Main is often H.265, sub H.264 ([imou §1]) |
| `generic` | user-entered path | user-entered path | — |

ONVIF `GetStreamUri` (Media2 when advertised) wins over the template whenever ONVIF answers
([ezviz §1.2], [bridge §3.1] O2). The template is the fallback when ONVIF is off.

### 6.2 Secret store

- `SecretStore` (in `camdeck-config`) wraps `keyring` 4.x. Service is `camdeck`, user is the
  `CredentialRef` string: `lan:<uuid>` for LAN cameras, `bridge/<bridgeId>/<accountId>[/<name>]`
  for bridge credentials ([stack "Secrets"]).
- All writes go through one `tokio::sync::Mutex` (keyring issue #20). Reads go through
  `spawn_blocking` and happen per connect. Secrets are cached in memory only as
  `SecretString` (zeroized on drop) while a session needs them.
- Secrets never appear in config files, URLs, logs, crash dumps or bridge `dataDir`
  ([AGENTS.md], [bridge §2.8]). `RtspUrl` rejects userinfo. The retina session gets the
  credential as a separate `Credentials` value.

### 6.3 One-time EZVIZ Studio importer

Read-only. It runs once, offered on first start if an EZVIZ Studio install or profile is
found, and the result is recorded in `import-done.toml`. It never writes to the Studio
folders and never starts Studio (AGENTS.md). What it reads ([studio §4]):

| Source | Imported | Never imported |
|---|---|---|
| `config/AppConfig.ini` `[Path]` | `PhotoPath` → snapshot dir default (`RecordPath` stored for later) | everything else |
| `UserConfig.xml` `/UserData/Device` | `Name` | `Key`, `PermanentKey` |
| LocalDB sqlite `LocalDeviceDB` | `IPv4Address`, `Port`, `SerialNO` (as a match key only) | — |
| `config/PlayScene_<user>.ini` | `LayoutCount`, window → device mapping | — |
| `config/DevInfoConfig.ini` `[DevInfo]` | device list (keys only) | — |
| `LocalConfig.xml`, `LoginTrace.xml`, `CrashReportConfig.ini`, `NpfOccupy.xml` | — | **whole file** (secrets / account names) |

- The sqlite file is opened with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_URI` and `immutable=1`.
  Its location in the user profile is unknown ([studio "Open items"]). The importer looks
  in a short list of candidate folders, and the user can also pick the file. If it is not
  found, the import continues without IPs.
- Imported cameras use the `ezviz-h8c` preset with no secret. The UI marks them "needs
  verification code".
- The importer's parsers are pure functions over byte slices. They are unit-tested with
  synthetic fixtures containing fake names, IPs and keys, and the tests assert that no key
  value reaches the output.

---

## 7. Error model and logging

### 7.1 Errors

- Library crates use `thiserror`. `camdeck-app` uses `anyhow` only at the composition root.
- `camdeck_core::Error` is the cross-seam error, and it maps 1:1 to bridge codes
  ([bridge §2.7]):

| `Error` variant | Bridge code | Retry policy (core) | UI |
|---|---|---|---|
| `NotSupported { capability }` | −32010 | never | hide control |
| `Auth { user_action }` | −32020 | never; ask user | "Nhập lại mật khẩu / mã xác minh" |
| `Offline { device }` | −32030 | backoff | tile "Offline" |
| `Timeout` | −32031 | yes | transient toast |
| `RateLimited { retry_after }` | −32040 | after `retry_after` | — |
| `Vendor { code, message }` | −32050 | per call site | message shown |
| `Incompatible { supported }` | −32001 | never | bridge "incompatible" |
| `Protocol(String)` | −32700/−32600/−32601/−32602 | bridge: crash path | — |
| `Media(MediaError)` / `Io` / `Internal` | −32099 | yes (backoff) | tile "Reconnecting" |

- `Error::retry_policy()` is the single place that decides retries. UI strings are
  Vietnamese and live in the app. Errors and bridges carry English messages only
  ([bridge §2.7]).
- `Display` for every error is secret-free by construction, because errors carry
  `DeviceId`/`CredentialRef`, never URLs with credentials or secret values.

### 7.2 Logging

- `tracing` + `tracing-subscriber` (`EnvFilter`, default `info`, override with `CAMDECK_LOG`
  or `config.toml` `log_level`) + `tracing-appender` daily rolling, `max_log_files = 7`,
  in `%APPDATA%\CamDeck\logs`. This is a deliberate contrast to Studio's TRACE-by-default
  37 MB log folder ([studio §3]).
- Redaction, in three layers:
  1. **Types.** `SecretString` `Debug`/`Display` print `[REDACTED]`. `RtspUrl`/`Url` are
     logged through `Redacted<&Url>`, which drops userinfo and the values of query keys
     matching `pass|pwd|token|key|secret|code`.
  2. **Bridge stderr and protocol traces.** Every `{"secret": …}` value is masked
     ([bridge §2.8]). Exact values of secrets the core has handed to that bridge are replaced
     before writing.
  3. **Test.** A sentinel fake secret is pushed through every path (config, connect, bridge
     login, failing RTSP auth). The test then asserts the sentinel occurs in no log file,
     no config file and no `dataDir` (mirrors conformance check 8).
- Per-frame events are `trace!` only. Steady-state INFO output is about one line per
  connect, reconnect or state change.

---

## 8. Testing strategy

Runner: `cargo nextest run --workspace` (process per test, which matters once FFmpeg global
init is in the suite; [stack "Testing"]). Gate: `cargo deny check` (licenses, bans,
advisories) and `cargo audit` in CI. Tests use fake credentials only (AGENTS.md).

| Layer | Where | What | External needs |
|---|---|---|---|
| Unit | inline `#[cfg(test)]` in each crate | capability mapping, SOAP request builders and response parsers (recorded fixtures with credentials stripped, [bridge §3.3]), WS-Security PasswordDigest with clock offset, URL presets, `RtspUrl` rejects userinfo, backoff and circuit breaker with a fake clock, sub/main selection rule, `FrameSlot` latest-wins, skip-to-IDR, config round-trip and atomic save, importer parsers on synthetic files, redaction, framing codec (split reads, oversized frames) | none |
| RTSP integration | `tests/media_*.rs` | MediaMTX + FFmpeg test pattern at 2560×1440, H.264 and HEVC variants ([stack "Testing"] command line). Checks: first frame < 5 s; codec detected; reconnect after the publisher is killed and restarted; skip-to-IDR under an artificially slow decoder; main→sub make-before-break | `mediamtx.exe`, `ffmpeg.exe` from `tools/` or `CAMDECK_TOOLS`; **skipped with a message if missing** |
| ONVIF integration | `tests/onvif_*.rs` | `wiremock` fakes: unauthenticated `GetSystemDateAndTime`, UsernameToken then 401 → digest fallback, `GetProfiles`/`GetStreamUri` (Media1 and Media2), `ContinuousMove`/`Stop`, `GetPresets`/`GotoPreset`, SOAP faults → `NotSupported`, slow device → timeout without blocking other cameras | none |
| Discovery | `tests/discovery.rs` | Fake WS-Discovery responder on loopback unicast (multicast is not reliable on CI): ProbeMatches parsing, duplicate suppression, Manufacturer → preset suggestion | none |
| Bridge conformance | CI job | `camdeck-bridge-conformance --bridge camdeck-bridge-fake.exe --fixture tests/fixtures/fake-account.json`, all 10 checks of [bridge §2.10] (check 6 opens the `rtsp` descriptor against MediaMTX and is skipped if absent) | MediaMTX (optional) |
| Supervisor | `tests/bridge_host.rs` | Fake bridge fault switches: crash after N messages → restart with backoff; 5 crashes → `DISABLED`; hang → ping timeout → kill; stdout garbage → crash path; oversized frame; `--leak-secret` → redacted in log; the core process survives all of them; Job Object kills the child when the host handle drops | none |
| UI smoke | `tests/ui_smoke.rs` | eframe headless is not reliable on CI GPUs, so the app state model (`AppState` reducer: add camera, layout change, tile state transitions) is tested without a window | none |
| Perf | `tests/perf.rs`, `#[ignore]`; nightly/manual on owner-class hardware | Launches `camdeck.exe --perf-report <file>` with `CAMDECK_HOME` pointing at a temp config of 2 MediaMTX 2K streams. Reads process-creation → first-present time from the report and private working set via `GetProcessMemoryInfo` after 60 s. Asserts **< 1 s** and **< 80 MB**. Also records 16-tile numbers (informational) | MediaMTX, FFmpeg, a real GPU |

CI VMs have no real GPU (D3D11 falls back to WARP), so CI runs everything except the perf
gate. The perf gate is required before a release and after any change to `camdeck-media`
or `camdeck-app` rendering.

---

## 9. Build prerequisites (Windows 11 x64)

Owner rule: all software is installed on **E:**, never C:. The list follows
[stack "Build prerequisites"] with paths adjusted:

| Tool | Location | Notes |
|---|---|---|
| Rust stable (rustup) | `E:\Applications\Rust` (`RUSTUP_HOME`, `CARGO_HOME` set there) | — |
| MSVC Build Tools 2022, C++ workload | install path on E: | needed by `windows`, `ffmpeg-sys-next` link |
| LLVM / libclang | `E:\Applications\LLVM` (`LIBCLANG_PATH`) | bindgen for `ffmpeg-sys-next` |
| FFmpeg 9.0 LGPL **shared** (BtbN `win64-lgpl-shared`) | `tools/ffmpeg/` in the repo checkout, git-ignored, fetched by a script | `FFMPEG_DIR` points here. DLLs ship next to `camdeck.exe` and stay replaceable (LGPL) |
| MediaMTX | `tools/mediamtx/`, git-ignored | integration tests only |
| cargo-nextest, cargo-deny, cargo-audit | in `CARGO_HOME` (E:) | — |

Never put anything under `E:\Applications\Ezviz Studio` (read-only evidence).

---

## 10. Sequence: open a live tile

```mermaid
sequenceDiagram
  autonumber
  actor U as User
  participant UI as camdeck-app (UI thread)
  participant P as Provider (lan or BridgeProvider)
  participant B as Bridge process (only for bridge devices)
  participant M as camdeck-media (tokio task)
  participant S as SecretStore (keyring)
  participant D as Decoder thread (FFmpeg D3D11VA)
  participant C as Camera (RTSP)

  U->>UI: drop device on tile / open layout
  UI->>UI: pick StreamId from tile size (main/sub rule)
  UI->>P: LiveStream::open(stream)
  alt lan provider
    P->>P: cached GetStreamUri, or preset template
  else bridge provider
    P->>B: stream.open {deviceId, stream, prefer:["rtsp"]}
    B-->>P: {sessionId, kind:"rtsp", url, auth:{credentialRef}}
  end
  P-->>UI: StreamSession{SourceDescriptor::Rtsp, no secret}
  UI->>M: open(descriptor, tile FrameSlot)
  M->>S: get(credentialRef)  (spawn_blocking)
  S-->>M: SecretString
  M->>C: DESCRIBE/SETUP/PLAY (TCP interleaved, digest)
  C-->>M: SDP + RTP (H.264/H.265)
  loop every access unit
    M->>D: Annex B AU (bounded queue 32, skip-to-IDR when full)
    D->>D: decode to ID3D11Texture2D, VideoProcessor blit to tile BGRA texture
    D->>UI: FrameSlot = latest; request_repaint()
    UI->>UI: draw egui::Image(native GL texture via WGL_NV_DX_interop2)
  end
  Note over M,C: on error or 10 s stall: backoff 1 s→30 s ±20 %, reopen<br/>(bridge sessions: stream.open again)
  U->>UI: close tile / resize to other stream
  UI->>M: close (after make-before-break if switching)
  UI->>P: LiveStream::close(session)
  P-->>B: stream.close {sessionId} (bridge only)
```
