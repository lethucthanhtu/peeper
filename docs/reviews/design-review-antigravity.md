# CamDeck Architecture & Design Review (Builder Perspective)

- **Reviewer:** `antigravity`
- **Date:** 2026-11-22
- **Reviewed baseline:** `arch` commit `891cbf6` merged cleanly with `main` commit `8dc9eba` (`AGENTS.md`).
- **Reviewed docs:** `docs/superpowers/specs/2026-11-22-camdeck-design.md`, `docs/architecture.md`, `docs/bridge-protocol.md`, `docs/adr/0001`–`0010`, and `docs/recon/*.md`.
- **Verdict:** **Not ready for straight-through implementation without minor spec fixes and Spike S1.** The overall direction (Approach C, Rust, `retina`, FFmpeg D3D11VA, thin ONVIF client, stdio JSON-RPC bridges) is sound and well-grounded in recon, but there are **4 blocker-level seam/technical bugs** that will prevent clean compilation or cause CI/runtime failures, plus **4–6 owner confirmations** (starting with the H8c on-device check) needed before locking the v1 plan.

---

## 1. Can a Builder Write an Implementation Plan Without Asking the Owner?

**Short answer: Almost, but not cleanly.** A builder can plan the core LAN RTSP/ONVIF viewer immediately once the seam bugs in Section 2 are patched, **except** for 6 items that depend on the owner's hardware or product scope (most critically: running the H8c checklist, deciding the RAM fallback if Spike S1 exceeds 80 MB, and deciding whether to keep the Studio importer and v1 bridge login UI).

### 1(a) Questions Already Answered Somewhere in the Docs / Recon

| # | Question a builder hits first | Where it is answered |
|---|---|---|
| 1 | Which exact crate versions, MSRV, and FFmpeg/MediaMTX builds should we pin? | `docs/recon/rust-stack.md` ("Recommendation", "Crate table", "Build prerequisites"): `retina 0.4.22` (MSRV 1.96), `ffmpeg-next 9.1.0`, `ffmpeg-sys-next 9.1.1`, `eframe`/`egui 0.37.0`, `reqwest 0.13.5`, `diqwest 3.2.0`, `quick-xml 0.42.0` (≥ 0.41 for RUSTSEC-2026-0194/0195), `keyring 4.2.0`, `windows 0.62.2`, `tokio 1.54.1`, BtbN `ffmpeg-n9.0-latest-win64-lgpl-shared-9.0.zip`, MediaMTX `v1.21.4`. |
| 2 | What ONVIF auth sequence and clock-skew logic is required? | `docs/recon/prior-art-and-bridge-protocol.md` §3.1–3.2: unauthenticated `GetSystemDateAndTime` first to compute clock offset, then WS-Security `UsernameToken` `PasswordDigest` (`Base64(SHA1(nonce + created + password))`), falling back to HTTP Digest (RFC 7616) on 401; Basic only on explicit opt-in. |
| 3 | Should ONVIF prefer Media1 or Media2? | `docs/architecture.md` §6.1 and `docs/recon/prior-art-and-bridge-protocol.md` §3.1 O2: prefer Media2 (`GetProfiles`/`GetStreamUri`) when advertised (H.265), fall back to Media1, fall back to brand preset URL template if ONVIF fails. |
| 4 | How is LGPL / WTFPL compliance enforced in CI? | `docs/adr/0009-test-harness.md` and `docs/recon/rust-stack.md` ("License notes"): LGPL shared DLLs only (never `build` or `build-license-gpl`), DLLs kept replaceable next to `camdeck.exe`, notices shipped, `cargo-deny` with explicit `WTFPL` allow for `ffmpeg-next`/`ffmpeg-sys-next`. |
| 5 | What exact FFmpeg command feeds MediaMTX in RTSP integration tests? | `docs/recon/rust-stack.md` ("Testing"): `ffmpeg -re -f lavfi -i testsrc=size=2560x1440:rate=15 -c:v libx264 -preset veryfast -tune zerolatency -f rtsp rtsp://127.0.0.1:8554/cam1` (plus `libx265` variant). |
| 6 | Are Dahua `/cgi-bin/ptz.cgi`, SADP, DHDiscover, audio playback, two-way talk, or SD playback in v1? | `docs/superpowers/specs/2026-11-22-camdeck-design.md` §3 and `docs/adr/0006-discovery-ws-discovery-only.md`: **No** — all explicitly out of v1 scope. |
| 7 | Where do build tools install on Windows? | `AGENTS.md`, `docs/architecture.md` §9, `docs/adr/0001-language-and-stack.md`: Rust in `E:\Applications\Rust`, LLVM in `E:\Applications\LLVM`, MSVC on `E:`, FFmpeg & MediaMTX in git-ignored `tools/`. |
| 8 | How is the 80 MB RAM target measured? | `docs/architecture.md` §4.6 & §8: Task Manager "Memory (private working set)" via `GetProcessMemoryInfo` after 60 s with 2 live 2K streams; GPU process memory is logged but excluded. |
| 9 | May we use `onvif-cam-rs` or `quick-xml::NsReader`? | `docs/recon/rust-stack.md` ("ONVIF and HTTP", "Advisories"): **No** — `onvif-cam-rs` is unmaintained; avoid `NsReader` on untrusted SOAP (RUSTSEC-2026-0195). |

### 1(b) Minor Questions (Sensible Builder Decides — Proposed Decisions)

| # | Question | Proposed builder decision |
|---|---|---|
| 1 | How do `camdeck-media`, `camdeck-lan`, and `camdeck-bridge-host` access `SecretStore` without depending on `camdeck-config`? | Define `#[async_trait] pub trait SecretStore: Send + Sync` (`get`, `set`, `delete`) in `camdeck-core`. Implement `KeyringSecretStore` in `camdeck-config` and `InMemorySecretStore` for tests so tests never touch Windows Credential Manager. |
| 2 | Where does `camdeck-media` get the RTSP **username** (since `RtspUrl` rejects userinfo and `CredentialRef` only stores the secret)? | Replace `auth: Option<CredentialRef>` in `SourceDescriptor::Rtsp` with `auth: Option<RtspAuth>` (`username: Option<String>`, `secret: AuthSecret::Ref(CredentialRef) \| Ephemeral(SecretString)`). Add optional `username` to `bridge-protocol.md` §7.1 `auth`. |
| 3 | Is a bridge `DeviceId` `"bridge:fake:CAM-0001"` (`architecture.md` §3) or `"fake:CAM-0001"` (`bridge-protocol.md` §5)? | Keep core `DeviceId` as `<providerId>:<id>` (`bridge:fake:CAM-0001` / `lan:<uuid>`). `BridgeProvider` translates wire `<bridgeId>:<vendorId>` ↔ core `bridge:<bridgeId>:<vendorId>` at the RPC boundary and validates the prefix. |
| 4 | How does `camdeck-media` hand frames to `egui`/`glow` and trigger repaints without depending on `egui`? | `camdeck-media` owns a double-buffered `FrameSlot` (tile-sized CPU BGRA buffer or DXGI shared handle + `IDXGIKeyedMutex`) and accepts an injected `on_frame: Arc<dyn Fn() + Send + Sync>` (`camdeck-app` passes `ctx.request_repaint`). All GL/`WGL_NV_DX_interop2`/`egui_glow` code stays strictly in `camdeck-app`. |
| 5 | What happens when D3D11VA cannot initialize (CI WARP, MJPEG, unsupported HEVC profile, NVDEC session limit)? | Add automatic fallback in `camdeck-media` to FFmpeg CPU decode + `swscale` to tile-sized BGRA, logging a single `WARN` per stream. Create `ID3D11Device` lazily on first stream open (not before first window paint). |
| 6 | How does `camdeck-media` re-call `LiveStream::open` on bridge reconnects or before `expiresAt`? | Pass an `Arc<dyn SourceOpener>` (or lift reconnect/make-before-break into a tile session supervisor in `camdeck-app`) so reconnects and proactive `expiresAt - 30 s` refreshes re-invoke `LiveStream::open`. Add a 10 s timeout on make-before-break transitions. |
| 7 | Does the core fallback snapshot encode the full-resolution decoded frame or the downscaled tile texture (which is tiny in 4×4)? What if ONVIF `GetSnapshotUri` fails? | Capture the **full-resolution decoded frame** on demand from the decoder thread (encoded to JPEG q=90). If device-side `GetSnapshotUri` / `snapshot.get` fails, fall back to the decoded frame with a `WARN` log. Name files `<sanitized-camera>_YYYYMMDD_HHMMSS.jpg` in `[snapshots].dir` (default `%USERPROFILE%\Pictures\CamDeck`). |
| 8 | How does `egui` render Vietnamese diacritics (`U+1E00..U+1EFF`)? | Load Windows `Segoe UI` (`%WINDIR%\Fonts\segoeui.ttf`, fallback `arial.ttf`) into `egui::FontDefinitions` at startup (zero binary bloat; measure RAM impact in Spike S1). |
| 9 | How should `camdeck-lan` handle ONVIF `GetStreamUri` returning embedded `user:pass@`, or `SourceDescriptor` specifying `RtspTransport::Udp`? | Strip any userinfo from `GetStreamUri` before constructing `RtspUrl`. Reject `RtspTransport::Udp` with `Error::NotSupported` (or force TCP with a `WARN` log) since ADR-0004 mandates TCP interleaved only. |
| 10 | How should PTZ prevent a delayed HTTP `ContinuousMove` from running after `Stop`? | Serialize all PTZ calls per device through a single per-device task/queue where `Stop` supersedes any queued/in-flight move. |
| 11 | How should the single-instance mutex avoid colliding with `tests/perf.rs` (`CAMDECK_HOME`), and how should corrupt `config.toml` be handled? | Scope the named mutex to `Local\CamDeck-<sha256(canonical_home)[..16]>`. On corrupt `config.toml`, rename it to `config.toml.bak`, start cleanly, and display a Vietnamese error banner. |
| 12 | What happens to streams when the window is minimized or a tile is hidden behind fullscreen? | Pause/close active streams after 10–30 s of window minimize or fullscreen occlusion, and reopen on restore (honoring Design Spec §4's anti-goal against invisible background work). |
| 13 | Where are bridge accounts persisted, and how are multiple bridge credential keys stored in Credential Manager? | Persist non-secret account metadata (`accountId`, `displayName`, `credential_keys`, `auth_failed`) under `[[bridges.<id>.accounts]]` in `config.toml`. Store each `<name>` in `credentials` as a separate Credential Manager entry (`bridge/<bridgeId>/<accountId>/<name>`) to avoid Windows's 2560-byte `CRED_MAX_CREDENTIAL_BLOB_SIZE` limit. |
| 14 | Is HTTPS ONVIF (port 443 with TOFU cert pinning from recon §3.2) in v1? | Defer HTTPS/TOFU pinning to v1.1 unless the H8c checklist shows port 80 is unavailable; `config.toml` currently only has `onvif_port = 80`. |

### 1(c) Questions That Need the Owner (Change What Gets Built)

1. **H8c on-device verification (`docs/recon/ezviz-protocols.md` §7) — gate before implementation:**
   Which exact H8c SKU and firmware do both owner units run (`1K2WKFL` 1080p vs `1K3WKFL` 2K; firmware ≥ `V5.3.8`)? Do RTSP and ONVIF (`GetStreamUri`, `ContinuousMove`, `Stop`) actually answer on the LAN, what video codec do main/sub streams emit, and does `retina` parse the H8c's SDP cleanly? *If ONVIF is missing or `retina` chokes on H8c SDP, v1 needs `avformat` fallback (ADR-0004) or firmware update immediately.*
2. **RAM target fallback policy if Spike S1 misses 80 MB:**
   `docs/recon/rust-stack.md` measured empty `eframe/wgpu` at ~142 MB (DX12) / ~90 MB (Vulkan), so ADR-0005's fallback to `wgpu` **cannot** hit Goal G1 (< 80 MB). If Spike S1 on the owner's GPU shows `eframe/glow` + 2× 2K D3D11VA uses e.g. 95–120 MB, should we **(A)** raise Goal G1 (e.g. to 120–150 MB), or **(B)** invest substantially more work in a custom D3D11/DirectComposition renderer?
3. **Keep or cut the one-time EZVIZ Studio importer in v1?**
   It is not requested in `AGENTS.md`, adds a bundled C `rusqlite` dependency, has unresolved recon unknowns (`LocalDB` path unknown, `PlayScene` format unobserved, `UserConfig.xml` join key missing), and still requires manually typing the 6-char verification code for both cameras. Confirm whether v1 should drop it (or, if kept, inspect the sanitized `LocalDB` path/schema first).
4. **Bridge UI scope in v1:**
   Design Spec §6.7 ships no vendor bridges and mentions no Bridge Settings / Login UI, and `camdeck-core::Provider` has no login trait — yet `bridge-protocol.md` marks `login.*` and `account.*` as `[v1]`. Should v1 include a bridge settings/login UI (tested against `camdeck-bridge-fake`), or keep v1 strictly to the headless protocol + supervisor + conformance harness and add login UI with the first real bridge?
5. **Logs and caches folder (`%APPDATA%\CamDeck` vs `%LOCALAPPDATA%\CamDeck`):**
   Already noted in Design Spec §11.6; needs a yes/no before `camdeck-config` locks paths. Also confirm whether Goal G2 (`< 1 s` cold start) means warm-OS-cache launch or post-reboot cold start.
6. **Imou/Dahua acceptance scope for Goal G4:**
   Goal G4 requires live view, PTZ, and discovery on both H8c and Imou/Dahua. Does the owner have a physical Imou/Dahua unit to verify v1 against, or is Imou/Dahua verified via `wiremock`/MediaMTX fixtures only? (Also confirm single RTSP/ONVIF password per LAN camera is acceptable for v1 despite the dual-password firmware quirk noted in `imou-protocols.md` §1.)

---

## 2. Correctness and Risk

### 2.1 Contradictions Between Docs

1. **`SourceDescriptor::Rtsp` secrets (`architecture.md` §3 vs `bridge-protocol.md` §7.1):**
   `architecture.md` §3 (lines 175–182, Rule 2) states `SourceDescriptor` **never** contains a secret and only holds `auth: Option<CredentialRef>`. `bridge-protocol.md` §7.1 (line 263) explicitly allows `auth: { secret: Secret }` for short-lived tokens. `BridgeProvider` cannot represent that response in `SourceDescriptor`.
2. **Missing RTSP `username` (`architecture.md` §3 & §6.1 vs `bridge-protocol.md` §7.1):**
   `RtspUrl` rejects userinfo, `config.toml` stores `username` separately from Credential Manager, and `bridge-protocol.md` §7.1 forbids userinfo in `url` — yet neither `SourceDescriptor::Rtsp` nor `stream.open` `auth` has a `username` field. `camdeck-media` has no username to pass to `retina::Credentials`.
3. **`DeviceId` format (`architecture.md` §3 vs `bridge-protocol.md` §5 & §13):**
   `architecture.md` §3 (lines 127–134) defines `ProviderId` as `"bridge:<bridgeId>"` and `DeviceId` as `"<providerId>:<id>"` (`"bridge:fake:CAM-0001"`). `bridge-protocol.md` §5, §5.1, §13 check 5, and §14 use `"<bridgeId>:<id>"` (`"fake:CAM-0001"`). Without explicit translation at `BridgeProvider`, ids disagree (and a bridge named `lan` could collide).
4. **Error `-32601` handling (`bridge-protocol.md` §10 vs `architecture.md` §7.1):**
   `bridge-protocol.md` §10 (line 328) maps JSON-RPC `-32601` to `NotSupported`; `architecture.md` §7.1 (line 549) maps `-32601` to `Error::Protocol` → **bridge crash path** (kills the bridge!).
5. **Bridge restart replay vs uninterrupted RTSP (`architecture.md` §5.2–5.3, `bridge-protocol.md` §12, ADR-0010):**
   §5.2 and §12 state that playing `rtsp` tiles continue uninterrupted while their bridge restarts, yet §5.3, §12, and ADR-0010 simultaneously require replaying `stream.open` for *every* active bridge tile on restart — either interrupting the live tile or leaking duplicate bridge sessions.
6. **`RtspTransport::Udp` (`architecture.md` §3 & `bridge-protocol.md` §7.1 vs `architecture.md` §4.2 & ADR-0004):**
   The core type and wire protocol accept `transport: udp`, whereas §4.2 and ADR-0004 forbid UDP ("never UDP"). Handling of a `Udp` descriptor is undefined.
7. **Conformance Check 9 is unimplementable + two recon checks were silently dropped (`bridge-protocol.md` §13 vs `prior-art-and-bridge-protocol.md` §2.10):**
   Check 9 requires verifying that `ptz.move` auto-stops within `timeoutMs + 500 ms` *"as reported by the fake device"*, but `camdeck-bridge/1` defines **no** `ptz.status` method and **no** `ptz.stopped` notification. In addition, `bridge-protocol.md` §13 dropped recon §2.10's malformed-JSON (`-32700` fuzz) check and stdin-EOF clean-exit check.
8. **`pipe` creator ownership (`bridge-protocol.md` §7.3 vs `prior-art-and-bridge-protocol.md` §2.5):**
   Recon specifies the **core** creates the named pipe with a bridge-process ACL; `bridge-protocol.md` §7.3 flipped this to **created by the bridge** (weakening the security boundary; `[reserved]` in v1, so low urgency now).
9. **Hidden/minimized tile decoding (`architecture.md` §4.3 vs Design Spec §4):**
   `architecture.md` §4.3 keeps decoders running indefinitely for scrolled-out, minimized, and fullscreen-occluded tiles, conflicting with Design Spec §4 ("No polling loops that run while nothing is visible") and risking 16× decode RAM/GPU burn when minimized.
10. **FFmpeg DLL disk footprint (`docs/adr/0001` vs `docs/recon/rust-stack.md`):**
    ADR-0001 cites "80–100 MB" for shipped FFmpeg DLLs; `rust-stack.md` cites 74.1 MB for the entire dev zip and 30–40 MB for the shipped runtime DLL subset.

### 2.2 Decisions Not Backed by Recon

1. **ADR-0005 `wgpu` fallback for RAM:** Recon (`rust-stack.md` "UI") directly refutes `wgpu` as a RAM fallback (~142 MB DX12 / ~90 MB Vulkan for an *empty* window vs 80 MB budget).
2. **`WGL_NV_DX_interop2` as the v1 default (`architecture.md` §4.2, ADR-0005):** Recon only said "needs either a shared `ID3D11Texture2D` opened through WGL/DXGI, or one GPU copy into a staging texture and an upload" — it did not confirm `WGL_NV_DX_interop2` works cleanly with `eframe`/`egui_glow` or on Intel/AMD/NVIDIA drivers. On 2–4 tiles, GPU-scaled tile-sized readback (2 MB × 25 fps = 50 MB/s) is trivial and completely driver-agnostic.
3. **EZVIZ Studio importer join mechanics (`architecture.md` §6.3):** `ezviz-studio-inspection.md` §4 shows `UserConfig.xml` only has `@Key, Name, PermanentKey` (no `SerialNO`), `LocalDB`'s location is unknown, and `PlayScene_<user>.ini` was empty. Skipping `@Key` leaves no documented join key between `UserConfig.xml`, `LocalDeviceDB`, and `PlayScene`.
4. **MSVC `/DELAYLOAD:avcodec-*.dll` (`architecture.md` §4.7):** Not tested in recon; MSVC `/DELAYLOAD` does not support wildcards, requires exact versioned DLL names + `delayimp.lib`, fails on imported data symbols, and raises uncaught SEH (`0xC06D007E`) if a DLL is missing.
5. **Single-instance named mutex (`ADR-0008` only):** Appears in ADR-0008 consequences without design coverage in `architecture.md` or scoping to `CAMDECK_HOME`.

### 2.3 Crate Boundaries Causing Cyclic Deps, Violations, or Churn

1. **`SecretStore` boundary break (`camdeck-core` ↔ `camdeck-config` ↔ `camdeck-media`/`camdeck-lan`/`camdeck-bridge-host`):**
   `SecretStore` lives in `camdeck-config`, yet `camdeck-media` (RTSP auth), `camdeck-lan` (ONVIF auth), and `camdeck-bridge-host` (account credentials, `credentialsUpdated`, stderr redaction) all need it while being forbidden from depending on `camdeck-config`. Fix: put `trait SecretStore` in `camdeck-core`.
2. **`camdeck-media` ↔ `camdeck-app` rendering boundary break:**
   `architecture.md` §2 forbids `egui`/`eframe` outside `camdeck-app` and omits `glow` from `camdeck-media`, yet §4.2 puts `WGL_NV_DX_interop2`, `egui_glow::Painter::register_native_texture`, and `ctx.request_repaint()` inside `camdeck-media`. Moreover, WGL calls MUST execute on the UI's OpenGL context thread, and `eframe` paints primitives *after* `App::update()`, requiring `egui::PaintCallback` + double-buffering or `IDXGIKeyedMutex` to prevent concurrent D3D11/GL access UB.
3. **`camdeck-media` ↔ `LiveStream` reconnect seam gap:**
   `camdeck-media::open` takes a static `SourceDescriptor`, so it cannot invoke `LiveStream::open` on bridge reconnects or `expiresAt` renewal without either accepting a `SourceOpener` trait/closure or moving reconnect orchestration up to `camdeck-app`.
4. **`camdeck-bridge-conformance` pulling `camdeck-media`:**
   §2 makes the CLI conformance tool depend on `camdeck-media` solely to test RTSP connectivity in check 6, dragging FFmpeg DLLs and D3D11 into a standalone CLI that only needs `retina` (as recon §2.10 originally specified).
5. **Missing allowed external dependencies in `architecture.md` §2:**
   CI dep checks enforcing §2 will block compilation of `camdeck-lan` (missing `sha1`, `base64`, `rand` for WS-Security `PasswordDigest`, and `socket2` for Windows UDP multicast WS-Discovery) and `camdeck-media` (missing `ffmpeg-sys-next` for `AVD3D11VADeviceContext`).
6. **`camdeck-bridge-host` ↔ `camdeck-app` login flow gap:**
   `Provider` in `camdeck-core` exposes no login/account methods, so any future bridge login UI must either bypass the `Provider` seam directly into `camdeck-bridge-host` or churn `camdeck-core` later.

### 2.4 Realism of RAM (< 80 MB) and Cold Start (< 1 s) Targets

- **80 MB private working set (2 live 2K streams): High risk, currently under-budgeted.**
  - `architecture.md` §4.6 leaves only 9 MB margin (71 MB / 80 MB) based on a ~31 MB empty `egui 0.33.3` demo.
  - Unbudgeted private working set costs: (a) Windows OpenGL ICD (`nvoglv64.dll` / `ig*icd64.dll`) + D3D11 + `ID3D11VideoDecoder` user-mode driver private heaps inside `camdeck.exe` (often 20–45 MB by themselves when both GL and D3D11 devices exist in one process!); (b) Vietnamese system font + larger egui glyph atlas; (c) `reqwest`/`rustls`/`hyper`, `rusqlite` bundled SQLite, and FFmpeg shared DLL private `.data`/`.bss` pages.
  - **Spike S1 is mandatory before freezing the UI/decode stack**, and ADR-0005 needs a realistic fallback (since `wgpu` is ~142 MB empty).
- **< 1 s cold start to first painted window: Achievable on warm cache, risky on true cold boot.**
  - Loading OpenGL ICD (~40 MB on NVIDIA) + compiling egui shaders + building Vietnamese font atlas + AccessKit UIA takes ~300–700 ms warm, potentially > 1 s cold after reboot.
  - `architecture.md` §4.1 creates `ID3D11Device` "at startup", which adds ~100–250 ms directly to first-paint time — it must be deferred until after the first presented frame (on first stream open).

### 2.5 Missing Failure Modes

| Area | Missing failure modes in the current docs |
|---|---|
| **RTSP reconnect** | (1) Bridge `expiresAt` proactive refresh before expiry; (2) make-before-break timeout/cancellation if the new stream stalls or gets 401; (3) **EZVIZ Image Encryption ON** (valid RTSP session delivering undecodable packets triggers infinite reconnect loop under §4.5 instead of surfacing the encryption hint promised in Design Spec §9); (4) mid-stream codec/resolution change (reinit decoder); (5) Windows sleep/resume or NIC switch resetting 30 s backoff. |
| **Decoder loss** | (1) **CI WARP has NO D3D11VA hardware decode** (`CreateVideoDecoder` fails on WARP), so `tests/media_*.rs` will fail on CI without a CPU decode fallback; (2) GPUs lacking HEVC decode or hitting concurrent NVDEC session limits (e.g. 16 tiles); (3) `Codec::Mjpeg` (not D3D11VA-decodable); (4) transient corrupt packets (`AVERROR_INVALIDDATA`) tearing down healthy TCP streams instead of using an error threshold. |
| **GPU device lost** | Completely absent. `DXGI_ERROR_DEVICE_REMOVED` / `DXGI_ERROR_DEVICE_RESET` (driver update, TDR, RDP connect/disconnect, monitor sleep, hybrid GPU switch) invalidates the shared `ID3D11Device`, `AVHWDeviceContext`, `ID3D11VideoProcessor`, and all `WGL_NV_DX_interop2` handles. Needs a `DeviceGeneration` epoch + coordinated teardown/recreation barrier across UI and decoder threads. |
| **Bridge hang vs crash** | (1) **Hang during `STARTING` (`initialize`)**: `$/ping` only runs in `RUNNING`, and request timeouts cause "no state change" → stuck in `STARTING` forever; (2) **Ping watchdog (3×10 s = 30 s) kills single-threaded bridges during 60 s `login.*` calls**; (3) **Full 4 KB Windows stdin pipe blocks ping writes** unless stdin writes have timeouts; (4) **Stderr flood**: `<8 KiB` line cap + daily rotation (no byte cap) lets a noisy bridge fill the user's disk, violating Goal G3 and Anti-goal; (5) bridge crash mid-login invalidating `loginId`. |
| **Secret store unavailable** | Completely absent. (1) `VaultSvc` disabled / locked / GP-blocked returns `PlatformFailure` — no `Error` variant, so core infinitely retries via `Internal`; (2) missing credential (`NoEntry`, e.g. copied config or fresh import) must transition directly to `AuthFailed`, not backoff-retry; (3) Windows `CRED_MAX_CREDENTIAL_BLOB_SIZE` = 2560 bytes will fail `CredWriteW` on large OAuth/cookie blobs if packed into one entry; (4) tests writing to real Windows Credential Manager across `cargo nextest` processes will pollute host secrets and trigger keyring issue #20. |

### 2.6 Missing Tests

1. **Software-decode fallback & WARP compatibility test** in `tests/media_*.rs` (and codec-change / corrupt-frame threshold tests).
2. **Image Encryption / undecodable-bitstream detection test** (valid MediaMTX/mock RTSP delivering garbage/encrypted NALs → surfaces encryption/decode error, not silent infinite reconnect).
3. **GPU device-lost recovery test** (unit/integration test driving `DeviceGeneration` reset on simulated `DXGI_ERROR_DEVICE_REMOVED`).
4. **SecretStore failure & isolation tests** (`NoEntry` → `AuthFailed`, `StoreUnavailable` → user error, `InMemorySecretStore` verifying zero calls to real Windows Credential Manager in CI).
5. **Bridge supervisor edge tests:** hang during `initialize` (`STARTING` timeout → `CRASHED`), stdin pipe backpressure/blocked write, stderr flood rate-limiting + disk cap, bridge crash mid-login.
6. **Restored conformance checks:** malformed JSON `-32700` fuzz corpus and stdin-EOF clean exit (both present in recon §2.10, dropped in `bridge-protocol.md` §13), plus a working mechanism for Check 9 (`ptz.move` auto-stop).
7. **PTZ ordering test:** delayed `ContinuousMove` followed by `Stop` must never leave the camera moving.
8. **Config robustness & single-instance tests:** corrupt `config.toml` backup/recovery, unknown `version > 1` error, `CAMDECK_HOME`-scoped mutex non-collision, and case-insensitive URL query redaction (`Token=`, `Password=`).
9. **Bridge fake test-harness wiring:** `architecture.md` §5.1 hardcodes `<exec> --stdio`, leaving no documented way for `tests/bridge_host.rs` to pass `--crash-after`/`--hang`/`--stdout-garbage`/`--leak-secret` or a MediaMTX URL to `camdeck-bridge-fake`.

---

## 3. Over-Engineering (YAGNI in v1)

Approach C (in-process LAN + out-of-process bridges) is owner-approved and justified, but several v1 details go well beyond the owner's actual v1 scope (2× EZVIZ H8c, zero real bridges):

1. **10 Cargo crates in v1 (4 dedicated to bridges alone):**
   Shipping `camdeck-bridge-fake` and `camdeck-bridge-conformance` as top-level `src/` production packages (pulling `jsonschema`, `clap`, and `camdeck-media` into the workspace) when zero real bridges exist adds build time and maintenance churn. `camdeck-bridge-fake` can live as a test binary under `camdeck-bridge-host` / `tests/`, and conformance checks can run as a `tests/` integration suite using `retina` directly until a second (real) bridge is built.
2. **Full mautrix `login.*` + `account.*` + `credentialsUpdated` surface in v1:**
   v1 has no real cloud bridge and no bridge login UI in Design Spec §6. Implementing multi-step login flows, account credential rotation, and restart replay for accounts before a single real bridge exercises them is speculative. A lean v1 bridge subset (`initialize`, `devices.list`, `stream.open/close`, `ptz.*`, `snapshot.get`, `$/ping`, `shutdown/exit`) still fully proves Goal G3 crash/hang/flood isolation and the `BridgeProvider` seam.
3. **Dead `Events` trait in `camdeck-core` (`architecture.md` §3):**
   `architecture.md` itself notes `Events` has no v1 UI, is `None` for `lan`, and is `[reserved]` in `bridge-protocol.md` — yet it pulls `futures-core` into `camdeck-core` and adds unused types (`EventCaps`, `EventKind`, `DeviceEvent`). Follow the same rule already applied to `Audio` and `Playback`: keep only the capability flag in v1, add the trait when O4 or a real bridge needs it.
4. **Hand-maintained JSON Schema 2020-12 alongside hand-written Rust types:**
   Design Spec §10 asks builders to hand-write a JSON Schema matching `bridge-protocol.md` while also hand-writing `camdeck-bridge-proto` Rust structs, guaranteeing drift. Either generate the schema from Rust types via `schemars` or defer JSON Schema validation until the first non-Rust bridge.
5. **Unsafe `WGL_NV_DX_interop2` before Spike S1 tests tile-sized CPU readback:**
   For 2–4 tiles, GPU-scaled BGRA readback is ~50–100 MB/s of PCIe bandwidth and avoids all WGL/DXGI threading, locking, and driver-compatibility hazards. Do not build `WGL_NV_DX_interop2` unless Spike S1 proves tile-sized readback breaks the RAM or CPU budget.
6. **One-time EZVIZ Studio importer (`rusqlite` bundled C build):**
   Compiling SQLite from C inside `camdeck-config` just to import 2 cameras (whose verification codes still must be entered manually, from a `LocalDB` whose path isn't even known) is high-cost, low-value for v1.
7. **Multi-page 16-tile pagination & background page teardown timers:**
   Supporting 1/4/9/16 grid sizes is cheap, but multi-page grid management (`page → tile → device id` + 30 s hidden-page close timers) is unnecessary for a 2-camera v1 viewer.

---

## 4. Top 10 Ranked Findings

| Rank | Severity | Doc & Section | Finding | Concrete Fix |
|---:|---|---|---|---|
| **1** | **blocker** | `docs/architecture.md` §2, §3, §4.2, §6.2, §10; `docs/bridge-protocol.md` §7.1 | **Broken secret & RTSP auth seams:** `camdeck-media`, `camdeck-lan`, and `camdeck-bridge-host` need `SecretStore` (in `camdeck-config`) without being allowed to depend on it; tests have no mock store and would pollute real Windows Credential Manager; `SourceDescriptor::Rtsp` and `stream.open` lack a `username` field; `bridge-protocol.md` allows `{secret: Secret}` while `architecture.md` forbids secrets in `SourceDescriptor`. | Define `trait SecretStore` (+ `InMemorySecretStore` for tests) in `camdeck-core`. Replace `SourceDescriptor::Rtsp.auth` with `Option<RtspAuth { username: Option<String>, secret: AuthSecret::Ref(CredentialRef) \| Ephemeral(SecretString) }>`, and add optional `username` to `bridge-protocol.md` §7.1. |
| **2** | **blocker** | `docs/architecture.md` §2, §4.2, §8; `docs/adr/0005-decode-render-path.md` | **D3D11/WGL interop breaks crate boundaries, GL threading, and CI WARP:** §4.2 puts `egui_glow` + `request_repaint()` inside `camdeck-media` (forbidden by §2); `WGL_NV_DX_interop2` must run on the UI GL thread with explicit double-buffering/`IDXGIKeyedMutex` + `egui::PaintCallback`; WARP on CI does not support D3D11VA hardware decode, so `tests/media_*.rs` will fail without software decode. | Keep all GL/`egui` code in `camdeck-app` behind a `FrameSlot` + repaint callback from `camdeck-media`. Add automatic FFmpeg CPU decode + `swscale` fallback for WARP/CI, MJPEG, and NVDEC exhaustion. Flip ADR-0005 to measure GPU-scaled tile-sized CPU readback first in Spike S1 before adding `WGL_NV_DX_interop2`. |
| **3** | **blocker** | `docs/architecture.md` §4.6; `docs/adr/0005-decode-render-path.md`; `docs/recon/rust-stack.md` ("UI") | **Unbacked 80 MB RAM budget & invalid `wgpu` fallback:** §4.6 leaves 9 MB margin while omitting D3D11/OpenGL driver private heaps, Vietnamese font/atlas, `reqwest`/`rustls`, and `rusqlite`. ADR-0005's fallback (`eframe/wgpu`) was measured by recon at ~142 MB DX12 / ~90 MB Vulkan *empty*, guaranteeing Goal G1 failure. | Run Spike S1 on owner hardware immediately (including D3D11VA + Vietnamese font + 2× 2K streams). Remove `wgpu` as a RAM fallback from ADR-0005; replace it with an explicit owner gate: either raise G1 (e.g. 120–150 MB) or adopt a native D3D11/DirectComposition surface. |
| **4** | **blocker** | `docs/architecture.md` §3, §4.4, §4.5, §5.3, §10; `docs/bridge-protocol.md` §7.1, §12 | **Reconnect & bridge restart replay contradiction:** `camdeck-media::open` takes a static `SourceDescriptor` and cannot re-call `LiveStream::open` on bridge reconnects or `expiresAt` expiry; make-before-break has no failure timeout; §5.3/§12 say `rtsp` tiles keep playing on bridge restart while also mandating `stream.open` replay for all active bridge tiles. | Inject an `Arc<dyn SourceOpener>` (or move reconnect/make-before-break orchestration to a session controller above `camdeck-media`). Add proactive `expiresAt - 30 s` refresh and 10 s make-before-break timeout. Replay `stream.open` on restart only for `pipe`/expired/disconnected sessions. |
| **5** | **major** | `docs/bridge-protocol.md` §5, §9, §10, §12, §13; `docs/architecture.md` §3, §5.1–5.3, §7.1 | **Bridge protocol & supervision defects:** Check 9 (`ptz.move` auto-stop) has no protocol method/event to observe stop; `initialize` timeout leaves bridge stuck in `STARTING` forever; 30 s ping watchdog kills single-threaded bridges during 60 s `login.*`; blocked 4 KB stdin pipe stalls pings; `-32601` (`NotSupported` vs crash) and `DeviceId` prefix (`fake:` vs `bridge:fake:`) contradict across docs. | Transition `STARTING` → `CRASHED` on `initialize` timeout; put write timeouts on stdin; suspend/extend ping checks during `login.*` (or require async ping); map `-32601` to `NotSupported` in `architecture.md` §7.1; document `bridge:` prefix translation; fix Check 9 (fake-mode inspection hook or `ptz.status`) and restore `-32700` & stdin-EOF checks. |
| **6** | **major** | `docs/architecture.md` §4.2, §4.5, §5.1, §6.2, §7.1–7.2; `docs/superpowers/specs/2026-11-22-camdeck-design.md` §2, §9 | **Missing critical failure modes:** No `DXGI_ERROR_DEVICE_REMOVED`/`RESET` recovery for shared `ID3D11Device`; no consecutive-decode-error detection for EZVIZ Image Encryption ON (infinite reconnect instead of hint); daily log rotation has no byte cap so bridge stderr flood fills disk; no `SecretStore` error / `NoEntry` / 2560-byte Credential Manager blob limit handling. | Add `DeviceGeneration` epoch + coordinated D3D11 rebuild on device lost; surface `EncryptionOrCodecError` after N consecutive `AVERROR_INVALIDDATA` frames; enforce byte-capped log rotation + per-bridge stderr rate limit; add `Error::SecretMissing`/`SecretStoreUnavailable` and store one Credential Manager entry per credential key. |
| **7** | **major** | `docs/architecture.md` §2, §4.1, §4.7; `docs/superpowers/specs/2026-11-22-camdeck-design.md` §6 | **Missing crate deps, broken MSVC `/DELAYLOAD`, and missing Vietnamese fonts:** `camdeck-lan` lacks `sha1`/`base64`/`rand`/`socket2` and `camdeck-media` lacks `ffmpeg-sys-next` in §2; `/DELAYLOAD:avcodec-*.dll` is invalid MSVC syntax (no wildcards, SEH crash on missing DLL); startup `ID3D11Device` hurts `< 1 s` start; `egui` default fonts cannot render Vietnamese diacritics. | Add missing crates to §2; emit exact versioned `/DELAYLOAD` flags + `delayimp.lib` from `build.rs` with pre-load DLL check; defer `ID3D11Device` init to first stream open; load Windows `Segoe UI` into `egui::FontDefinitions` at startup. |
| **8** | **major** | `docs/architecture.md` §2, §3, §6.1; `docs/bridge-protocol.md` §6; `docs/superpowers/specs/2026-11-22-camdeck-design.md` §6 | **v1 over-engineering (YAGNI):** 10 Cargo crates, dead `Events` trait (`futures-core`), full `login.*`/`account.*` protocol with no `Provider` login trait or `config.toml` account persistence, hand-maintained JSON Schema, and `camdeck-bridge-conformance` pulling all of `camdeck-media`. | Trim to 6–7 crates (keep fake/conformance in `tests/` or dev bins; use `retina` directly in conformance); remove `Events` trait from `camdeck-core` until O4; generate JSON Schema via `schemars` (or defer); defer `login.*`/`account.*` to v1.1 unless owner wants v1 bridge login UI. |
| **9** | **major** | `docs/architecture.md` §2, §6.3; `docs/superpowers/specs/2026-11-22-camdeck-design.md` §6.5; `docs/recon/ezviz-studio-inspection.md` §4 | **EZVIZ Studio importer is YAGNI and under-specified:** Compiles bundled C `rusqlite` to import 2 cameras that still need manual verification codes, while `LocalDB` path is unknown, `PlayScene` was empty, and `UserConfig.xml` has no `SerialNO` join key once `@Key` is skipped. | Ask owner to drop Studio importer from v1 (removes `rusqlite`). If retained, confirm sanitized `LocalDB` path/schema, `PlayScene` format, and `UserConfig.xml` join key before implementation. |
| **10** | **minor** | `docs/architecture.md` §4.3, §6.1, §8; `docs/adr/0008-config-format-toml.md`; `docs/superpowers/specs/2026-11-22-camdeck-design.md` §4, §6.4 | **Runtime/UX loose ends:** Minimized and fullscreen-occluded tiles keep decoding forever (contradicting Anti-goal); concurrent ONVIF PTZ HTTP calls can race `Stop`; ADR-0008 single-instance mutex collides with `tests/perf.rs`; fallback snapshot resolution (full-res vs tile-sized) and `camdeck-bridge-fake` CLI flag injection in `tests/bridge_host.rs` are unspecified. | Pause/close streams after 10–30 s minimized/occluded; serialize PTZ commands per device; scope named mutex to `CAMDECK_HOME` hash; capture full-res decoded frame for core snapshot fallback; allow test `Spawner` / `bridge.toml` args for `camdeck-bridge-fake`. |
