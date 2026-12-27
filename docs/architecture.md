# CamDeck architecture

Status: accepted for v1 (2026-11-22), revised after the design reviews
(`docs/reviews/`). Design: `docs/superpowers/specs/2026-11-22-camdeck-design.md`.
Decisions: `docs/adr/`. Bridge wire format: `docs/bridge-protocol.md`.
Diagrams: `docs/diagrams/README.md`.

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
  ([bridge §2]). v1 ships the protocol, the supervisor, a reference fake bridge and one real bridge, `ezviz` (§2.1).
- **One media pipeline** that every live source flows into. A provider (in-process or
  bridge) only returns a *source descriptor*. The core does all demux and decode itself, so
  nothing is decoded twice ([bridge §1.3, §2.5]).
- **One capability model**. The UI sees capabilities and never brands ([imou §6]).

```mermaid
flowchart LR
  subgraph camdeck.exe
    UI["camdeck-app<br/>eframe/egui (glow)<br/>grid · PTZ pad · settings · frame upload"]
    CORE["camdeck-core<br/>capability traits · ids · errors<br/>SecretStore trait · DecodedFrame/FrameSlot"]
    CFG["camdeck-config<br/>TOML · KeyringSecretStore · Studio importer"]
    MEDIA["camdeck-media<br/>retina RTSP · FFmpeg D3D11VA / CPU<br/>tile sessions · device manager"]
    LAN["camdeck-lan<br/>Provider 'lan': ONVIF SOAP · WS-Discovery · URL presets"]
    BRIDGE["camdeck-bridge<br/>proto: JSON-RPC types · framing · schema<br/>host: supervisor · Job Object · BridgeProvider"]
  end
  BR["bridge process(es)<br/>camdeck-bridge-ezviz.exe · camdeck-bridge-fake.exe (tests)"]
  CAM["IP camera<br/>RTSP 554 · ONVIF 80"]
  KR[("Windows Credential Manager")]
  FS[("<DataDir><br/>config.toml · layout.toml")]

  UI --> CORE
  UI --> MEDIA
  UI --> CFG
  UI --> LAN
  UI --> BRIDGE
  LAN --> CORE
  BRIDGE --> CORE
  MEDIA --> CORE
  CFG --> CORE
  CFG --> KR
  CFG --> FS
  BRIDGE <-- "stdio JSON-RPC (control only)" --> BR
  LAN -- "SOAP/HTTP digest" --> CAM
  MEDIA -- "RTSP over TCP (media)" --> CAM
  BR -- "HTTPS (rustls + ring), ezviz bridge only" --> CLOUD[(EZVIZ cloud)]
```

---

## 2. Cargo workspace

The repository root holds a virtual `Cargo.toml` workspace. Following AGENTS.md, production
crates live in `src/<crate>/` and cross-crate integration tests live in `tests/`
(a test-only package, `camdeck-tests`). Unit tests stay inline in `#[cfg(test)]` modules.
Nine packages; the cuts from the first draft are recorded in ADR-0011, and the ninth
(`camdeck-bridge-ezviz`) in ADR-0012.

| Crate (path) | Kind | Responsibility (one line) | Allowed workspace deps | Allowed external deps |
|---|---|---|---|---|
| `camdeck-core` (`src/camdeck-core`) | lib | Capability model (traits and types), ids, error model, `SecretString`, the `SecretStore` trait, `RtspAuth`, `SourceOpener`, `DecodedFrame`/`FrameSlot`, redaction helpers. **No I/O.** Feature `test-support` adds `InMemorySecretStore`. | — | `thiserror`, `serde`, `tokio` (`sync`), `fastrand`, `secrecy`, `url` |
| `camdeck-media` (`src/camdeck-media`) | lib | Tile sessions (§4.9), RTSP demux with retina, decode with FFmpeg D3D11VA or CPU (§4.2), the D3D11 device manager (§4.8), frame hand-off into `FrameSlot`, full-resolution snapshots. FFmpeg, D3D11 and WASAPI build on Windows only; the `live` module (RTSP to access units, no decode) builds everywhere for the phone engine. **No egui, no GL.** | core | `retina`, `ffmpeg-sys-next` (no `ffmpeg-next`), `tokio`, `windows`, `tracing` |
| `camdeck-lan` (`src/camdeck-lan`) | lib | The in-process provider `lan`: thin ONVIF SOAP client (device, media, PTZ), WS-Discovery, brand URL presets as data, capability probing. | core | `reqwest` (no TLS features), `diqwest`, `quick-xml`, `sha1`, `base64`, `rand`, `socket2`, `tokio`, `uuid`, `tracing` |
| `camdeck-bridge` (`src/camdeck-bridge`) | lib | Module `proto`: `camdeck-bridge/1` message types, Content-Length framing codec, error codes, generated JSON Schema. Module `host` (default feature `host`): manifests, Job Object spawn, JSON-RPC client, supervisor, `BridgeProvider`. Third-party Rust bridges use `default-features = false` and get `proto` only. | core (only with `host`) | `serde`, `serde_json`, `tokio`, `thiserror`, `schemars`; with `host`: `windows`, `toml`, `tracing` |
| `camdeck-config` (`src/camdeck-config`) | lib | `config.toml` / `layout.toml` load, version migration and atomic save, `KeyringSecretStore`, the one-time EZVIZ Studio importer (INI/XML only). | core | `serde`, `toml`, `keyring-core`, `windows-native-keyring-store`, `quick-xml`, `tracing` |
| `camdeck-app` (`src/camdeck-app`) | bin `camdeck.exe` | eframe UI, GL texture upload from `FrameSlot`s, composition root (wires providers, media and config), logging setup, single instance (named mutex plus hidden top-level window). The only crate that knows every other crate. | all libs above | `eframe` (glow, accesskit), `tracing-subscriber`, `tracing-appender`, `anyhow`, `windows` |
| `camdeck-bridge-testkit` (`src/camdeck-bridge-testkit`) | bins `camdeck-bridge-fake`, `camdeck-bridge-conformance` | The reference fake bridge (simulated devices, fake credentials, MediaMTX URLs, fault switches `--crash-after`, `--hang`, `--stdout-garbage`, `--leak-secret`, `--slow-ping`) and the conformance runner for any bridge executable (§8, [bridge-protocol §13]). | bridge (`default-features = false`) | `tokio`, `serde_json`, `jsonschema`, `clap` |
| `camdeck-bridge-ezviz` (`src/camdeck-bridge-ezviz`) | bin `camdeck-bridge-ezviz.exe` | The `ezviz` bridge: EZVIZ account sign-in with MFA, session keep-alive, cloud device list and cloud PTZ, over `camdeck-bridge/1` on stdio (§2.1). One of the crates with a TLS stack (ADR-0012, ADR-0043). `--fake` swaps the HTTPS client for a fixture. | bridge (`default-features = false`), bridge-sdk | `reqwest` (`rustls-no-provider`), `rustls` (ring), `tokio`, `serde`, `serde_json`, `secrecy`, `thiserror`, `md-5`, `uuid`, `time` |
| `camdeck-mobile` (`src/camdeck-mobile`) | lib + `cdylib`/`staticlib` | The headless phone engine (ADR-0042): one camera list, LAN cameras, the EZVIZ and Imou bridges in-process, live access units for the phone's own decoder, snapshot, PTZ, notifications, exposed to Kotlin and Swift with UniFFI. Never part of `camdeck.exe`. | core, config, lan, media, bridge, bridge-ezviz, bridge-imou | `uniffi`, `rustls` (ring), `tokio`, `thiserror`, `tracing` |
| `camdeck-tests` (`tests/`) | test-only | Integration tests that cross crate or I/O boundaries (MediaMTX, wiremock, bridge supervision, device-loss fault injection, perf probes). | all | `wiremock`, `tokio` |

Why this split and no finer one:

- **core has no I/O.** The UI, the providers and the bridge adapter all share the same
  traits, and core can be tested in milliseconds ([imou §6]: the UI only sees capabilities).
  Seams that more than one crate needs (secret lookup, frame hand-off, re-opening a source)
  are traits or plain types in core, so no lib crate depends on another lib crate.
- **media is its own crate** because it is the main place with unsafe FFI (FFmpeg, D3D11),
  and it is the hot path that the RAM budget depends on ([stack "Decode"]). It never sees
  egui or GL: it fills CPU buffers and calls an injected repaint callback.
- **lan holds both RTSP and ONVIF.** For a LAN camera these are one device: ONVIF
  `GetStreamUri` yields the RTSP URL, and URL presets are the fallback when ONVIF is off
  ([ezviz §1.2], [imou §6 conclusion 1]). Two crates would just pass a URL across.
- **One bridge crate, two modules.** A bridge author still avoids the supervisor and the
  Windows code by turning off the `host` feature ([bridge §2.1]: any language, any author),
  without a second crate to version while no external bridge exists (ADR-0011).
- **One test-kit crate** holds both test binaries; it depends only on `camdeck-bridge`
  `proto`. Frame-level checks that need decode live in `tests/` (§8).
- **config owns the keyring** so that exactly one crate touches Credential Manager, and it
  serializes writes ([stack "Secrets"], keyring issue #20). Other crates see only the
  `SecretStore` trait from core.
- Not created: a separate `onvif`, `discovery`, `rtsp`, `ui-widgets`, `logging` or `utils`
  crate. Split one out only when a second consumer appears.

Dependency rules, enforced in CI with `cargo deny` bans and a workspace dep check:

- No crate except `camdeck-app` depends on `eframe`/`egui`/`glow`.
- `unsafe` is allowed only in `camdeck-media`, the `host::job` module of `camdeck-bridge`,
  and the GL upload module plus the single-instance module (mutex and hidden window) in `camdeck-app`. Everywhere
  else, `#![forbid(unsafe_code)]` (or `#[deny(unsafe_code)]` at module level).
- `camdeck-bridge` with `default-features = false` depends on no other workspace crate.
- No `rusqlite`. No TLS stack in any crate except the cloud bridges and `camdeck-mobile`
  (§2.3, ADR-0012, ADR-0043): `cargo deny` allows `rustls` only below those crates and
  `reqwest`, and bans `native-tls`, `openssl` and `aws-lc`. `camdeck-bridge-ezviz` depends on no workspace crate except
  `camdeck-bridge` (`default-features = false`).
- FFmpeg comes from `ffmpeg-sys-next` linked against a prebuilt LGPL shared build
  (`FFMPEG_DIR`), with the `build` feature off and `build-license-gpl` never set
  ([stack "License notes", "Build prerequisites"]).

### 2.1 The `ezviz` bridge and the LAN merge

`camdeck-bridge-ezviz` is a normal `camdeck-bridge/1` bridge. It signs in to an EZVIZ
account, lists the account's cameras and sends PTZ commands through the EZVIZ cloud. Remote
live video and SD-card playback come from the `ezviz-cas.exe` helper over a named pipe
(`live` is `pipe`); a camera that is also on the LAN still takes its live video from the LAN.
It has no snapshots. Its wire details are in `docs/bridge-protocol.md`, Appendix A.

Inside the crate:

| Module | Job |
|---|---|
| `api` | The `CloudApi` trait, `HttpApi` (reqwest with rustls) and `FakeApi` (`--fake`, so conformance runs the real code above it). Endpoint names and parameters follow pyezvizapi (THIRD_PARTY_NOTICES.md). |
| `session` | Login, MFA step, session refresh, region redirect (`apiDomain`), credential updates to the host. |
| `devices` | Cloud device list, mapping to wire devices (`ezviz:<SERIAL>`), change notifications. |
| `ptz` | Continuous move with the safety timer, stop, presets (the real cloud has no preset API, so only `--fake` devices offer them). |
| `alarms` | Per-account alarm cache, vendor-kind classification, poll backoff (poll loop lives in `session`). |
| `controls` | Quick controls (privacy, tracking, alarm light, siren, flip) as `settings.*`. |
| `maintenance` | `device.reboot` and `device.storage`, the actions that do not fit `settings.*`. |
| `stream` | Live and playback sessions, supervision of the `ezviz-cas.exe` helper. |
| `fake_helper` | Stand-in for the helper, used by `--fake` and the tests. |
| `rpc` | The stdio JSON-RPC loop that dispatches protocol methods to the modules above. |

**TLS boundary.** In this crate TLS exists only below `api::http::HttpApi` (policy in §2.3);
nothing above it links a TLS library. Among the other crates only the cloud bridges and
`camdeck-mobile` may. `scripts/check-deps.ps1` and `cargo deny` enforce this (ADR-0012,
ADR-0043).

**Merging a cloud camera with a LAN camera.** The same physical camera can be a LAN tile
(RTSP, ONVIF) and an EZVIZ cloud device. The app matches them by serial number and shows
one tile.

- The LAN probe copies the ONVIF `GetDeviceInformation` `SerialNumber` into
  `DeviceInfo.serial`. Bridge devices copy `WireDevice.serial`. Serials are runtime-only
  and are never written to config.
- Two serials match (`serials_match`, called by `match_cloud_by_serial` and
  `hidden_bridge_cameras`) when, after trimming and ASCII upper-casing, they are equal or
  the longer serial ends with the shorter one and the shorter serial is at least 8
  characters (`MIN_SERIAL_TAIL = 8`; Hikvision-family ONVIF reports
  `model + date + short serial` while the cloud reports only the short serial). The device
  id (`ezviz:<SERIAL>`) is not parsed for this.
- A cloud camera whose serial matches a LAN camera in the grid gets no tile of its own.
  The LAN tile keeps the video. The LAN serial is learnt from the ONVIF probe and kept
  after the tile stops, so a stopped tile still hides its cloud twin. A LAN camera that
  was never probed in this run has no serial yet, so its cloud twin shows until it is.
- **PTZ fallback.** Cloud PTZ is used only when ONVIF PTZ is not available on the LAN tile
  (`capabilities.ptz` is none, or `ptz_probe_failed`) and the matching cloud device has PTZ.
  Then the tile shows the PTZ overlay and sends move and stop commands to the
  cloud device. `continuous_move` is re-sent as for LAN PTZ, and the bridge's safety timer
  covers a lost stop. A move pins its route: the stop goes to the device that got the
  move, even when a probe or `devices.changed` flips the route in between. When ONVIF PTZ works, LAN PTZ wins and the cloud device is not used.
  The tile tooltip says "PTZ qua đám mây EZVIZ" while the fallback is active.
- The state is evaluated again after each LAN probe and on each `devices.changed`
  notification from the bridge.
- The Bridges screen shows exactly one of these for each cloud camera row:
  "Thêm vào lưới" (button), "Đã có trên lưới" (label), or
  "Trùng camera LAN «<tên>»: dùng video LAN, PTZ qua đám mây khi cần" (label, no button).

### 2.2 Packaging

`scripts\package.ps1 [-Profile release|debug] [-NoBuild]` builds `camdeck-app` and
`camdeck-bridge-ezviz` in two separate `cargo build` runs and copies the bridge next to
the app:

```text
<target>\<profile>\camdeck.exe
<target>\<profile>\bridges\ezviz\bridge.toml
<target>\<profile>\bridges\ezviz\camdeck-bridge-ezviz.exe
```

The two runs are deliberate. Cargo unifies features inside one invocation, so a single
`cargo build -p camdeck-app -p camdeck-bridge-ezviz` would compile rustls into
`camdeck.exe`. `cargo tree -p camdeck-app` does not show that, so the rule lives in the
packaging script and in `scripts\check.ps1` (ADR-0012).

### 2.3 TLS policy

TLS is rustls 0.23 with the ring provider, reached through `reqwest` with
`rustls-no-provider` (`tls_backend_rustls()`, using reqwest's default rustls verifier;
`rustls-platform-verifier` is not linked). The bridge installs the ring provider itself at
start-up. `aws-lc`, `native-tls` and `openssl` are banned. Only the cloud bridges may
use any of this on the desktop. See ADR-0012. The phone engine `camdeck-mobile` links the same
stack in-process and installs the ring provider in its constructor (ADR-0043); it is built in its
own cargo run so the desktop crates stay TLS-free.

---

## 3. Capability model

The model follows [imou §6] (live, ptz, snapshot, audio, playback, discovery, events, with
sub-flags probed per device) and [bridge §2.3] (provider capabilities are an upper bound,
and each device reports its own subset). These are the provider seams. In v1 the UI uses
`Live`, `Ptz`, `Snapshot`, `Playback` and, since the notification feature, `Events`
(ADR-0016). `Discovery` is used by `lan` only. `Audio` still has only a capability flag and
no trait (ADR-0011). Listen plays the tile's own stream (ADR-0015). Talk is set app-side:
providers report `talk = false`, and a LAN tile gets `talk = true` only when its ONVIF
backchannel probe finds a PCMU or PCMA `sendonly` track (ADR-0017).

```rust
// camdeck-core — signatures only. All futures are Send. Traits are object-safe via BoxFuture (no async-trait).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// "lan", "bridge:<bridgeId>".
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProviderId(pub Arc<str>);

/// "<providerId>:<vendor-or-local-id>", stable across restarts ([bridge §2.4]).
/// lan devices use a UUID minted at add time: "lan:6f1c…".
/// Bridge devices: "bridge:<bridgeId>:<vendorId>". The wire form is "<bridgeId>:<vendorId>";
/// BridgeProvider adds/strips the "bridge:" prefix and rejects ids whose bridgeId differs.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub Arc<str>);

/// Key into the secret store. Never contains the secret itself ([bridge §2.8]).
/// Forms: "lan/<uuid>" and "bridge/<bridgeId>/<accountId>/<name>".
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CredentialRef(pub Arc<str>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CapabilityKind { Live, Ptz, Snapshot, Audio, Playback, Discovery, Events, Other }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StreamId { Main, Sub, Other(Arc<str>) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec { H264, H265 }   // MJPEG: Error::NotSupported in v1

#[derive(Clone, Debug, Default)]
pub struct Capabilities {
    pub live: Option<LiveCaps>,
    pub ptz: Option<PtzCaps>,
    pub snapshot: Option<SnapshotCaps>,
    pub audio: Option<AudioCaps>,       // v1: reported, not used by the UI
    pub playback: Option<PlaybackCaps>, // v1: always None for `lan`
    pub events: Option<EventCaps>,      // a device with alarms also implements `Events` (ADR-0016)
    pub probed_at: Option<SystemTime>,  // None = not probed yet → UI shows only Live
}
pub struct LiveCaps   { pub streams: Vec<StreamInfo> }
pub struct StreamInfo { pub id: StreamId, pub codec: Option<Codec>, pub width: Option<u32>, pub height: Option<u32> }
pub struct PtzCaps    { pub continuous: bool, pub presets: bool, pub absolute: bool, pub relative: bool }
pub struct SnapshotCaps { pub device_side: bool }   // false: core encodes a decoded frame
pub struct AudioCaps  { pub listen: bool, pub talk: bool }
pub struct PlaybackCaps { pub sd: bool, pub cloud: bool, pub sd_card: Option<bool> } // sd_card: Some(true)/Some(false) known, None unknown (ADR-0049)
pub struct EventCaps  { pub kinds: Vec<EventKind> } // Motion, Person, Vehicle, Sound, Doorbell, Other(String)

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub name: String, pub manufacturer: Option<String>, pub model: Option<String>,
    pub firmware: Option<String>, pub serial: Option<String>, pub online: bool,
}

// ---- Secrets (§6.2) ----

/// Blocking API; async callers wrap it in spawn_blocking.
pub trait SecretStore: Send + Sync {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError>;
    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError>;
    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError>;
}
pub enum SecretError {
    NotFound,
    Unavailable(String), // platform error code/text; never contains secret material
    TooLarge,            // > 2560 bytes (CRED_MAX_CREDENTIAL_BLOB_SIZE)
}
#[cfg(feature = "test-support")]
pub struct InMemorySecretStore { /* Mutex<HashMap<CredentialRef, SecretString>>, fault switch */ }

pub struct RtspAuth { pub username: Option<String>, pub secret: AuthSecret }
pub enum AuthSecret {
    Ref(CredentialRef),       // normal case: resolved through SecretStore at connect
    Ephemeral(SecretString),  // session-only secret; never persisted, never serialized
}

// ---- Live sources ----

/// What a provider hands to the media pipeline. Mirrors the bridge descriptor ([bridge §2.5]).
#[derive(Clone, Debug)]
pub enum SourceDescriptor {
    Rtsp {
        url: RtspUrl,                   // RtspUrl rejects userinfo at construction
        auth: Option<RtspAuth>,         // RTP/TCP interleaved only (ADR-0004); no transport field
        codec_hint: Option<Codec>,
        quirks: QuirkSet,               // data from the preset/quirk table ([bridge §3.3])
        expires_at: Option<SystemTime>, // refresh before this (§4.9)
    },
    // Reserved; v1 media returns Error::NotSupported for these:
    Pipe { name: String },
    Http { kind: HttpKind, url: Url, expires_at: Option<SystemTime> }, // HttpKind::{Mjpeg, Flv}
}

pub trait Provider: Send + Sync {
    fn id(&self) -> &ProviderId;
    /// Upper bound of what any device of this provider can do.
    fn capabilities(&self) -> ProviderCapabilities;
    /// Devices this provider currently knows (from config for `lan`, from devices.list for bridges).
    fn devices(&self) -> BoxFuture<'_, Result<Vec<Arc<dyn Device>>, Error>>;
    /// Add a device the user entered by hand. Bridges return NotSupported (they add via login).
    fn add_device(&self, spec: DeviceSpec) -> BoxFuture<'_, Result<Arc<dyn Device>, Error>>;
    /// Change non-secret fields (name, host, ports, preset, username) in place.
    fn update_device<'a>(&'a self, id: &'a DeviceId, spec: DeviceSpec) -> BoxFuture<'a, Result<(), Error>>;
    fn remove_device<'a>(&'a self, id: &'a DeviceId) -> BoxFuture<'a, Result<(), Error>>;
    fn discovery(&self) -> Option<&dyn Discovery> { None }
    /// Device and health changes. The channel never closes while the provider lives.
    fn subscribe(&self) -> broadcast::Receiver<ProviderEvent>;
}

pub trait Device: Send + Sync {
    fn id(&self) -> &DeviceId;
    fn info(&self) -> DeviceInfo;
    /// Last probed set; cheap, no I/O.
    fn capabilities(&self) -> Capabilities;
    /// Probe the device and store the result ([imou §6 conclusion 2]: probe, do not assume).
    fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>>;
    fn live(&self) -> Option<&dyn LiveStream> { None }
    fn ptz(&self) -> Option<&dyn Ptz> { None }
    fn snapshot(&self) -> Option<&dyn Snapshot> { None }
    fn playback(&self) -> Option<&dyn Playback> { None }
    fn events(&self) -> Option<&dyn Events> { None } // ADR-0016; None for lan until a follow-up adds ONVIF PullPoint
}

pub trait LiveStream: Send + Sync {
    /// Returns where to pull media from. The provider never touches media bytes.
    fn open(&self, stream: StreamId) -> BoxFuture<'_, Result<StreamSession, Error>>;
    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, Result<(), Error>>;
}
pub struct StreamSession { pub id: SessionId, pub source: SourceDescriptor }

/// What a tile session holds instead of a fixed descriptor: it can ask for a fresh source
/// at any time (reconnect, expiresAt refresh, after a bridge restart). The app builds one
/// per tile from (device, StreamId); media never sees Provider or Device.
pub trait SourceOpener: Send + Sync {
    fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>>;
    fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()>; // best effort; errors are logged
}

// ---- Frame hand-off (§4.2) ----

/// Tile-sized BGRA pixels, owned by a pooled buffer that returns to its pool on drop.
/// `crop` is the normalized part of the source these pixels show (`CropRect::FULL` unless
/// the tile is digitally zoomed, ADR-0053); the app maps UVs from it.
pub struct DecodedFrame { pub seq: u64, pub width: u32, pub height: u32, pub stride: u32, pub crop: CropRect, pub data: PooledBuf }
/// Normalized source edges in 1/65535 units; `FULL` is the whole picture.
pub struct CropRect { pub left: u16, pub top: u16, pub right: u16, pub bottom: u16 }
/// Latest-wins single slot; the writer replaces an unshown frame.
pub struct FrameSlot { /* Mutex<Option<DecodedFrame>> */ }
impl FrameSlot { pub fn put(&self, f: DecodedFrame); pub fn take(&self) -> Option<DecodedFrame>; }
/// Injected by the app (wraps egui::Context::request_repaint). Must be cheap and non-blocking.
pub type RepaintFn = Arc<dyn Fn() + Send + Sync>;

// ---- Other capabilities ----

#[derive(Clone, Copy, Debug)]
pub struct PtzVelocity { pub pan: f32, pub tilt: f32, pub zoom: f32 } // each in -1.0..=1.0

pub trait Ptz: Send + Sync {
    /// Continuous move. Callers always follow with `stop`; `timeout` is the device-side safety net.
    fn continuous_move(&self, v: PtzVelocity, timeout: Duration) -> BoxFuture<'_, Result<(), Error>>;
    fn stop(&self) -> BoxFuture<'_, Result<(), Error>>;
    fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>>;          // NotSupported unless caps.presets
    fn goto_preset<'a>(&'a self, id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>>;
}

pub trait Snapshot: Send + Sync {
    /// Device-side snapshot (ONVIF GetSnapshotUri, bridge snapshot.get). Optional:
    /// the default snapshot path is a decoded frame ([imou §6 conclusion 4]).
    fn snapshot(&self, max_width: Option<u32>) -> BoxFuture<'_, Result<Image, Error>>; // Image { mime, bytes }
}

/// A device's alarm history (ADR-0016). New alarms arrive as `ProviderEvent::Alarm`;
/// `list`/`picture` serve the notification centre's history panel and are pull-based.
pub trait Events: Send + Sync {
    fn list(&self, limit: u32, before: Option<SystemTime>) -> BoxFuture<'_, Result<Vec<AlarmEvent>, Error>>;
    fn picture<'a>(&'a self, id: &'a AlarmId) -> BoxFuture<'a, Result<Image, Error>>; // NotSupported if !has_picture
}
pub struct AlarmEvent { pub id: AlarmId, pub device_id: DeviceId, pub kind: EventKind, pub at: SystemTime, pub has_picture: bool }

pub trait Discovery: Send + Sync {
    /// One scan round; results are candidates, not devices, until the user adds them.
    fn scan(&self, timeout: Duration) -> BoxFuture<'_, Result<Vec<DiscoveredDevice>, Error>>;
}
pub struct DiscoveredDevice {
    pub endpoint: Url,               // ONVIF XAddr
    pub manufacturer: Option<String>, pub model: Option<String>, pub name: Option<String>,
    pub serial: Option<String>,      // from GetDeviceInformation; used by the importer match (§6.3)
    pub suggested_preset: Option<PresetKey>, // chosen from Manufacturer ([imou §6] discovery row)
}
```

Rules on these seams:

1. The UI renders a control only if the **device** capability says so ([bridge §2.3]).
   Capabilities that are not probed are treated as absent, except `live`.
2. `SourceDescriptor` never contains a **persistent** secret. `AuthSecret::Ref` is resolved
   by the media pipeline through `SecretStore` at connect time. `AuthSecret::Ephemeral`
   exists for session-only secrets (secret store unavailable, §6.2; bridge `auth.secret`,
   [bridge-protocol §7.1]); it is a `SecretString`, is never written to config or logs, and
   is dropped when the session ends. The secret lives only inside the retina session
   ([bridge §2.8], [bridge §3.2] RTSP row).
3. A provider never decodes, transcodes or proxies media ([bridge §1.3, §2.5]).
4. `BridgeProvider` maps 1:1 onto `camdeck-bridge/1` methods (see `docs/bridge-protocol.md` §9).
   Account and login calls are inherent methods on `BridgeProvider` (not a core trait),
   used by the settings UI through a generic form built from the bridge's `user_input`
   steps; `display_and_wait` steps are reserved and rejected in v1.
5. `lan` strips any userinfo from ONVIF `GetStreamUri` results before building an `RtspUrl`
   (the username, if present, becomes `RtspAuth.username` only when config has none).

---

## 4. Media pipeline

The design follows the v1 path in [stack "Decode and the path to the screen"]:
retina → Annex B access units → FFmpeg (D3D11VA, or CPU as fallback) → tile-sized BGRA
buffer in a core `FrameSlot` → the app uploads it into its own GL texture → `egui::Image`.
`camdeck-media` never sees egui or GL (§2).

### 4.1 Threads

| Thread | Count | Work |
|---|---|---|
| UI (main) | 1 | eframe event loop. On repaint, `take()`s the newest frame from each visible tile's `FrameSlot` and uploads it (`glTexSubImage2D`) into that tile's texture. Never blocks on I/O. |
| tokio runtime | 2 workers (`worker_threads(2)`) | retina sessions, tile session state machines (§4.9), ONVIF HTTP, WS-Discovery, bridge stdio, keyring calls through `spawn_blocking`. |
| Decoder | 1 per open stream | Blocking FFmpeg `send_packet`/`receive_frame`, VideoProcessor scale and readback (hw path) or swscale (CPU path). Plain `std::thread` so a slow decode cannot stall the async workers. |
| Log writer | 1 | `tracing-appender` non-blocking writer. |

The D3D11 device is created **lazily** on the first hardware stream open (not at startup,
§4.7), with multithread protection on (`ID3D10Multithread::SetMultithreadProtected`). All
hw decoders share it through an `AVHWDeviceContext` that CamDeck owns ([stack "Decode"]:
"whose `ID3D11Device` the caller owns"). The device lives in the `DeviceManager` (§4.8).

### 4.2 Frame path and decode-path selection

**Hardware path (default).**

1. **Connect.** The tile session (§4.9) calls `SourceOpener::open()`, gets an
   `SourceDescriptor::Rtsp`, resolves `RtspAuth` (§6.2) and creates a retina session over
   **RTP/TCP interleaved** (never UDP, since retina has no reorder buffer; [stack "RTSP"]),
   with session options from the descriptor's `QuirkSet` (EZVIZ SDP leniency, [ezviz §1.3]).
2. **Demux.** A tokio task reads `retina::codec::VideoFrame`s (Annex B, H.264 or H.265)
   and pushes them into a **bounded** `std::sync::mpsc::sync_channel(32)` to the decoder thread.
3. **Decode.** The decoder thread feeds FFmpeg (`hw_device_ctx` = shared D3D11VA). The
   output is an `ID3D11Texture2D` array slice (NV12, or P010 for 10-bit HEVC).
4. **Convert + scale (GPU).** An `ID3D11VideoProcessor` blits the slice into a BGRA
   staging-capable texture **at tile size** (not source size). Scaling to tile size is what
   keeps 16 tiles affordable.
5. **Readback.** The tile-sized texture is copied to a `D3D11_USAGE_STAGING` texture and
   mapped; rows are copied into a pooled buffer (2 per tile) that becomes a core
   `DecodedFrame`. That is about 2 MB per tile at 960×540, not 14 MB per 2K frame.
6. **Hand-off.** The decoder `put()`s the frame into the tile's `FrameSlot` (latest-wins;
   an unshown frame is dropped and its buffer returns to the pool) and calls the injected
   `RepaintFn`.
7. **Upload and draw (app).** On repaint the app takes the frame, uploads it into the
   tile's GL texture (created once per tile size and registered with
   `egui_glow::Painter::register_native_texture`), and paints `egui::Image`.

**Digital zoom crop (ADR-0053).** `TileHandle::set_crop(crop, sharp)` (forwarded to
`PipelineHandle::set_crop`) makes step 4 scale only `crop` of the source to tile size: the
D3D11 path sets the video processor source rect, the CPU path crops the frame and scales
it with swscale, Lanczos when `sharp` and the decoder keeps up (`SharpGovernor`), else
bilinear. Each `DecodedFrame` carries the crop it shows. The app sends a crop only while
a tile is zoomed above 1.25x, debounced, with Sharper zoom on Auto and local detection
off for that camera; detection must see the full frame, and a cropped frame is never
given to it. Zoomed tiles draw through the `gl_sharp` paint callback (Lanczos2 + CAS).

**CPU path (fallback).** Same steps 1, 2, 6 and 7. Step 3 uses FFmpeg software decode;
steps 4–5 become one `swscale` call from the decoded frame straight into the pooled
tile-sized BGRA buffer. Decode threads per stream are capped at 2. A software-decoded 2K
NV12 frame is about 5.5 MB plus FFmpeg's reference frames, so on the CPU path the main/sub
rule forces `Sub` except at 1×1 and fullscreen (§4.4). The CPU path is what CI runs
(no real GPU), and it is the path for WARP, for GPUs without the needed D3D11VA profile
and after a failed device recovery (§4.8).

**Selection, evaluated per stream open:**

1. `config.toml` `[media] decode = "auto" | "cpu"` (default `auto`), overridden by
   `CAMDECK_DECODE=cpu`. `cpu` → CPU path, no D3D11 device is ever created.
2. Device creation (lazy). If it fails, or the adapter is WARP / a software adapter
   (`DXGI_ADAPTER_FLAG_SOFTWARE` or vendor id `0x1414`) → CPU path for the whole session,
   one INFO line.
3. Decoder profile check: `ID3D11VideoDevice::CheckVideoDecoderFormat` for the codec and
   profile (H.264 High, HEVC Main/Main10) and the stream resolution. Not supported → CPU
   for this stream.
4. Hardware open plus the **first decoded frame** must succeed. Any failure → CPU for this
   stream, with one WARN per (adapter, codec, profile) per run. This also covers driver
   limits such as a cap on concurrent decode sessions.
5. MJPEG and any codec other than H.264/H.265 → `Error::NotSupported` (no path).

The path in use is shown in the tile's debug overlay and logged at INFO on each open.

**GL interop (optional, not in v1 by default).** Sharing the tile texture with GL through
`WGL_NV_DX_interop2` would remove step 5 and the upload. It is only built if spike S1
(§4.6) shows the readback costs more than about 10 % CPU with 2 streams. The reserved core
type is `GpuShared { handle, keyed_mutex_key, device_generation }`; it is not in the v1 code
unless S1 asks for it. wgpu is **not** a fallback: its idle footprint alone (about 142 MB
on DX12, about 90 MB on Vulkan; [stack "UI"]) breaks G1 (ADR-0005).

### 4.3 Back-pressure

- **Network → decoder.** The channel is bounded at 32 access units (a RAM knob, §4.6).
  If it is full, the demux task enters *skip-to-IDR*: it drops access units until the next
  keyframe, then resumes. Dropping non-key frames alone would corrupt the picture, so whole
  GOP tails are dropped.
- **Decoder → UI.** Latest-wins. The `FrameSlot` holds one frame, and a new one overwrites
  an unshown one. The UI never queues frames, so a slow UI costs dropped frames, not memory.
- **Hidden tiles.** A tile hidden for more than 10 s (another page, behind a fullscreen
  tile, or the window minimised) moves to `Paused` and closes its stream (§4.9). It
  reopens on `Visible`. While hidden for less than 10 s it keeps decoding but skips
  steps 4–7. eframe does not call `App::ui` for a minimised or covered window, so the grid
  never marks tiles hidden then; only Eco mode does, from `App::logic` (ADR-0034).
- **Listen is supported, talk is not.** Camera audio plays through the audio path of
  ADR-0015 (`docs/adr/0015-audio-playback.md`); push-to-talk is not shipped. Video
  presentation is still "as decoded" and is not delayed to match audio; audio follows the
  video clock. EZVIZ wallclock quirks ([ezviz §1.3]) therefore do not affect video.

### 4.4 Main/sub switching

Selection rule, evaluated when the tile size changes and stable for 500 ms:

- Tile height in physical pixels ≤ 1.5 × sub height (or ≤ 720 px when sub height is
  unknown) → `Sub`. Otherwise `Main`.
- Layout 1×1 and fullscreen → `Main`. Layouts 3×3 and 4×4 → always `Sub`.
- CPU path: `Sub` everywhere except 1×1 and fullscreen.
- **Make-before-break.** Open the new stream, keep drawing the old texture until the new
  stream has decoded its first frame, then close the old session. The user never sees black.
- A device without a sub stream stays on `Main` and is scaled at step 4.

Sub streams are H.264 on Imou and are the HA default on EZVIZ ([imou §1], [ezviz §1.2]).
This keeps the many-tile layouts on cheap decode.

### 4.5 Reconnect

Reconnect is one part of the tile session state machine (§4.9); there is no separate
reconnect loop.

- Every error from retina or the decoder, `StreamEnded`, and a stall (no frame for 10 s),
  move the tile to `Reconnecting`. The library does not reconnect by itself
  ([stack "RTSP"]: reconnect is the app's job).
- Backoff: 1 s, 2 s, 4 s … capped at 30 s, ±20 % jitter, reset after 60 s of healthy
  playback and on resume from sleep. Each attempt calls `SourceOpener::open()` again, so
  a provider can hand out a fresh URL or a fresh bridge session.
- RTSP 401/403 → `AuthFailed` (no retry until the secret changes or the user presses Retry).
- `Offline` from ONVIF probes does not stop RTSP retries. Media and control fail separately.
- **Image Encryption hint.** After 5 consecutive `AVERROR_INVALIDDATA` decode errors on a
  session that delivers RTP, the tile emits `Hint::ImageEncryption` and keeps retrying with
  backoff. The owner keeps camera encryption **ON** and enters the 6-character verification
  code (`docs/superpowers/specs/2026-11-24-ezviz-account-design.md` §2); encrypted streams
  are decrypted using the verification code rather than disabling encryption on the camera.
- A codec or resolution change inside a session (new SPS) reopens the decoder only; the
  RTSP session stays.

### 4.6 RAM budget and spike S1

**Targets.** External (G1): private working set **< 125 MB** (raised from 80 MB on 2026-11-23, ADR-0005 addenda) with two live 2K streams after
60 s, measured as `PROCESS_MEMORY_COUNTERS_EX2::PrivateWorkingSetSize` (what Task Manager
shows as "Memory"). Internal design target: **60–65 MB**, to leave headroom for driver
variance. Budget per part (hardware path, 2 × 2K, tiles at 960×540):

| Part | MB | Basis |
|---|---|---|
| eframe/glow window, egui state | 31 | ~31 MB TM idle eframe/glow [stack "UI"] |
| Fonts: Segoe UI subset with Vietnamese glyphs + atlas | 4 | Estimate; the default egui fonts lack some Vietnamese glyphs, so one system font is loaded |
| D3D11 device + driver user-mode heaps | 12 | Estimate; vendor-dependent, S1 measures it |
| tokio, reqwest (no TLS in `camdeck.exe`), tracing, config, `keyring-core` / `windows-native-keyring-store` | 2 | Estimate |
| FFmpeg DLL private pages (relocations, data) | 3 | DLL images are 30–40 MB but mostly shared/image pages, not private |
| TLS stack | 0 | None in `camdeck.exe` (HTTPS ONVIF deferred, ADR-0011). The EZVIZ bridge has its own, in its own process (ADR-0012) |
| Database | 0 | No sqlite (ADR-0011) |
| Per stream ×2: decoder CPU-side state 2 + retina and 32-AU queue 2 + two tile BGRA buffers 4 | 16 | 2K H.265 at ≤ 4 Mbps: 32 AUs ≈ 1 MB; decoder surfaces are GPU-resident |
| **Central estimate** | **≈ 68** | above the internal target, under the external one |

Knobs, in order, if S1 measures above 65 MB: one BGRA buffer per tile instead of two
(−4 MB), queue 32 → 8 (−1 MB), FFmpeg `extra_hw_frames` lower, CPU-path thread count.
GPU process memory is recorded too, but it does not count against G1.

**Eco memory (ADR-0034 addendum, 2026-12-05).** Two 2K streams, hardware path, Eco on: working
set 40-52 MB after 60 s (199 MB without the trim), private bytes 285-295 MB, start-up peak
198-223 MB working set. Detection on Auto in Eco uses the CPU engine; the DirectML model alone
holds about 285 MB of working set and 350 MB of commit, so Auto outside Eco measures about
500 MB (533 MB peak). Measure with `cargo test --release -p camdeck-tests --test perf --
--ignored --nocapture perf_memory_matrix` after `cargo build --release -p camdeck-app` (the
test runs the already built `peeper.exe`). The trim lowers the working set only; private bytes
are the committed memory.

**Spike S1 is implementation task 1 and blocks everything after it.** It runs on the
owner's PC (the 2 H8c cameras, or two MediaMTX 2K test streams if the cameras are not
ready), after the owner's GPU characterisation (design spec §11). It builds the thinnest
slice: retina → FFmpeg D3D11VA → VideoProcessor → readback → egui, two tiles. It records
PrivateWorkingSetSize after 60 s, CPU %, GPU memory, the decode path chosen, and the same
numbers for the CPU path. Results go to `docs/spikes/s1-results.md`.

| S1 result (hw path, 2 × 2K, after 60 s) | Decision |
|---|---|
| ≤ 65 MB | GO with the design as written |
| 65–80 MB | GO; apply the knobs above in order and record which ones were needed |
| > 80 MB after all knobs | Stop; owner decision (design spec §12): raise G1, or approve a native D3D11 video surface (swap chain child window) with egui used only for the chrome. Never wgpu |
| Readback CPU > 10 % with 2 streams | Build the optional GL interop (§4.2) and re-measure |

### 4.7 Cold start (< 1 s to first painted window)

- FFmpeg DLLs are **delay-loaded**: `/DELAYLOAD:avcodec-63.dll /DELAYLOAD:avformat-63.dll
  /DELAYLOAD:avutil-61.dll /DELAYLOAD:swscale-10.dll` (FFmpeg n9.0.2; linker flags do not
  accept wildcards) plus `delayimp.lib`. `avformat` only writes local recordings (fMP4 remux,
  ADR 0013); retina still demuxes. `swresample-7.dll` is not imported by CamDeck but
  `avcodec-63.dll` imports it, so all five DLLs ship next to the exe. Before the first FFmpeg
  call the app checks that the DLLs exist next to the exe (`LoadLibraryExW` with
  `LOAD_LIBRARY_SEARCH_APPLICATION_DIR`); if they are missing, tiles show "FFmpeg missing"
  instead of a delay-load exception.
- The D3D11 device is created lazily (§4.1), not before the first paint.
- Startup order: single-instance check (named mutex, then the hidden window, §6.1), read `config.toml` and `layout.toml` (a few
  KB), create the window and GL context, paint the grid skeleton with device names, then
  start the stream opens in the background.
- Keyring reads happen per stream open, not at startup. Bridges spawn after the first paint.
  WS-Discovery runs only when the user opens "Add camera".
- Definition: from process creation to the first `eframe` frame presented; it includes the
  mutex check and GL context creation. Time-to-first-video is logged as a separate metric
  with no v1 target.

### 4.8 GPU device loss

A D3D11 device can be removed by a driver update or crash (TDR), sleep/resume on some
drivers, or a hybrid-GPU switch. Media owns recovery; the GL side is eframe's.

- **Detection.** Any of: `DXGI_ERROR_DEVICE_REMOVED` / `DXGI_ERROR_DEVICE_RESET` from a
  D3D11 call (VideoProcessor, `Map`), FFmpeg hw errors (`AVERROR(EIO)`/`AVERROR_EXTERNAL`
  from a hw decoder) followed by `ID3D11Device::GetDeviceRemovedReason() != S_OK`, a 2 s
  housekeeping check of `GetDeviceRemovedReason` while any hw stream is open, and the
  app's `WM_POWERBROADCAST`/`PBT_APMRESUMEAUTOMATIC` notification (forces one check and
  resets reconnect backoff).
- **Recovery** (`DeviceManager`, one per process, holds the device and a `generation: u64`):
  1. Mark the generation lost; every tile on the hw path gets `GpuLost` (state `DeviceLost`).
  2. Stop the decoder threads of those tiles and free their FFmpeg contexts and textures.
     The retina sessions stay open; the demux task drops AUs until the next IDR.
  3. Recreate the device: 3 tries, 1 s apart; `generation += 1`.
  4. On success, reopen each decoder on the new device, resume at the next IDR (`GpuRestored`).
     On failure, all hw tiles switch to the CPU path (§4.2) and a GPU retry runs every 60 s.
- **GL side.** The app's textures are ordinary GL textures filled by CPU upload, so a D3D
  device loss does not touch them. If the GL context itself is lost (eframe painter error),
  the app logs the error and exits cleanly with a message; no restart logic in v1.
- **Tests.** Unit: `DeviceManager` with a fake device factory (lost → recreate → success;
  3 failures → CPU fallback; 60 s retry with a fake clock). Integration: cargo feature
  `fault-injection` in media; `CAMDECK_FAULT=device_lost_after=<N frames>` makes the device
  wrapper return `DXGI_ERROR_DEVICE_REMOVED`. With MediaMTX streams the test asserts
  `DeviceLost → Live` within 5 s and no leaked D3D objects (debug layer
  `ReportLiveDeviceObjects`). The feature is off in release builds. Manual on the owner's
  PC: `dxcap -forcetdr`, sleep/resume, and switching the GPU in Windows graphics settings
  on hybrid laptops.

### 4.9 Tile session state machine

Every live tile is driven by one state machine in `camdeck-media::session`. It is a pure
transition function `fn next(state, event, now) -> (state, Vec<Action>)`, unit-tested with
a fake clock; a small tokio task executes the actions. It holds an `Arc<dyn SourceOpener>`
(core, §3), never a fixed descriptor, so it can always ask the provider for a fresh source.

| State | Meaning |
|---|---|
| `Opening` | `SourceOpener::open()` in flight, then RTSP connect, waiting for the first frame |
| `Live` | frames arriving |
| `Refreshing` | `expires_at − 30 s` reached: a new session is opened make-before-break (10 s timeout), the old one closed after the new first frame |
| `Reconnecting { attempt, next_at }` | backoff timer running (§4.5) |
| `AuthFailed` | 401/403 or `Error::Auth` / `SecretError::NotFound`; waits for a secret change or Retry |
| `SecretStoreUnavailable` | Credential Manager failed; retries every 60 s or on Retry (§6.2) |
| `ProviderUnavailable` | the bridge is down, the device does not support live video (`Hint::LiveNotSupported`), the source/protocol is unsupported or incompatible (`Hint::ProviderUnavailable`), or FFmpeg DLLs are missing (`Hint::FfmpegMissing`); waits for `ProviderUp` or `UserRetry` |
| `DeviceLost` | GPU device lost; waits for `GpuRestored` (§4.8) |
| `Paused` | hidden > 10 s or minimised; stream closed |
| `Closed` | tile removed or app exit |

Events: `OpenOk`, `OpenErr(Error)`, `FirstFrame`, `MediaError`, `Stall` (10 s without a
frame), `StreamEnded` (RTSP teardown/EOF), `ExpiresSoon`, `ProviderDown`, `ProviderUp`,
`GpuLost`, `GpuRestored`, `Hidden`, `Visible`, `UserRetry`, `Resume` (from sleep; resets
backoff), `Close`, `Tick`.

Hints (`session::Hint`): `ImageEncryption`, `EnterPassword`, `SecretStoreUnavailable`,
`ProviderUnavailable`, `LiveNotSupported`, `FfmpegMissing`.

Key transitions: `OpenErr(Auth)` / RTSP 401/403 → `AuthFailed` (`Hint::EnterPassword`);
`OpenErr(SecretStoreUnavailable)` → `SecretStoreUnavailable` (`Hint::SecretStoreUnavailable`,
60 s retry); `OpenErr(NotSupported)` → `ProviderUnavailable` (`Hint::LiveNotSupported`);
`OpenErr(Incompatible|Protocol)` / `MediaError(Unsupported)` / `ProviderDown` →
`ProviderUnavailable` (`Hint::ProviderUnavailable`); `MediaError(FfmpegMissing)` →
`ProviderUnavailable` (`Hint::FfmpegMissing`); `OpenErr(Offline|Timeout|Media|RateLimited)`
and `MediaError`/`Stall`/`StreamEnded` from `Live` → `Reconnecting`; `ProviderUp` /
`UserRetry` from `ProviderUnavailable` → `Opening`; `ExpiresSoon` → `Refreshing`, and a
failed refresh aborts back to `Live` until the old session ends; `Hidden` for 10 s →
`Paused`, `Visible` → `Opening`.

**Bridge restart.** A tile that is `Live` on a bridge-issued `rtsp` descriptor keeps
playing while its bridge restarts, because the media goes straight to the camera
([bridge §2.9]). The supervisor (§5.3) replays only `initialize` and `account.connect`.
Session ids issued by the old bridge process are stale: the core never sends
`stream.close` for them. A tile calls `open()` again only when its own state machine needs
a new source (drop, stall, expiry, stream end); if the bridge is still down at that moment,
the tile goes to `ProviderUnavailable`.

### 4.10 Tracking story (ADR-0064)

The cross-camera tracking story ships in the default build (one code path, no cargo
feature); it stays inert while `detection.story_tracking` is off. A fresh install turns
`story_tracking` and `story_appearance` on (`camdeck-config/src/fresh_install.rs`); an existing
config keeps its values, and a missing key means off.

- **Tap** (`camdeck-app/src/story/tap.rs`): the detection worker hands every object detection
  of a frame to the tap *before* the class and preset-area filters, so a person is followed
  even on a camera that only alarms on vehicles. Motion regions are skipped. An appearance
  histogram is taken only when `detection.story_appearance` is on (no switch in Settings).
- **Hub** (`story/hub.rs`): one per-camera tracker per `CameraKey` (LAN and cloud twins share
  a key), the zone and transit model, and the `StoryEngine` from `camdeck-sitemap`. It marks a
  camera *slow* under 2 fps and *moved* while it is off its preset. It learns only while
  `detection.story_tracking` is on (switch in Settings); the detection
  poll follows the setting every frame, and turning it off drops trackers, zones, routes,
  appearance and stories at once. Per-track histograms are capped at 64 per camera, kept only
  for live tracks and dropped after 10 minutes or while the camera is paused. The tap keeps
  at most the 64 highest-scoring detections of a frame.
- **Site** (`story/site.rs`): a read-only snapshot for the UI: live stories, cameras with
  their display names and hold, and the learned camera links.
- **UI** (`ui/story_card.rs`, `text.rs`, `graph.rs`): a non-modal "Tracking story" window
  opened from a rail button, never on its own. Cards say where a story stands in words;
  likelihood is ordinal ("likely", "possible"), never a percentage. The graph is a schematic
  circle of cameras, its content repeated as text lines for screen readers.
- **Prediction** (ADR-0078 S2; `story/predict/`, `camdeck-sitemap/src/predict.rs` and
  `transit.rs`, drawn by `ui/sitemap_view/prediction.rs`): a layer on the 2D Map. Inside a view
  it shows a person's path 0.5, 1, 1.5 and 2 s ahead. There is no path for other classes, for a
  motion shorter than 0.2 s, faster than 12 m/s or ending more than 50 m away, when the
  camera's height, tilt or field of view is Low, or when its pose is not `Known`. Between
  cameras it shows at most 3 chips: "Learning k of 20" below 20 transits of the pair, then a
  rounded percent and a whole-second window. `map.prediction` (default on) hides the layer only;
  tracking and learning go on.

Privacy limits: tracks, appearance vectors and stories live in RAM only and are cleared after
10 minutes. They are never written to disk, logged, synced, added to the alarm history or
exposed to MCP (a test checks the MCP sources). Only the learned counts are saved, in
`learned.json`, while `story_tracking` is on. `detection.story_alerts` exists in config
but is off by default, has no effect unless `story_tracking` is on, and nothing raises a
notification yet: an overdue story only changes
colour on its card.

### 4.11 Spatial site map (ADR-0064)

The site map is a ground-plane plan of the cameras: poses, an occupancy grid, camera cones and
blind spots. With no map yet, opening the Map starts a build by itself once a camera is live;
**Re-scan** builds again. A build moves no camera. Two things on the Map do: the panorama scan of
each PTZ camera that is due (`sitemap/auto_scan.rs`, `map.auto_scan`, default on, held back in Eco
mode), and one recall of the home preset after a crash cut a scan short (`sitemap/recovery.rs`).
It ships in the default build.

- **`camdeck-geo`** (pure, no I/O): `homography` and `ransac` (plane maths), `calib` (tilt and roll
  from vertical lines, height from people), `grid` (0.25 m `CELL_M` occupancy grid, per-cell camera
  bitmask, blind spots) and `solve` (pairwise placement). `Estimate { value, cov, source }` carries
  every uncertain number; the UI maps it to Low, Fair or Good, and shows "100%" only for the
  owner's own answer. `synth`
  (synthetic yards, behind feature `synth`) is used by tests and `map_eval` only.
- **`camdeck-pano`** (ADR-0046): the panorama scan, without the scan controller. Default features
  are light (`serde` only): `manifest` (`scan.json` v1, version checked before anything else),
  `geom` (rotations, the pinhole frame model, the equirectangular grid for click-to-point and the
  `thumb_shift` estimator) and `protocol` (the helper's versioned JSON lines). Feature `stitch`
  adds the stitcher and the `peeper-stitch` helper binary, which reuses `camdeck-geo`'s RANSAC
  and homography; feature `synth` adds a synthetic scene, a view renderer and `FakePtzCamera`.
  `camdeck-app` may depend on it only with `default-features = false`; `scripts/check-deps.ps1`
  checks that no image code reaches the app.
- **Synthetic 2.5D truth** (`camdeck-geo::synth::yard3d`, behind feature `synth`): deterministic
  seeded sites expose ground samples, structure and occluder footprints/heights, camera pose and
  mount truth, person/moving-object tracks, ground-mask projections, and panorama corner bearings.
  Panorama yaw is clockwise from site +Y and normalized to `[0, 360)`; relative yaw uses the same
  convention from the camera home heading. Mount truth is deliberately duplicated in `camdeck-geo`
  to keep the geometry crate independent of `camdeck-sitemap`:

  | `camdeck_geo::CameraMountTruth` | `camdeck_sitemap::Mount` |
  |---|---|
  | `Indoor` | `Indoor` |
  | `Outdoor` | `Outdoor` |
  | `OnWall { structure, side }` | `OnWall { structure, side }` |
  | `Unknown` | `Unknown` |

  `TruthSide::{Left, Right}` maps directly to `Side::{Left, Right}`. `yard3d(seed)` supplements
  and does not change the legacy `yard(seed)` fixture.
- **`camdeck-sitemap`** (pure, shared with 4.10): `pose` and `pose_watch` hold `PoseState`
  (`Known`, `Settling`, `Unknown`) and react to PTZ moves. `build` is the Build-map state machine
  (`Idle`, `Capturing`, `Analysing`, `Draft`, `Ready`, `Failed`). It returns
  `BuildEffect`s (`GrabStills`, `Analyse`, `Solve`, `Save`, `DeleteStills`); none of them
  can move a camera. It asks the owner nothing. `model` has `SiteFile`
  (`site.json`) and `LearnedFile` (zones, transit histograms, height sums); both are versioned,
  keep unknown fields, and a newer version opens read-only. The grid size is checked on open. `SiteFile::rebuilt` carries owner
  edits and blind-spot names over a new build.
- **Spatial section** (`model/spatial`, ADR-0073, P0.1): `SiteFile.spatial` is an optional
  `Spatial` with buildings (closed footprint) and standalone walls (open polyline) as
  `Structure`s, sparse `GroundSample`s, a `MountEstimate` per camera from the build and owner
  `mount_facts` (`Indoor`, `Outdoor`, `OnWall { structure, side }`, `Unknown`). Every value is
  marked `detected` or `owner` and has a confidence or uncertainty. A 2D map writes no `spatial`
  key, so the format version stays 1; an older build keeps the section as an unknown field. An
  owner structure with `replaces` hides the detection it corrects without deleting it; a mount
  fact wins over the camera's estimate only. `rebuilt` keeps every owner value, lets the fresh
  build's detections win (one found again within 2 m keeps its key) and keeps an old detection
  that was not found again unless a camera it came from left the map, moved more than 0.5 m or
  turned more than 10 degrees. `geometry` holds the plane helpers; `SiteFile::placement` and
  `outside_cameras` say which cameras are outdoors (fact, else estimate, else position against
  the footprints; unknown within an outline's uncertainty or without buildings). An owner camera
  height stays an `OwnerEdit::CameraHeight`.
- **3D first build** (ADR-0073, P0.4/P0.5): `peeper-stitch build3d` (feature `stitch`,
  `camdeck_pano::build3d`) runs one build per process in its own JSON-lines protocol
  (`protocol::build3d`, `v` 1): one request, progress lines (`stage`, `fraction`, `eta_s`) at most
  twice a second, one result. A `Pipeline` of `Stage`s runs on at most 4 threads; each finished
  stage writes an atomic checkpoint keyed by its input, the resolution and the stage version, so a stopped build keeps only finished
  stages and a rerun skips them; `result.json` is written only after the last stage. Until the
  estimator exists the pipeline is one pass-through stage. In the app, `build3d::gate` turns a
  measured `Machine` (`probe`) into `Ready(Profile)`, `Refused` or `Deferred` (named constants:
  4 CPUs, 8 GB, 3 GB free disk; 4-7 CPUs get 2 threads and half resolution; battery waits), and
  `Build3dState` holds the outcome; the Map screen does not show it, and the check runs only with
  the `preview` feature. `runner` launches the helper through
  `spawn_helper` with a 2048 MB cap and a 60-minute limit, checks the protocol version, reports
  the Job's peak memory (on failure too) and has `install` replace `site.json` atomically only with a complete
  result and only if the 2D file did not change meanwhile; any failure leaves it untouched.
- **App wiring** (`camdeck-app/src/sitemap/`): `Msg::Sitemap(SitemapMsg)` and
  `Effect::Sitemap(SitemapEffect)` follow the usual reducer path. `sitemap::observe` reads the
  effects that move a camera (`Effect::Ptz`, `Effect::ScheduledGotoPreset`, `Effect::Scan`,
  `SitemapEffect::SendHome`) before they run and calls
  `pose_watch::on_ptz` for every view of that camera. It only reads; it produces no effect.
- **Composition** (`composition/sitemap/`): the traits `StillSource`, `Evidence`, `SiteStore` and
  `StillStore` isolate the camera, the detector and the disk, so tests use fakes. `FsSiteStore`
  writes `<DataDir>/sitemap/site.json` through `camdeck_config::atomic::write_atomic` and refuses
  empty bytes. Saves carry an ordered ticket, so an older save never overwrites a newer one. A
  file that cannot be read locks the map read-only instead of being treated as missing. `FsStillStore` keeps stills under `<DataDir>/sitemap/stills` and clears them when
  the build ends, fails or is cancelled. Night and infrared stills are skipped.
- **UI** (`ui/map/` and `ui/sitemap_view`): the one Map screen (ADR-0070, ADR-0078; one
  canvas: build progress before the first map, the site canvas with areas as zones after it),
  camera and blind-spot markers, the inside/outside popover, the prediction layer, and side cards
  with the camera's facts, the tray and the live stories. **Confirm** and **Change** for field of
  view and reach are saved as `OwnerEdit::CameraHfov` and `CameraReach`, which `rebuilt` keeps;
  edits are refused during a scan or a 2D build. A camera whose pose is not
  `Known` is drawn greyed with the `StoryMoved` text.
- **Dev tool**: `map_eval` (`camdeck-app/src/bin/map_eval/`, feature `dev-eval`, not shipped) runs
  the real tracker, story engine, `solve_poses`, `calib` and `grid` on synthetic yards and prints
  the error against the truth. `--clips` is not implemented yet.

Privacy limits: `site.json` has poses, the grid, blind-spot names and, with the spatial
section, outlines of buildings and walls, ground heights and camera mounts (geometry only, no
pictures). `learned.json` holds
aggregates only. Neither has tracks, appearance data or per-crossing times.

Known gaps in this version:

- `pose_watch::on_settled` and `sync_story` have no caller in the app. The heading of a moved
  camera is found again by other means: its position report, its return home after a scan
  (`sitemap/facing/after_scan.rs`, which uses `ready_to_match`), or a live picture matched to its
  last scan (`sitemap/live_heading.rs`). The stored `PoseState` itself does not go back to `Known`
  before a rebuild or a restart, and the prediction layer reads that state, so a camera that
  moved has no path until then. The story hub pauses a camera that is off its preset by itself.
- Production `Evidence` is `ImageEvidence` (`composition/sitemap/`): `lines.rs` finds near-vertical
  segments for `calib::tilt_roll_from_lines`, and `people.rs` runs the shipped `yolox_nano` model
  (`detect::model`, CPU) on each still for foot and head points that feed
  `calib::height_from_people`. A still with exactly one person also keeps a `Sighting`.
  Without the model file the finders return nothing and Analyse uses defaults (height 3 m, tilt
  30 degrees, field of view 90 degrees). `sitemap/pairs.rs` matches sightings by still number
  across cameras (all cameras grab still `n` at the same time), projects the feet to the ground and
  emits `PairEvidence::SharedPoints` when there are at least 3 pairs spread over at least 1 m. A
  pair is kept only if a 2-camera `solve_poses` gives a shared-feature placement with at least half
  of the points within 1 m (the same gate `map_eval` uses). `sitemap/layout.rs` feeds the result to
  `camdeck_geo::solve::solve_fixed`. A camera with no evidence chain back to camera 0 keeps the
  fallback: a row beside camera 0, 6 m apart. The Map lists it in the tray instead of drawing it.
  Transit evidence is not available at build time because it needs `pose_watch::sync_story`. The
  overall scale stays Low.
- The build reads and writes `site.json` only. `learned/` saves `LearnedFile` while
  `story_tracking` is on. The state of each camera's last scan is in `sitemap/scans.json`.

---

## 5. Bridge host

Normative wire format: `docs/bridge-protocol.md`. This section covers the core side
([bridge §2.2, §2.9]). It lives in `camdeck-bridge::host`.

### 5.1 Finding and spawning

- Bridges are found at `<camdeck.exe dir>\bridges\<id>\bridge.toml` (manifest, [bridge §2.2]).
  A bridge runs only if `config.toml` has `[bridges.<id>] enabled = true`. Release packages
  ship one bridge, `ezviz` (`bridges\ezviz\bridge.toml` and `camdeck-bridge-ezviz.exe`,
  laid out by `scripts\package.ps1`); the fake one exists for tests and dev builds only.
- Spawn uses `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_JOB_LIST`, so the child is inside
  its Job Object from its first instruction (no spawn/assign race). Flags are
  `CREATE_NO_WINDOW` and `CREATE_UNICODE_ENVIRONMENT`. The command line is `<exec> --stdio`.
  The working dir is `<DataDir>\bridges\<id>\` (the bridge `dataDir`, which
  holds no secrets). The environment is minimal: no inherited `CAMDECK_*` variables.
- One Job Object per bridge, with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`,
  `JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION` (no WER dialog),
  `JOB_OBJECT_LIMIT_PROCESS_MEMORY` (default 256 MB; a manifest may ask for less) and
  `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` = 8.
  If `camdeck.exe` dies, Windows closes the job handle and every bridge process dies with it.
- stdin/stdout are anonymous pipes for framed JSON-RPC. stderr is read line by line, passed
  through the redactor (§7) and written to `logs\bridge-<id>.log`, with three caps: lines
  are cut at 8 KiB, the rate is limited to 64 KiB/s (excess is dropped and one
  `[… N bytes dropped]` marker line is written), and the file is capped at 10 MB per day. The file holds one UTC day: the first write of a
  day renames a file from an earlier day (or one over 10 MB) to `bridge-<id>.log.1`,
  replacing any older one, and starts a fresh file, so at most one old file is kept.
- The spawner is an internal `trait Spawner` so supervisor tests can run the fake bridge
  with fault flags (`--crash-after N`, `--hang`, `--stdout-garbage`, `--leak-secret`,
  `--slow-ping`) passed as extra arguments.

### 5.2 Isolation guarantees (a crashing bridge never crashes the app)

- No shared memory, no DLL loading, no callback into bridge code. Only bytes on pipes.
- The reader task enforces limits: frames ≤ 4 MiB (an inline snapshot is ≤ 2 MB of base64,
  [bridge §2.6]), a valid UTF-8 JSON object, and no more than 64 outstanding requests per
  bridge. A violation counts as a crash (kill job → `CRASHED`). It is never a panic in the core.
- Writes to the bridge's stdin have a 5 s timeout; a bridge that stops reading is killed
  (→ `CRASHED`), so a full pipe can never block a core task.
- Each request has a timeout: 10 s for `initialize` and by default, 15 s for
  `stream.open`, 60 s for `login.*`. A timeout fails only that call (`Error::Timeout`),
  except `initialize`, whose timeout is treated as a crash (kill → `CRASHED`).
- All bridge-host code runs in tokio tasks under `catch_unwind` boundaries, and their
  failures are surfaced as `ProviderEvent::Health`. The UI shows the bridge state, and
  its devices show "bridge unavailable".
- `rtsp` descriptors point at the camera, so live tiles keep playing while their bridge
  restarts ([bridge §2.9], §4.9).

### 5.3 Supervisor state machine

```
STARTING ──initialize ok──▶ RUNNING
STARTING ──-32001──────────▶ INCOMPATIBLE   (no restart; shown in settings)
STARTING ──initialize timeout 10 s / exit──▶ CRASHED
RUNNING  ──exit / 3 missed $/ping / protocol violation / stdin write timeout──▶ CRASHED
CRASHED  ──▶ BACKOFF(delay) ──timer──▶ STARTING
any      ──5 crashes in 10 min──▶ DISABLED (until the user presses Retry; shows log path)
RUNNING  ──user disables / app exit──▶ shutdown → exit, kill job after 3 s
```

- **Liveness.** `$/ping` every 10 s with a 10 s reply timeout. Any inbound message
  (response, notification or ping reply) resets the miss counter. While a `login.*` request
  is outstanding (up to its 60 s timeout), misses are not counted, so a bridge blocked on a
  slow vendor login is not killed. The protocol requires bridges to answer `$/ping`
  concurrently with other requests ([bridge-protocol §9]).
- Backoff: 1 s, 2 s, 4 s … capped at 5 min, ±20 % jitter ([bridge §2.9]).
- **Login connect & restart replay:** `BridgeProvider` calls `account.connect` immediately
  after a login reaches `Complete` (once credentials are stored and account metadata is
  saved), so the bridge fetches devices right away without waiting for a restart. On every
  bridge (re)start, the supervisor replays `initialize` → `initialized` → `account.connect`
  for each account with stored credentials. Streams are not replayed (§4.9).
- Accounts in `BAD_CREDENTIALS` or with `blockAutoReconnect` are not replayed; the UI asks
  the user to log in again.
- Clock, randomness and the process launcher are injected (`trait Clock`, `trait Spawner`
  internal to the crate), so backoff, liveness and the breaker are unit-tested without
  real time.

---

## 6. Config and secret store

### 6.1 Files

| Path | Content | Writer |
|---|---|---|
| `<DataDir>\config.toml` | `version`, cameras (id, name, provider, host, ports, username, preset, stream overrides, quirk overrides), camera areas (`[[areas]]`, ADR-0060), bridge enable flags and account metadata (account id, display name, `credentialRef` names; no secrets), `[media]`, snapshot settings, log level | `camdeck-config`, atomic (exclusive `<file>.<16 random hex>.tmp` + `sync_all` + `std::fs::rename`, i.e. `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`) |
| `<DataDir>\layout.toml` | `version`, grid size (1/4/9/16), page → tile → device id, fullscreen tile | same |
| `<DataDir>\import-done.toml` | Marker plus a summary of the one-time Studio import | importer |
| `<DataDir>\logs\` | `camdeck.YYYY-MM-DD.log`, `bridge-<id>.log` (+ `.log.1`, the previous day) | tracing |
| `<DataDir>\bridges\<id>\` | Bridge `dataDir` (non-secret cache) | bridge |

All runtime data stays under `<DataDir>`. It is resolved once at start-up: the `CAMDECK_HOME`
env var if set (also used by tests), otherwise `<install dir>\data` (portable layout). The
default install dir is `E:\Applications\CamDeck`, so data lives in `E:\Applications\CamDeck\data`.
Owner decision 2026-11-22: nothing CamDeck writes may go on C: (low storage). CamDeck never
writes to `%APPDATA%` or `%LOCALAPPDATA%`; only the secrets live in Windows Credential
Manager, which the OS manages. If `<DataDir>` is not writable, CamDeck shows an error naming
the path and exits; it never falls back to C:. Reasons for TOML: ADR-0008.

- **Single instance.** The app creates the named mutex `Local\CamDeck-<hash16>`, where
  `<hash16>` is the first 16 hex of sha256(canonical `CAMDECK_HOME`). The primary also creates
  a hidden **top-level** window of class `CamDeck-<hash16>` on its own thread (not an
  `HWND_MESSAGE` window: `FindWindowW` cannot find those and they miss broadcasts). If the
  mutex already exists, the second process finds that window with `FindWindowW`, posts
  `WM_APP + 1` and exits; the primary then restores and focuses its own eframe window. The
  same hidden window receives `WM_POWERBROADCAST` (`PBT_APMRESUMEAUTOMATIC`) for resume
  handling. Different `CAMDECK_HOME`s may run side by side.
- **Versioning and migration.** Each file has `version`. Load reads `version` first and runs
  the migration chain `migrate_v1_to_v2`, … up to the current version (a match on the number;
  v1 has none). A file whose version is newer than the app is opened read-only with a banner.
- **Corrupt file.** If parsing fails, the file is renamed to `config.toml.bak-<timestamp>`
  (keeping the last 3), defaults are loaded, and a banner tells the user where the backup is.
- **Edit in place.** `Provider::update_device` changes non-secret fields of a camera without
  removing it; the device id, layout position and secret stay. Changing the secret is a
  separate "Change password" action that calls `SecretStore::set`.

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
# password: Credential Manager, credentialRef "lan/6f1c2a7e-…"

[media]
decode = "auto"                  # "auto" | "cpu" (§4.2)

[snapshots]
dir = 'E:\Applications\CamDeck\data\snapshots'   # default <DataDir>\snapshots; importer may seed from Studio PhotoPath (C: is allowed, with a warning)

[recordings]
dir = 'E:\Videos\CamDeck'   # optional; unset = the snapshot folder (C: is allowed, with a warning)
```

Presets are compiled-in data (`camdeck-lan/presets.toml`, `include_str!`), never code
([bridge §1.3] "data-driven URL templates"):

| Preset | Main | Sub | Notes / source |
|---|---|---|---|
| `ezviz-h8c` | `/Streaming/Channels/101` | `/Streaming/Channels/102` | User `admin`, secret = 6-char verification code. Camera encryption stays **ON** (the owner enters the verification code; RTSP must be enabled in the EZVIZ app). Quirks: lenient SDP. ONVIF port 80, firmware ≥ V5.3.8 ([ezviz §0, §1.1–1.3]) |
| `dahua-imou` | `/cam/realmonitor?channel=1&subtype=0` | `…&subtype=1` | User `admin`, secret = safety code. Main is often H.265, sub H.264 ([imou §1]) |
| `generic` | user-entered path | user-entered path | — |

ONVIF `GetStreamUri` (Media2 when advertised) wins over the template whenever ONVIF answers
([ezviz §1.2], [bridge §3.1] O2); userinfo in the returned URI is stripped (§3 rule 5). The
template is the fallback when ONVIF is off. ONVIF over HTTPS is not supported in v1
(ADR-0011); `https` XAddrs are reported as `NotSupported` with a hint to use HTTP.

**Snapshots.** The default snapshot is the **full-resolution** decoded frame of the stream
the tile is playing (not the tile-sized buffer): the decoder keeps the last decoded frame
reference and, on request, converts it with swscale and encodes JPEG quality 90 with
FFmpeg `mjpeg`. File name `<camera name, sanitised>_YYYYMMDD_HHMMSS.jpg`; default folder
`<DataDir>\snapshots` (the default is never on C:; a folder the user picks on C: is allowed, and Settings warns about it). If a device-side snapshot is probed (`device_side`) and
fails, the frame snapshot is used and one WARN is logged.

### 6.2 Secret store

- The **trait** `SecretStore`, `SecretError`, `RtspAuth` and `AuthSecret` are in
  `camdeck-core` (§3), so media, lan and the bridge host can resolve secrets without
  depending on config. `InMemorySecretStore` (core, feature `test-support`) is the test
  double; it has a switch that makes every call return `Unavailable`.
- `KeyringSecretStore` (in `camdeck-config`) wraps `keyring-core` 1.x with
  `windows-native-keyring-store`. Target name is
  `camdeck/<credentialRef>`: `camdeck/lan/<uuid>` for LAN cameras,
  `camdeck/bridge/<bridgeId>/<accountId>/<name>` for bridge credentials, with **one entry
  per credential key** ([stack "Secrets"]). The app wires it in at the composition root.
- All writes go through one `std::sync::Mutex` (keyring issue #20). Calls are blocking;
  async callers use `spawn_blocking`. Reads happen per connect. Secrets are held in memory
  only as `SecretString` (zeroized on drop) while a session needs them.
- **Size.** A secret larger than 2560 bytes (`CRED_MAX_CREDENTIAL_BLOB_SIZE`) →
  `SecretError::TooLarge`, shown as a clear error; nothing is truncated.
- **Credential Manager unavailable** (`SecretError::Unavailable`: roaming-profile issues,
  policy, a broken vault):
  - Reading for a stream → tile state `SecretStoreUnavailable` (§4.9); retry every 60 s and
    on Retry; one WARN per run with the platform error code (never secret material). The tile
    offers "Enter password for this session": the value becomes `AuthSecret::Ephemeral`,
    lives only in memory and is gone at exit.
  - Saving while adding a camera → the camera is saved without a secret and marked
    "needs password"; the user can retry saving later.
  - `NotFound` → `AuthFailed` ("enter password").
- Secrets never appear in config files, URLs, logs, crash dumps or bridge `dataDir`
  ([AGENTS.md], [bridge §2.8]). `RtspUrl` rejects userinfo. The retina session gets the
  username and secret as a separate `Credentials` value.

### 6.3 One-time EZVIZ Studio importer

Read-only. It runs once, offered on first start if an EZVIZ Studio profile is found, and
the result is recorded in `import-done.toml`. It never writes to the Studio folders and
never starts Studio (AGENTS.md). It reads only INI and XML; the LocalDB sqlite file is not
read (its location is unknown, [studio "Open items"], and it would add `rusqlite`;
ADR-0011). What it reads ([studio §4]):

| Source | Imported | Never imported |
|---|---|---|
| `config/AppConfig.ini` `[Path]` | `PhotoPath` → snapshot dir default | everything else |
| `UserConfig.xml` `/UserData/Device` | `Name`, serial (as a match key only) | `Key`, `PermanentKey` |
| `config/PlayScene_<user>.ini` | `LayoutCount`, window → device mapping | — |
| `config/DevInfoConfig.ini` `[DevInfo]` | device list (keys only) | — |
| `LocalConfig.xml`, `LoginTrace.xml`, `CrashReportConfig.ini`, `NpfOccupy.xml` | — | **whole file** (secrets / account names) |

- **IP addresses.** Studio's INI/XML hold no IPs. After import, the importer runs one
  WS-Discovery scan and matches each imported serial against the ONVIF
  `GetDeviceInformation` `SerialNumber` of discovered devices (unauthenticated where the
  device allows it, otherwise after the user enters the verification code). Unmatched
  cameras keep their name and layout slot and ask for the IP.
- Imported cameras use the `ezviz-h8c` preset with no secret. The UI marks them "needs
  verification code".
- The parsers are pure functions over byte slices. They are unit-tested with synthetic
  fixtures containing fake names, serials and keys, and the tests assert that no key value
  reaches the output.

### 6.4 Record sync (cameras and preferences)

Signed-in PCs sync cameras and a set of preferences, end to end encrypted (ADR-0051, ADR-0063).
Passwords and bridge sign-in fields leave the device only sealed, as `secret` records behind
`sync_passwords` (ADR-0081, ADR-0083); vendor tokens never do, and `needs_secret` stays per PC.

- **Engine.** `src/camdeck-sync/src/records/` is pure: hybrid logical clock, envelope, merge,
  state, batching and backoff. It does no I/O.
- **Transport.** `RecordTransport` in `src/camdeck-app/src/cloud/records.rs` talks to the service.
- **App side.** `src/camdeck-app/src/record_sync/` holds the mapper (the allowlist, and the
  `SYNC_CAMERA_ADDRESSES` flag), the round, the runner, `apply`, `schedule` and `state_file`.
  Effects are wired in `src/camdeck-app/src/composition/records.rs`.
- **A round has two phases.** The runner checks the session, then pulls and merges off the UI
  thread. The UI thread then applies the pulled changes through the normal app messages (add, edit
  and remove camera, set theme and so on), so tiles, layout and the saved config react as they do
  to a local edit, and the config is saved once per round. Last, the runner pushes the result.
- **Pacing.** A round runs every 5 minutes and 10 seconds after a local edit to a synced field.
  Offline, it backs off from 30 s to 15 min with jitter. Other errors stop automatic rounds until
  the user acts. The app timer ticks every 5 s, and only while a round is planned.
- **Conflicts.** Last writer wins per record by clock. Replayed or rolled-back rows are ignored.
  A remote clock more than 24 h ahead is refused. Only counts are logged, never payloads.

---

## 7. Error model and logging

### 7.1 Errors

- Library crates use `thiserror`. `camdeck-app` uses `anyhow` only at the composition root.
- `camdeck_core::Error` is the cross-seam error. Variants that cross the bridge map 1:1 to
  bridge codes ([bridge §2.7]):

| `Error` variant | Bridge code | Retry policy (core) | UI |
|---|---|---|---|
| `NotSupported { capability }` | −32010, and −32601 (method not found) | never | hide control |
| `Auth { user_action }` | −32020 | never; ask user | "Nhập lại mật khẩu / mã xác minh" |
| `Offline { device }` | −32030 | backoff | tile "Offline" |
| `Timeout` | −32031 | yes | transient toast |
| `RateLimited { retry_after }` | −32040 | after `retry_after` | — |
| `Vendor { code, message }` | −32050 | per call site | message shown |
| `Incompatible { supported }` | −32001 | never | bridge "incompatible" |
| `Protocol(String)` | −32700/−32600/−32602 | bridge: crash path | — |
| `SecretStoreUnavailable(String)` | none (core only) | every 60 s | tile "Không truy cập được kho mật khẩu" |
| `Media(MediaError)` / `Io` / `Internal` | −32099 | yes (backoff) | tile "Reconnecting" |

- −32601 maps to `NotSupported` everywhere (a bridge that does not implement a method
  simply lacks that capability); it is never a protocol violation.
- Each call site decides its own retry from the error variant, as in the table. UI strings are
  Vietnamese and live in the app. Errors and bridges carry English messages only
  ([bridge §2.7]).
- `Display` for every error is secret-free by construction, because errors carry
  `DeviceId`/`CredentialRef`, never URLs with credentials or secret values.

### 7.2 Logging

- `tracing` + `tracing-subscriber` (`EnvFilter`, default `info`, override with `CAMDECK_LOG`
  or `config.toml` `log_level`) + `tracing-appender` daily rolling, `max_log_files = 7`,
  in `<DataDir>\logs`. This is a deliberate contrast to Studio's TRACE-by-default
  37 MB log folder ([studio §3]).
- Redaction, in three layers:
  1. **Types.** `SecretString` `Debug`/`Display` print `[REDACTED]`. `RtspUrl`/`Url` are
     logged through `Redacted<&Url>`, which drops userinfo and the values of query keys
     matching `pass|pwd|token|key|secret|code`.
  2. **Bridge stderr and protocol traces.** Every `{"secret": …}` value is masked
     ([bridge §2.8]). Exact values of secrets the core has handed to that bridge are replaced
     before writing.
  3. **Test.** A sentinel fake secret is pushed through every path (config, connect, bridge
     login, failing RTSP auth, ephemeral session secret). The test then asserts the sentinel
     occurs in no log file, no config file and no `dataDir` (mirrors conformance check 8).
- Per-frame events are `trace!` only. Steady-state INFO output is about one line per
  connect, reconnect or state change.

---

## 8. Testing strategy

Runner: `cargo nextest run --workspace` (process per test, which matters once FFmpeg global
init is in the suite; [stack "Testing"]). Gate: `cargo deny check` (licenses, bans,
advisories) and `cargo audit` in CI. Tests use fake credentials only (AGENTS.md).
`scripts/check.ps1` also runs `typos` (spelling) and `cargo machete` (unused dependencies),
and clippy with `[workspace.lints.clippy]`: no `unwrap`/`expect` outside tests (a true
invariant takes a local `#[allow(.., reason = "..")]`), no `dbg!`, no `todo!`, and a
`// SAFETY:` comment on every `unsafe` block.

| Layer | Where | What | External needs |
|---|---|---|---|
| Unit | inline `#[cfg(test)]` in each crate | capability mapping, SOAP request builders and response parsers (recorded fixtures with credentials stripped, [bridge §3.3]), WS-Security PasswordDigest with clock offset, URL presets, `RtspUrl` rejects userinfo, GetStreamUri userinfo stripping, backoff and circuit breaker with a fake clock, sub/main selection rule, `FrameSlot` latest-wins, skip-to-IDR, **tile session transitions** (§4.9, every event in every state), **decode-path selection** (§4.2) with fake capability answers, **`DeviceManager`** with a fake factory (§4.8), `SecretStore` failure mapping with `InMemorySecretStore` (NotFound, Unavailable, TooLarge), config round-trip, migration and corrupt-file backup, importer parsers on synthetic files, redaction, framing codec (split reads, oversized frames), JSON Schema staleness (generated schema equals the committed file) | none |
| RTSP integration | `tests/media_*.rs` | MediaMTX + FFmpeg test pattern at 2560×1440, H.264 and HEVC variants ([stack "Testing"] command line), run on the **CPU path** in CI (`CAMDECK_DECODE=cpu`) and on both paths locally. Checks: first frame < 5 s; codec detected; reconnect after the publisher is killed and restarted; skip-to-IDR under an artificially slow decoder; main→sub make-before-break; `expires_at` refresh with a short-lived fake source | `mediamtx.exe`, `ffmpeg.exe` from `tools/` or `CAMDECK_TOOLS`; **skipped with a message if missing** |
| Device loss | `tests/device_loss.rs`, feature `fault-injection`, real GPU only (skipped on WARP) | `CAMDECK_FAULT=device_lost_after=N`: `DeviceLost → Live` within 5 s, no leaked D3D objects | MediaMTX, a real GPU |
| ONVIF integration | `tests/onvif_*.rs` | `wiremock` fakes: unauthenticated `GetSystemDateAndTime`, UsernameToken then 401 → digest fallback, `GetProfiles`/`GetStreamUri` (Media1 and Media2), `GetDeviceInformation`, `ContinuousMove`/`Stop` (per-device queue: a Stop supersedes queued moves), `GetPresets`/`GotoPreset`, SOAP faults → `NotSupported`, slow device → timeout without blocking other cameras | none |
| Discovery | `tests/discovery.rs` | Fake WS-Discovery responder on loopback unicast (multicast is not reliable on CI): ProbeMatches parsing, duplicate suppression by XAddr, Manufacturer → preset suggestion. Production sends the Probe on every up, non-loopback IPv4 interface | none |
| Bridge conformance | CI job | `camdeck-bridge-conformance --bridge camdeck-bridge-fake.exe --fixture tests/fixtures/fake-account.json`, all 17 checks of [bridge-protocol §13]. Check 6 validates the descriptor only; opening it and receiving a frame is `tests/bridge_media.rs` against MediaMTX (skipped if absent) | MediaMTX (optional) |
| Supervisor | `tests/bridge_host.rs` | Fake bridge fault switches through `Spawner` args: crash after N messages → restart with backoff; 5 crashes → `DISABLED`; hang → ping timeout → kill; `--slow-ping` during `login.*` → not killed; initialize timeout → `CRASHED`; stdin not read → write timeout → kill; stdout garbage → crash path; oversized frame; stderr flood → rate cap and marker; `--leak-secret` → redacted in log; the core process survives all of them; Job Object kills the child when the host handle drops; live tile keeps playing across a bridge restart | none (MediaMTX for the last case) |
| UI smoke | `tests/ui_smoke.rs` | eframe headless is not reliable on CI GPUs, so the app state model (`AppState` reducer: add camera, edit camera, layout change, tile state display) is tested without a window | none |
| Perf | `tests/perf.rs`, `#[ignore]`; manual on owner-class hardware | Launches `camdeck.exe --perf-report <file>` with `CAMDECK_HOME` pointing at a temp config of 2 MediaMTX 2K streams. Reads process-creation → first-present time from the report and `PrivateWorkingSetSize` after 60 s. Asserts **< 1 s** and **< 125 MB** (G1); warns above 110 MB. Also records 16-tile numbers (informational) and the decode path | MediaMTX, FFmpeg, a real GPU |

CI VMs have no real GPU: D3D11 there is WARP, which §4.2 routes to the CPU path, so CI
covers the CPU path end to end and the hw path only through unit tests with fakes. The
perf gate and the device-loss test are required before a release and after any change to
`camdeck-media` or `camdeck-app` rendering.

---

## 9. Build prerequisites (Windows 11 x64)

Owner rule: all software is installed on **E:**, never C:. The list follows
[stack "Build prerequisites"] with paths adjusted:

| Tool | Location | Notes |
|---|---|---|
| Rust stable (rustup) | `E:\Applications\Rust` (`RUSTUP_HOME`, `CARGO_HOME` set there) | — |
| MSVC Build Tools 2022, C++ workload | install path on E: | needed by `windows`, `ffmpeg-sys-next` link, `delayimp.lib` |
| LLVM / libclang | `E:\Applications\LLVM` (`LIBCLANG_PATH`) | bindgen for `ffmpeg-sys-next` |
| FFmpeg LGPL **shared** (BtbN `win64-lgpl-shared`, version pinned in the fetch script) | `tools/ffmpeg/` in the repo checkout, git-ignored, fetched by a script | `FFMPEG_DIR` points here. DLLs ship next to `camdeck.exe` and stay replaceable (LGPL). The `/DELAYLOAD` names in §4.7 follow the pinned version |
| MediaMTX | `tools/mediamtx/`, git-ignored | integration tests only |
| cargo-nextest, cargo-deny, cargo-audit, typos-cli, cargo-machete | in `CARGO_HOME` (E:) | `cargo install --locked typos-cli cargo-machete` |

Never put anything under `E:\Applications\Ezviz Studio` (read-only evidence).

---

## 10. Sequence: open a live tile

```mermaid
sequenceDiagram
  autonumber
  actor U as User
  participant UI as camdeck-app (UI thread)
  participant T as Tile session (camdeck-media)
  participant O as SourceOpener (app, wraps Provider)
  participant B as Bridge process (only for bridge devices)
  participant S as SecretStore (keyring)
  participant D as Decoder thread (FFmpeg)
  participant C as Camera (RTSP)

  U->>UI: drop device on tile / open layout
  UI->>UI: pick StreamId from tile size (main/sub rule)
  UI->>T: start(SourceOpener for device+stream, FrameSlot, RepaintFn)
  T->>O: open()
  alt lan provider
    O->>O: cached GetStreamUri, or preset template
  else bridge provider
    O->>B: stream.open {deviceId, stream, prefer:["rtsp"]}
    B-->>O: {sessionId, kind:"rtsp", url, auth:{username, credentialRef}}
  end
  O-->>T: StreamSession{SourceDescriptor::Rtsp, no persistent secret}
  T->>S: get(credentialRef)  (spawn_blocking)
  S-->>T: SecretString (or Unavailable → SecretStoreUnavailable)
  T->>C: DESCRIBE/SETUP/PLAY (TCP interleaved, digest, username + secret)
  C-->>T: SDP + RTP (H.264/H.265)
  T->>D: start decoder (path chosen per §4.2)
  loop every access unit
    T->>D: Annex B AU (bounded queue 32, skip-to-IDR when full)
    D->>D: decode → scale to tile size (VideoProcessor + readback, or swscale)
    D->>UI: FrameSlot.put(frame); RepaintFn()
    UI->>UI: take frame, glTexSubImage2D into tile texture, draw egui::Image
  end
  Note over T,C: error / 10 s stall / stream end → Reconnecting, backoff 1 s→30 s ±20 %, open() again<br/>expires_at − 30 s → Refreshing (make-before-break)
  U->>UI: close tile / resize to other stream
  UI->>T: close (after make-before-break if switching)
  T->>O: close(session)
  O-->>B: stream.close {sessionId} (bridge only, current bridge process only)
```
