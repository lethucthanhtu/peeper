# CamDeck v1 Implementation Plan Review (antigravity)

- **Target:** `docs/superpowers/plans/2026-11-22-camdeck-v1.md` (`c95855d`)
- **Reviewed against:** `docs/superpowers/specs/2026-11-22-camdeck-design.md`, `docs/architecture.md`, `docs/bridge-protocol.md`, `docs/adr/0001`–`0011`, `docs/recon/rust-stack.md`, `docs/recon/ezviz-studio-inspection.md`, `AGENTS.md`, and live verification on this machine (Windows 11 x64, Rust `1.100.0` MSVC, BtbN FFmpeg `n9.0.2-61-gd59078794d-20261122` LGPL shared, MediaMTX `v1.21.4`, NVIDIA RTX 5070, cached crates in `E:\Applications\Rust\cargo`).
- **Verdict:** **Needs revision before execution.** The plan has solid structure and strong test intent, but contains **9 blockers** that will prevent compilation, fail `cargo deny` / runtime execution on this machine, break architecture crate boundaries, or block the proposed wave schedule.

---

## Summary of Findings

| Severity | Count | Highlights |
|---|---|---|
| **Blocker** | 9 | `env.ps1` missing `RUSTUP_HOME`/`CARGO_HOME` & worktree `tools/` on C:; missing `swresample-7.dll` + `ffmpeg-sys-next` WTFPL; `eframe 0.37.0` API/default `wgpu`/no custom Win32 class; `T20` impossible in Wave 3; `libkvazaar` segfaults (`0xC0000005`) + MediaMTX port collisions; cross-crate boundary breaks (`CameraConfig`, `DecodeMode`, `AccountsConfigHandle`); `jsonschema` pulls `rustls`; non-object-safe `MediaClock`; `camdeck-bridge/1` wire mismatches |
| **Major** | 10 | Wave 2/3/6 shared-file collisions; `Pipeline::start` takes `DecodePath` pre-DESCRIBE & shadow-slot swap gap; `TileHandle::snapshot` lacks `Snapshot` trait & HW full-res JPEG path; `keyring 4.2.0` target format; `CARGO_BIN_EXE_*` invalid in `camdeck-tests`; LAN PTZ stops after 1 s; backup timestamp collision in same second; missing Vietnamese font / LGPL notices / Studio paths; Cargo `[lints]` conflict; missing failure-mode tests |
| **Minor** | 4 | Over-engineered custom async clocks vs `tokio::time::pause()` & phantom `pipeline/pool.rs`; core type/serde/error gaps; dual main/sub triggers; plan hygiene & omitted `Files:` entries |

---

## Blockers

### B1. `scripts/env.ps1` omits `RUSTUP_HOME`/`CARGO_HOME` and hardcodes `<repo>\tools\` (breaks in Orca worktrees and risks C: writes)
- **Tasks:** T1 (Steps 1–2), AGENTS.md
- **Problem:**
  1. Verified live on this machine: `RUSTUP_HOME` (`E:\Applications\Rust\rustup`) and `CARGO_HOME` (`E:\Applications\Rust\cargo`) are not in the default worker environment. Running `rustc`/`cargo` fails (`rustup could not choose a version of rustc`), and once `rust-toolchain.toml` is added, `rustup` will attempt to download ~1 GB onto `C:\Users\<user>\.rustup` — violating AGENTS.md ("all software on E:").
  2. Orca worktrees live under `C:\Users\lethu\orca\workspaces\camdeck\<worktree>`, whereas git-ignored `tools/` lives in the main checkout `E:\lethu\LETU\projects\camdeck\tools\`. `env.ps1` (line 166) hardcodes `FFMPEG_DIR=<repo>\tools\ffmpeg` and `CAMDECK_TOOLS=<repo>\tools`. In any worktree, `tools/` is missing; running `fetch-tools.ps1` inside the worktree would write ~150 MB of FFmpeg/MediaMTX onto **C:**.
- **Fix:**
  - In `scripts/env.ps1`: set `RUSTUP_HOME=E:\Applications\Rust\rustup` and `CARGO_HOME=E:\Applications\Rust\cargo` if unset, prepend `$env:CARGO_HOME\bin` to `PATH`, and `throw` if `CARGO_TARGET_DIR`, `CARGO_HOME`, `RUSTUP_HOME`, `TMP`, or `TEMP` does not start with `E:\`.
  - Resolve `CAMDECK_TOOLS`: use existing `$env:CAMDECK_TOOLS` if set; else `<repo>\tools` if present; else `<parent of (git rev-parse --git-common-dir)>\tools` (which points to `E:\lethu\LETU\projects\camdeck\tools` from any worktree). Derive `FFMPEG_DIR=$env:CAMDECK_TOOLS\ffmpeg` and prepend `$env:FFMPEG_DIR\bin` to `PATH`.
  - In `scripts/fetch-tools.ps1`: resolve target dir on `E:` (main checkout's `tools/` or explicit `-OutDir`) and `throw` if the destination is not on `E:`.

### B2. FFmpeg n9.0.2 runtime DLL list omits `swresample-7.dll`, default features link extra DLLs eagerly, and `deny.toml` misses `ffmpeg-sys-next` WTFPL
- **Tasks:** T1 (Steps 2, 4, 5), T16 (`ffmpeg_check.rs`), T20 (`build.rs`)
- **Problem:**
  1. Verified with `llvm-objdump -p E:\lethu\LETU\projects\camdeck\tools\ffmpeg\bin\avcodec-63.dll`: `avcodec-63.dll` has a hard PE import on **`swresample-7.dll`** (in addition to `avutil-61.dll`). T1 Step 2 (line 173) and T20 `build.rs` (line 1386) state packaging ships *"exactly these four DLLs"* (`avcodec-63.dll`, `avformat-63.dll`, `avutil-61.dll`, `swscale-10.dll`). Omitting `swresample-7.dll` makes `LoadLibraryExW("avcodec-63.dll", LOAD_LIBRARY_SEARCH_APPLICATION_DIR)` and delay-load fail with `ERROR_MOD_NOT_FOUND` (126).
  2. Verified in cached `ffmpeg-next-9.1.0/Cargo.toml` and `ffmpeg-sys-next-9.1.1/Cargo.toml`: default features enable `avcodec`, `avdevice`, `avfilter`, `avformat`, `swresample`, `swscale`. Leaving default features enabled links `avdevice-63.dll`, `avfilter-12.dll`, and `swresample-7.dll` **eagerly** (outside `/DELAYLOAD`), defeating cold start and crashing startup when absent.
  3. `ffmpeg-sys-next` 9.1.1 is also licensed **`WTFPL`**. T1 Step 4 (line 181) exempts only `ffmpeg-next`, so `cargo deny check` fails immediately when `ffmpeg-sys-next` is added.
  4. T1 Step 5 (`scripts/check-deps.ps1`, line 187) runs `cargo tree -i ffmpeg-sys-next -e features`. In T1's skeleton crates, if `ffmpeg-sys-next` is not yet a dependency of `camdeck-media`, `cargo tree -i` exits non-zero (`did not match any packages`) and breaks T1 Step 8.
- **Fix:**
  - Depend on `ffmpeg-next = { version = "9.1", default-features = false, features = ["codec", "software-scaling"] }` and `ffmpeg-sys-next = { version = "9.1", default-features = false, features = ["avcodec", "swscale"] }` (retina handles RTSP demux, so `avformat`, `avdevice`, `avfilter` are not needed at all — this also avoids MSVC `LNK4199` on unused `/DELAYLOAD:avformat-63.dll`).
  - Ship and verify **`avcodec-63.dll`, `avutil-61.dll`, `swscale-10.dll`, and `swresample-7.dll`** (update T1 Step 2, T16 `ffmpeg_check.rs`, T20 `build.rs`, and `docs/architecture.md` §4.7). `/DELAYLOAD` the directly linked DLLs (`avcodec-63.dll`, `avutil-61.dll`, `swscale-10.dll`).
  - Add `ffmpeg-sys-next` alongside `ffmpeg-next` in `deny.toml` WTFPL exceptions.
  - Either declare `ffmpeg-sys-next` on `camdeck-media` in T1 (with `tools/ffmpeg` resolved via B1) or guard `check-deps.ps1` only after verifying `cargo metadata` contains `ffmpeg-sys-next`.

### B3. `eframe 0.37.0` breaks four assumptions in T1, T20, and T21
- **Tasks:** T1, T20 (`main.rs`, `single_instance.rs`), T21 (`gl_upload.rs`)
- **Problem** (verified directly in cached `eframe-0.37.0`, `egui_glow-0.37.0`, `egui-winit-0.37.0`, `winit-0.30.13`):
  1. **`wgpu` is in `eframe 0.37.0`'s `default` features** (`Cargo.toml` line 69). Without `default-features = false`, `camdeck-app` compiles in `wgpu` + `egui-wgpu` (and risks selecting wgpu at ~142 MB RAM, violating ADR-0001/0005). `deny.toml` also fails to ban `wgpu` / `egui-wgpu`.
  2. **`eframe 0.37.0` pins `glow = "0.17.0"`**, not `0.18.0` (as in `rust-stack.md`). Adding `glow = "0.18"` directly to `camdeck-app` causes a type mismatch with `eframe::Frame::gl()`.
  3. **`eframe::App` uses `fn ui(&mut self, ui: &mut egui::Ui, frame: &mut Frame)`** (not `update`), and **`eframe::Frame` does NOT expose `&mut egui_glow::Painter`** (nor `free_texture`/`replace_native_texture`). T21's `TileTexture::new(gl, painter: &mut egui_glow::Painter, w, h)` using `painter.register_native_texture` will not compile, and recreating a new native `glow::Texture` on every tile resize would leak GL textures in `egui_glow::Painter::textures`.
  4. **`eframe` + `egui-winit 0.37.0` cannot set a custom Win32 window class name (`CamDeck-<hash16>`).** `NativeOptions::window_builder` only exposes `egui::ViewportBuilder`, and `egui-winit-0.37.0/src/lib.rs:2377` only applies `app_id` on Linux Wayland. Every Windows winit window gets class `"Window Class"`, so T20's `FindWindowW("CamDeck-<hash16>", NULL)` will **never find an existing instance**.
- **Fix:**
  - Configure `eframe = { version = "0.37", default-features = false, features = ["glow", "accesskit", "default_fonts", "system_fonts", "clipboard", "links", "winit/default"] }` (keep `persistence` OFF so eframe never writes to `%APPDATA%` on C:). Add `wgpu` and `egui-wgpu` to `deny.toml` `[bans]`.
  - Use `eframe::glow` (re-export) rather than an independent `glow = "0.18"` dependency.
  - In T21 `gl_upload.rs`: change `TileTexture::new` to take `frame: &mut eframe::Frame` and call `frame.register_native_glow_texture(native_tex)` **once** per tile; on dimension change, keep the same `glow::Texture` handle and reallocate storage in place via `gl.tex_image_2d(...)` (and `gl.tex_sub_image_2d` when size is unchanged).
  - In T20 `single_instance.rs`: register a tiny hidden top-level Win32 window with class `CamDeck-<hash16>` in `single_instance.rs`'s `unsafe` module. It serves **both** purposes cleanly: (a) receives a custom `WM_APP` message from the second instance and calls `ShowWindow(SW_RESTORE)` + `SetForegroundWindow` on the stored main `HWND` (obtained via `frame.winit_window()` + `raw-window-handle`), and (b) receives `WM_POWERBROADCAST` / `PBT_APMRESUMEAUTOMATIC` directly (note: do not use `HWND_MESSAGE`, which does not receive broadcasts).

### B4. Task 20 cannot compile or run in Wave 3 (depends on Waves 2, 3, 4, and 5)
- **Tasks:** Wave schedule, T20 (`Depends on: T5, T6 and T7`)
- **Problem:** T20 is placed in Wave 3, but its specified modules directly depend on types from later or same-wave tasks:
  - `DeviceManager` and `choose_stream` from **T11** (Wave 2 — missing from `Depends on`)
  - `LanProvider` from **T14** (Wave 3 — same wave)
  - `ffmpeg_available` from **T16** (Wave 3 — same wave)
  - `TileHandle`, `TileView`, `StateKind` from **T17** (Wave 4 — one wave later)
  - `Hint` from **T10** (Wave 2 — missing from `Depends on`)
  - `BridgeProvider` from **T19** (Wave 5 — two waves later)
  - T20 Step 3 requires compiling and running `camdeck.exe` in Wave 3, which is impossible.
- **Fix:** Split T20 into:
  - **T20a (Wave 3, depends on T5, T6, T7, T10, T11):** `paths.rs`, `logging.rs`, `single_instance.rs`, `state.rs` (pure reducer using `StateKind`/`Hint` defined in T10), `i18n.rs`, `build.rs`, `tests/ui_smoke.rs`.
  - **T20b / merge into T21 (Wave 5/6, after T14, T16, T17, T19):** `wiring.rs` and full `main.rs` connecting `LanProvider`, `BridgeProvider`, `TileRunner`, `DeviceManager`, and `ffmpeg_available`.

### B5. `libkvazaar` segfaults (`0xC0000005`) in `tools/ffmpeg` n9.0.2, and `MediaMtx` binds conflicting default ports under parallel nextest
- **Tasks:** T16 (`tests/support/mod.rs`, `tests/media_rtsp.rs`), T17, T19, T24
- **Problem:**
  1. Verified live with `E:\lethu\LETU\projects\camdeck\tools\ffmpeg\bin\ffmpeg.exe`:
     - `libopenh264` at `2560x1440:rate=25` exits `0`.
     - `libkvazaar` **crashes with `0xC0000005` (`exit: -1073741819`)** at both `2560x1440` and `640x360`, even with `-kvazaar-params threads=1`!
     - `hevc_nvenc` at `2560x1440:rate=25` exits `0` on this machine's RTX 5070; `hevc_mf` fails with `80004005`.
  2. Verified in `E:\lethu\LETU\projects\camdeck\tools\mediamtx\mediamtx.yml` (v1.21.4): by default MediaMTX enables `rtmp: true` (`:1935`), `hls: true` (`:8888`), `webrtc: true` (`:8889/:8189`), `srt: true` (`:8890`), and `rtspTransports: [udp, multicast, tcp]` (`:8000/:8001`). T16 only overrides `rtspAddress`. Under `cargo nextest` (parallel processes), concurrent RTSP tests immediately fail with address-in-use on `:1935`/`:8888`/`:8000`.
  3. MediaMTX defaults `rtspAuthMethods: [basic]`, not `[digest]` (cameras use Digest). Also, for `rtsp_auth_with_reserved_chars` (`pass = "p@ss:w/rd%#1"`), if `authInternalUsers` removes anonymous publish, the FFmpeg publisher URL itself will break on raw `@ : / % #` unless escaped or publish is allowed anonymously from `127.0.0.1`.
- **Fix:**
  - For HEVC test streams: either commit a tiny (~30 KB) 1-second synthetic 2560×1440 HEVC `.mp4` fixture (generated once from `testsrc2` via `hevc_nvenc`) and publish with `ffmpeg -stream_loop -1 -re -i fixture.mp4 -c copy -rtsp_transport tcp -f rtsp ...` (works on **both** RTX 5070 and GPU-less CI with zero encode CPU!), or probe `hevc_nvenc` first and fall back/skip cleanly.
  - In `MediaMtx::start`'s generated `mediamtx.yml`: explicitly set `rtspTransports: [tcp]`, `rtmp: false`, `hls: false`, `webrtc: false`, `srt: false`, `api: false`, `metrics: false`, `pprof: false`, `playback: false`, and `rtspAuthMethods: [digest, basic]`. When `auth` is set, allow `publish` from `["127.0.0.1"]` with `user: any`, and require the configured `(user, pass)` for `read` (and pass `-rtsp_transport tcp` to the FFmpeg publisher).

### B6. Architecture crate-boundary violations and undefined cross-crate types (`CameraConfig`, `DecodeMode`, `AccountsConfigHandle`)
- **Tasks:** T2, T6, T11, T14, T17, T19
- **Problem:** `docs/architecture.md` §2 mandates that no lib crate depends on another lib crate (only `camdeck-core`). Three tasks violate this or reference undefined types:
  1. **T14 (line 990):** `LanProvider::load(cameras: &[CameraConfig])` — `CameraConfig` lives in `camdeck-config` (T6), which `camdeck-lan` cannot depend on.
  2. **T11 (line 785) & T17 (line 1163):** `select_path(cfg: DecodeMode, ...)` and `MediaRuntimeConfig { decode: DecodeMode }` — `DecodeMode` is defined in `camdeck-config` (T6, line 516), which `camdeck-media` cannot depend on.
  3. **T19 (line 1296):** `BridgeProvider::new(..., accounts: AccountsConfigHandle)` — `AccountsConfigHandle` is never defined anywhere in the plan, and `camdeck-bridge` cannot depend on `camdeck-config`.
- **Fix:**
  - Move `DecodeMode { Auto, Cpu }` into `camdeck-core` (T2) with `Serialize`/`Deserialize`/`Default`.
  - In T14: change `LanProvider::load` to take a `camdeck-core` or `camdeck-lan` struct (e.g. `pub struct LanDeviceConfig { pub id: DeviceId, pub spec: DeviceSpec, pub needs_secret: bool }`) mapped from `CameraConfig` in `camdeck-app::wiring`.
  - In T19: define a `pub trait BridgeAccountStore: Send + Sync` in `camdeck-bridge::host` (with `list`, `upsert`, `remove` over a `BridgeAccountMeta` struct), implemented in `camdeck-app` over `ConfigStore` and with an in-memory double in tests.

### B7. `jsonschema` default features pull `reqwest` + `rustls`, failing `cargo deny check`
- **Tasks:** T1 (Step 4), T12
- **Problem:** `deny.toml` bans `rustls`, `native-tls`, `openssl`, and `openssl-sys` across the workspace. In T12, `camdeck-bridge-testkit` adds `jsonschema`, whose default features enable `resolve-http` and `tls-aws-lc-rs`, transitively pulling `reqwest` and `rustls`. `cargo deny check` will fail.
- **Fix:** Specify `jsonschema = { version = "...", default-features = false }` in workspace `Cargo.toml` / `camdeck-bridge-testkit/Cargo.toml` (all schemas are embedded locally via `include_str!`, so HTTP resolution is unneeded). Also explicitly confirm `reqwest = { version = "0.13", default-features = false }` in `camdeck-lan` and verify `cargo deny check` passes with `diqwest 3.2.0` + `wiremock 0.6.5`.

### B8. `MediaClock` trait in Task 11 is not object-safe (`Arc<dyn MediaClock>` will not compile)
- **Tasks:** T11 (lines 792, 795)
- **Problem:** T11 defines `trait MediaClock { fn now(&self) -> Instant; async fn sleep(&self, d: Duration); }` and passes `clock: Arc<dyn MediaClock>` to `DeviceManager::new`. In Rust 1.100 (edition 2024), a trait containing a native `async fn` is **not `dyn`-compatible** (and also lacks `: Send + Sync`).
- **Fix:** Either drop `MediaClock` entirely and use `tokio::time::pause()` + `tokio::time::advance()` in tests (recommended; see m1), or change `sleep` to `fn sleep(&self, d: Duration) -> BoxFuture<'static, ()>` with `trait MediaClock: Send + Sync`.

### B9. Normative `camdeck-bridge/1` wire mismatches and `DeviceId` double-prefix bug
- **Tasks:** T3, T12, T17, T19
- **Problem:** Five direct contradictions with `docs/bridge-protocol.md` and `docs/architecture.md`:
  1. **Double-prefixed `DeviceId` (T19 lines 1299, 1323):** Test asserts `"bridge:fake:fake:CAM-0001"` because wire id `"fake:CAM-0001"` is passed as `vendor_id` into `DeviceId::bridge("fake", ...)`. Arch §3 (line 139) and bp §5 (line 156) require core id **`"bridge:fake:CAM-0001"`** (`BridgeProvider` validates the `<bridgeId>:` prefix and prepends `"bridge:"`, rejecting mismatched prefixes).
  2. **`account.credentialsUpdated` inverted & missing field (T3 line 350, T19 line 1314):** `CredentialsUpdated` omits `credentials: BTreeMap<String, SecretValue>` (bp §6.2), and T19 says it *"triggers re-reading the store"* instead of **writing** the refreshed credentials from the notification into `SecretStore` (under `bridge/<id>/<account>/<name>` or `bridge/<id>/<account>/<ref>`).
  3. **`SnapshotGetResult` wrong wire field name (T3 line 354):** `SnapshotGetResult { mime, data_base64 }` with `camelCase` serializes as `"dataBase64"`, violating bp §8 (`{ mime, data }` or `{ mime, url, auth? }`).
  4. **`$/fake.ptzState` missing `at: Timestamp` (T3 line 353):** bp §13 Check 9 mandates `{ deviceId, moving: bool, at: Timestamp }`; omitting `at` breaks schema validation (Check 2).
  5. **`stream.ended` notification missing (T3, T17, T19):** bp §7.2 marks `stream.ended` as `[v1]`, and Arch §4.9 requires moving the tile to `Reconnecting`. T3 omits the struct, T19 ignores it, and `SourceOpener` has no signal to notify `TileRunner`.
  6. **URL-with-userinfo error mismatch (T19 line 1303 vs bp §7.1 line 275):** T19 maps it to `Error::Protocol` (which Arch §7.1 maps to bridge crash path), whereas bp §7.1 says `Internal` + tile backoff retry.
- **Fix:** Align T3 structs (`CredentialsUpdated`, `SnapshotGetResult`, `FakePtzState`, `DevicesChanged`, `StreamEnded`, `WireDevice` metadata fields, `LoginStep::Complete.display_name`) 1:1 with `docs/bridge-protocol.md`; fix T19 prefix handling (`"bridge:" + wire_id` after verifying `wire_id.starts_with(&format!("{bridge_id}:"))`), `account.credentialsUpdated` store write, and `stream.ended` propagation (e.g., an optional `ended_rx` on `StreamSession` or `ProviderEvent::StreamEnded(SessionId)` subscribed by `TileRunner`); pick one rule for URL-with-userinfo and align bp §7.1 / T19.

---

## Majors

### M1. Parallel wave schedule has multiple shared-file collisions
- **Tasks:** Waves 2, 3, 6 (see Wave Audit table below)
- **Problem:** Several tasks marked parallel in the same wave must edit the exact same files:
  - **Wave 2:** T6 and T7 both modify `src/camdeck-config/src/lib.rs` (and `Cargo.toml`); T10 and T11 both modify `src/camdeck-media/src/lib.rs`.
  - **Wave 3:** T12 and T16 both modify `tests/support/mod.rs` (and T13 uses `support::bin_path` from T12 and modifies `camdeck-bridge-testkit`'s fake bridge); T14 and T15 both modify `src/camdeck-lan/src/lib.rs` (and `Cargo.toml`); T20 cannot be in Wave 3 at all (B4).
  - **Wave 6:** T22 and T23 both modify `src/camdeck-app/src/ui/mod.rs`, `src/camdeck-app/src/wiring.rs`, and `src/camdeck-app/src/state.rs`.
- **Fix:** Either (a) pre-declare module declarations and all workspace dependencies in T1 (`lib.rs` skeletons + `support::bin_path` in T1, all 7 fake-bridge flags including `--print-env` and `--stderr-flood` in T8), or (b) sequence colliding pairs into separate waves as proposed in the Wave Audit section below.

### M2. `Pipeline::start` takes `DecodePath` before RTSP `DESCRIBE`, and shadow-slot swap has no hand-off API
- **Tasks:** T16 (`pipeline/mod.rs`), T17 (`runner.rs`)
- **Problem:**
  1. `Pipeline::start` (line 1078) accepts `path: DecodePath`, yet `select_path` (T11, Arch §4.2) requires `(codec, profile, w, h)` which are unknown until `demux.rs` completes RTSP `DESCRIBE` and inspects SDP/SPS.
  2. T17 (line 1167) says `StartRefresh` *"opens a second pipeline into a shadow slot. On its `FirstFrame` it swaps the slots"*. Because `camdeck-app` holds the original `Arc<FrameSlot>`, the shadow pipeline cannot swap `Arc` pointers in the UI without a `PipelineHandle::attach_slot(Arc<FrameSlot>)` / `detach_slot()` method (or a shared `Arc<Mutex<Option<Arc<FrameSlot>>>>` sink).
- **Fix:** Pass `decode_mode: DecodeMode` (plus `env_cpu: bool`) into `Pipeline::start`, evaluate `select_path` inside `pipeline` after `DESCRIBE`/SPS, and add `PipelineHandle::set_slot(Option<Arc<FrameSlot>>)` so `CommitRefresh` detaches the old pipeline, attaches the main slot to the new pipeline, and copies the shadow frame into the main slot atomically.

### M3. `TileHandle::snapshot` cannot call device-side `Snapshot`, and `decode_hw.rs` full-res JPEG path is underspecified
- **Tasks:** T16 (`decode_hw.rs`), T17 (`runner.rs`, `snapshot.rs`)
- **Problem:**
  1. T17 `snapshot.rs` (line 1179) requires calling device-side snapshot first when `caps.snapshot.device_side`, falling back to frame snapshot with 1 WARN. However, `TileRunner::spawn` (line 1162) receives only `SourceOpener`, never `Option<Arc<dyn Snapshot>>` or `Capabilities`, and `TileHandle::snapshot` (line 1173) is synchronous while `Snapshot::snapshot` and `last_frame_jpeg` are async.
  2. On the D3D11VA hardware path (`decode_hw.rs`), holding the last decoded GPU `AVFrame` consumes a finite decoder surface from FFmpeg's pool, and software `mjpeg` encoding requires `av_hwframe_transfer_data` → `sws_scale` (handling both NV12 and 10-bit P010 → `AV_PIX_FMT_YUVJ420P` or `AVCOL_RANGE_JPEG`). None of this is specified in T16.
- **Fix:** Make `TileHandle::snapshot` `async fn` and pass `device_snapshot: Option<Arc<dyn Snapshot>>` (or orchestrate device-side fallback in `camdeck-app::ui::snapshot` and have `TileHandle` expose `async fn frame_snapshot(&self, name: &str, dir: &Path)`). In T16 `decode_hw.rs`, document copying the latest frame via `av_frame_ref` (accounting for +1 in `extra_hw_frames`) and on-demand `av_hwframe_transfer_data` + `swscale` to `YUVJ420P` + FFmpeg `mjpeg` Q=90 on the decoder thread.

### M4. `keyring 4.2.0` uses `keyring-core` + `windows-native-keyring-store` with a different default target name
- **Tasks:** T7 (`keyring_store.rs`)
- **Problem:** In the `keyring 4.x` ecosystem, `keyring` is primarily a wrapper/CLI; Windows native storage is `keyring-core` + `windows-native-keyring-store`. By default `windows-native-keyring-store` formats target names as `<user>.<service>`, **not** `camdeck/<ref>`, and its `search` default feature pulls in `regex`. T7's `KeyringSecretStore::new() -> Self` also does not account for `Store::new()` returning `Result`.
- **Fix:** Depend directly on `keyring-core` + `windows-native-keyring-store = { version = "...", default-features = false }`, instantiate `windows_native_keyring_store::Store::new()` (storing `Result<Store, String>` inside `KeyringSecretStore` so `new()` stays infallible and maps init errors to `SecretError::Unavailable`), and pass the explicit `target` modifier (`"target" => format!("camdeck/{}", r.0)`) so Windows Credential Manager entries have exact target `camdeck/lan/<uuid>` and `camdeck/bridge/<id>/<account>/<name>`.

### M5. `env!("CARGO_BIN_EXE_...")` fails to compile in `camdeck-tests`, and filtered nextest does not build testkit binaries
- **Tasks:** T12 (Step 1–2, lines 868, 877–878), T13 (Step 2), T18 (Step 2)
- **Problem:** `env!("CARGO_BIN_EXE_camdeck-bridge-conformance")` is only set by Cargo for integration tests inside the **same** package (`camdeck-bridge-testkit`), not inside `camdeck-tests`. Furthermore, running `cargo nextest run -p camdeck-tests bridge_conformance` does **not** compile `camdeck-bridge-testkit`'s binaries, and hardcoding `debug/<name>.exe` in `support::bin_path` breaks `--release` runs.
- **Fix:** Move `bridge_conformance.rs` into `src/camdeck-bridge-testkit/tests/` (where Cargo builds both bins automatically and provides `CARGO_BIN_EXE_*`), and for `camdeck-tests` (`bridge_host.rs`, `bridge_media.rs`, `sentinel.rs`, `perf.rs`), run `cargo build -p camdeck-bridge-testkit` (and `-p camdeck-app`) before filtered nextest runs and resolve `<target>/<profile>/<name>.exe` via `std::env::current_exe().parent().parent()` instead of hardcoding `debug/`.

### M6. LAN ONVIF PTZ stops moving after 1 second while held
- **Tasks:** T14 (`onvif/ptz.rs`), T19 (`host/provider.rs`), T22 (`ui/ptz.rs`)
- **Problem:** Design spec §6.3 requires ContinuousMove to be *"repeated while held, with a timeout as the safety net"*. T22 (line 1472) says *"held presses rely on the provider's re-send or the ONVIF timeout"*. T19 implements a 500 ms `PtzHold` repeat task for `BridgeDevice`, but T14 (`LanDevice`) has **no** repeat loop — so holding Pan/Tilt on an H8c stops after 1 s.
- **Fix:** Move the 500 ms hold-repeat timer into **one** place — `ui::ptz` (calling `continuous_move(v, Duration::from_secs(1))` every 500 ms while held, then `stop()` on release) — and remove the duplicate `PtzHold` task from `BridgeDevice`. Keep T14's per-device mpsc coalesce/stop-supersedes queue so rapid UI repeats never back up behind a slow camera.

### M7. `corrupt_file_backed_up_keep_three` will fail due to 1-second timestamp collision; `ConfigStore` API & `read_only` guard incomplete
- **Tasks:** T6 (`store.rs`)
- **Problem:**
  1. T6 (line 549, 561) names backups `config.toml.bak-YYYYMMDD-HHMMSS` and tests 4 consecutive `open()` calls in one unit test expecting 3 `.bak-*` files. All 4 calls run within the same second, overwriting one filename so only 1 file exists and the test fails.
  2. `ConfigStore::open(dir: &DataDir) -> LoadOutcome<Config>` (line 522) does not return `ConfigStore` itself (needed for `save_config(&self, ...)`).
  3. Opening a newer-version config sets `read_only = true`, but `save_config` has no specified guard/test preventing accidental overwrite of a newer config file.
- **Fix:** On backup filename collision, append `-2`, `-3`, ... (or include milliseconds `YYYYMMDD-HHMMSSmmm`) and prune oldest beyond 3. Clarify `ConfigStore::new(dir: DataDir)` with `load_config(&self) -> LoadOutcome<Config>`, `save_config(&self, &Config) -> io::Result<()>`, `load_layout`, `save_layout`, and refuse/error (or require explicit force) when `read_only` is set.

### M8. Missing spec items: Vietnamese font setup, LGPL/WTFPL notices, Studio default search paths, and `import-done.toml` schema
- **Tasks:** T1, T4, T6, T20, T23
- **Problem:**
  1. **Vietnamese glyphs (Arch §4.6 line 469):** Default egui fonts lack Vietnamese diacritics (`Cổng trước`, `Đang kết nối lại`, `Nhập lại mật khẩu`). No task configures `Segoe UI` or verifies `eframe`'s `system_fonts` fallback renders Vietnamese text.
  2. **LGPL & WTFPL notices (Design Spec §9 line 116, ADR-0001, `rust-stack.md` line 242):** No task creates `THIRD_PARTY_NOTICES.md` or copies FFmpeg's `LICENSE.txt` alongside packaged DLLs.
  3. **Studio profile location (T4 line 420, T23 line 1513):** *"the default Studio data location"* is never defined (e.g. `E:\Applications\Ezviz Studio` vs `%ProgramFiles(x86)%\Ezviz Studio` vs `%ProgramData%` / `%USERPROFILE%`).
  4. **`import-done.toml` (T6, T23):** `DataDir::import_done()` exists in T6, but no task defines its serde struct/read/write helper before T23.
- **Fix:** Add `system_fonts` (or explicit `Segoe UI` fallback) + a manual Vietnamese-glyph verification bullet in T20/T21; add `THIRD_PARTY_NOTICES.md` + FFmpeg LGPL notice check to T1/T24; specify exact read-only search roots for `find_studio_profile` in T4/T23; add `ImportDone` struct + `read_import_done`/`write_import_done` to `camdeck-config` (T6 or T4).

### M9. Cargo rejects `[lints] workspace = true` combined with local lint overrides
- **Tasks:** T1 (Step 3, lines 177–179)
- **Problem:** T1 sets `[workspace.lints.rust] unsafe_code = "forbid"` and instructs `camdeck-media`, `camdeck-app`, and `camdeck-bridge` to *"override `unsafe_code = "deny"` in their own `[lints]`"*. Cargo does not allow mixing `workspace = true` with local keys under `[lints]` in the same crate manifest.
- **Fix:** Either (a) keep `[workspace.lints.clippy] all = "warn"` only and put `#![forbid(unsafe_code)]` vs `#![deny(unsafe_code)]` at each crate root (`lib.rs`/`main.rs`), or (b) omit `workspace = true` in the 3 exception crates and repeat `clippy.all = "warn"` locally in their `[lints]` table.

### M10. Missing critical failure-mode tests across crates
- **Tasks:** T3, T6, T10, T13, T14, T17, T18, T19, T24
- **Missing tests & fixes:**
  1. **T3 (`framing.rs`):** Truncated body EOF (`Content-Length: 100\r\n\r\nabc` + EOF) must return `Err(FrameError::Io)`, not `Ok(None)`.
  2. **T10 (`session.rs`):** Add tests for: (a) `OpenErr(NotSupported)` / `MediaError::Unsupported` / `FfmpegMissing` do **not** spin in `Reconnecting`; (b) `Live + ProviderDown` **stays `Live`** (Arch §4.9); (c) `Hidden` then `Visible` within `< 10 s` stays `Live` without closing; (d) `DeviceLost` during `Opening`/`Refreshing`.
  3. **T13 (`job.rs`, `rpc.rs`, `manifest.rs`):** Use `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` (listing only the 3 stdio handles) alongside `PROC_THREAD_ATTRIBUTE_JOB_LIST` so concurrent test threads cannot leak inherited pipe handles and break Check 12 EOF detection; add unit tests for inbound bridge request → `-32601`, `memory_limit_mb > 256` rejection, and invalid manifest `id`.
  4. **T14 (`onvif`):** Test `GetSystemDateAndTime` failure (404/fault) falling back to clock offset `0` rather than failing device probe; test `GetProfiles` with 1 profile (`has_sub == false`).
  5. **T17 (`snapshot.rs`):** Add test for device-side `Snapshot::snapshot()` failing → logs 1 WARN and falls back to frame JPEG; test Windows reserved names (`CON`, `NUL`) and all-punctuation camera names (`???`) in `snapshot_file_name`.
  6. **T18 (`supervisor.rs`):** Add test for `shutdown()` force-killing a hung bridge after 3 s.
  7. **T19 (`BridgeProvider`):** Add tests for: wire `DeviceId` with wrong `<bridgeId>:` prefix rejected; `LoginStep::DisplayAndWait` → sends `login.cancel` and returns `Err(NotSupported)`; `account.credentialsUpdated` (with and without `ref`) writes to `SecretStore`.
  8. **T23 (`ui::settings`):** Test `accept_dir` rejects lowercase `c:\...`, `\\?\C:\...`, and relative paths resolving onto `C:`.
  9. **T24 (`tests/sentinel.rs`):** Explicitly initialize `logging::init(&data_dir, Some("debug"))` and **drop the `WorkerGuard` before grepping** (otherwise buffered async log lines cause a false pass); keep `MediaMtx`'s `mediamtx.yml` in a separate temp dir **outside** `CAMDECK_HOME`; also drive the Studio importer (T4 fixture) through the sentinel check.

---

## Minors

### m1. Over-engineering: bespoke async clock traits and phantom files
- **Tasks:** T11 (`MediaClock`/`FakeClock`), T15 (`ImportedCameraKey`), T16 (`pipeline/pool.rs`), T18 (`Clock`/`ManualClock`)
- **Problem:**
  1. `DeviceManager` (T11) and `Supervisor` (T18) both run on `tokio`, yet introduce two separate `dyn Clock` traits and manual clock implementations instead of using `tokio::time::pause()` + `tokio::time::advance()` in `#[tokio::test]` (with `tokio`'s `test-util` dev-feature).
  2. `src/camdeck-media/src/pipeline/pool.rs` is listed in the file tree and T16 `Files:`, but `BufPool`/`PooledBuf` already live in `camdeck-core/src/frame.rs` (T5) and `pool.rs` is never referenced in T16 `Interfaces`.
  3. T15 defines a throwaway `ImportedCameraKey { serial }` struct where `&[&str]` suffices.
- **Fix:** Replace `MediaClock` and `Clock` with `tokio::time` (`pause()` in tests, injecting only a small `rand_unit` closure or fixed seed for jitter tests); remove `pipeline/pool.rs`; change `match_serials` to take `&[&str]` (case-insensitive, trimmed).

### m2. Core type gaps, serde pitfalls, and local name collisions
- **Tasks:** T2, T9, T13, T14
- **Problem:**
  1. **T2:** `EventKind` (in `EventCaps`, Arch §3 line 174) and `HttpKind` (in `SourceDescriptor::Http`, Arch §3 line 218) are referenced but never defined.
  2. **T2 (line 315):** `#[derive(Serialize, Deserialize)]` on `StreamId { Main, Sub, Other(Arc<str>) }` serializes `Other("x")` as `{"Other":"x"}`, not `"x"`; requires a custom `Serialize`/`Deserialize` impl + unit test.
  3. **T2 (line 260, 309):** Using `url::Url::query_pairs_mut` to write `"[REDACTED]"` percent-encodes it to `%5BREDACTED%5D`, failing the test `s.contains("token=[REDACTED]")`. Format the redacted query string directly.
  4. **T2 (line 238, 285):** Doc says `unit_random` is in `0..1`, while the test passes `1.0` (`0.0..=1.0`).
  5. **T9 (line 687):** `presets::Preset` (URL preset) collides with `camdeck_core::Preset` (PTZ preset) in `parse_presets(&[u8]) -> Vec<Preset>`. Rename the URL template struct to `UrlPreset`.
  6. **T9 (line 689) vs T14 (line 1003):** T9 says an `https` XAddr maps to `Error::NotSupported` *"carrying the hint 'use HTTP' in a `Vendor` message"* (contradictory variants). Use `Error::NotSupported { capability: CapabilityKind::Live }` consistently.
  7. **T13 (line 920):** `-32601` has no `data.capability`, so `map_rpc_error` needs a default or `Option<CapabilityKind>` on `Error::NotSupported`.
- **Fix:** Define `EventKind` and `HttpKind` (or placeholder enums), specify custom `StreamId` serde, rename `presets::UrlPreset`, and clarify `Error::NotSupported` for `-32601` and `https` XAddrs.

### m3. Competing main/sub stream switch triggers
- **Tasks:** T20 (`state.rs`, line 1398), T21 (`ui/grid.rs`, line 1437)
- **Problem:** Both `AppState::update` (on `Msg::SetGrid`, which lacks physical pixel height, `sub_h`, `DecodePath`, and `has_sub`) and `ui::grid` (`StreamChooser`, which has all of them) trigger stream switches.
- **Fix:** Make `ui::grid` (`StreamChooser` fed physical tile height + `LayoutKind` + `DecodePath` + `has_sub`) the single owner of `SwitchStream` decisions, emitting `Msg::StreamChosen(DeviceId, StreamId)` → `Effect::SwitchStream` (or store tile metrics in `AppState`).

### m4. Plan hygiene, missing `Files:` entries, and CI check gaps
- **Tasks:** T1, T3, T6, T8, T12, T18, T19, T21, T24
- **Items:**
  - **T1:** `rust-toolchain.toml` is listed in `Files:` with no Step specifying its contents (pin `channel = "1.100.0"` or `"stable"` to match installed toolchain); add `cargo check -p camdeck-bridge --no-default-features` and `cargo test/nextest` for `proto` to `scripts/check.ps1`; use `pwsh -NoProfile -File scripts/check.ps1` (or ensure PowerShell 5.1 syntax compatibility); add `Modify: docs/architecture.md` to T1 `Files:`.
  - **T3:** Add `tokio-test` as a dev-dependency of `camdeck-bridge` (or use `tokio::io::duplex`), and pin `schemars = "1"` so generated schema is JSON Schema 2020-12 per `docs/bridge-protocol.md` line 7.
  - **T6:** Update `docs/architecture.md` §6.1 and `docs/adr/0008-config-format-toml.md` if deviating from `ReplaceFileW` to `std::fs::rename` (not only a commit note).
  - **T8 / T13 / T18:** Move `--print-env` and `--stderr-flood` flags into T8 so T13 and T18 don't modify `camdeck-bridge-testkit`.
  - **T12:** Check 5 says *"account prefix"* (line 855) instead of **`<bridgeId>:` prefix** (bp §13 Check 5); Check 9 says *"500 ms move"* (line 859) instead of **`timeoutMs: 1000`** (bp §13 Check 9).
  - **Omitted `Files:` modifications:** T4 (`src/camdeck-config/src/lib.rs`), T5 (`src/camdeck-core/src/lib.rs`), T7 (`src/camdeck-config/src/lib.rs`), T9 (`src/camdeck-lan/src/lib.rs`), T10 & T11 (`src/camdeck-media/src/lib.rs`), T14 & T15 (`src/camdeck-lan/src/lib.rs`), T18 (`src/camdeck-bridge/src/host/mod.rs`), T19 (`tests/bridge_host.rs`, `host/mod.rs`), T21 (`scripts/dev-mtx.ps1`), T22 & T23 (`ui/mod.rs`, `wiring.rs`, `state.rs`), T24 (`src/camdeck-app/src/main.rs`).
  - **Global Constraints vs Task Step 4:** Remind executors in every task to dot-source `scripts/env.ps1` before running `cargo nextest` and to run `scripts/check.ps1` before committing.

---

## Dependency Waves Audit (W0–W7)

| Wave | Plan tasks | Truly independent? | Shared files / hidden dependency issues |
|---|---|---|---|
| **W0** | T1 | Yes (solo) | Needs `RUSTUP_HOME`/`CARGO_HOME` + worktree `tools/` (B1), `ffmpeg-sys-next` WTFPL (B2), `[lints]` fix (M9), and pre-declared deps/modules to unblock later waves. |
| **W1** | T2, T3, T4 | **Almost** | Production modules are disjoint (`core`, `bridge::proto`, `config::import`), **but** all three edit `Cargo.toml`/`Cargo.lock` unless T1 pre-declares workspace/crate deps (`schemars`, `tokio-test`, `quick-xml`, etc.). T4 also touches `camdeck-config/src/lib.rs`. |
| **W2** | T5, T6, T7, T8, T9, T10, T11 | **No** | **Collisions:** T6 & T7 share `camdeck-config/src/lib.rs` (+ `Cargo.toml`); T10 & T11 share `camdeck-media/src/lib.rs`. **Hidden dep:** T11 uses `DecodeMode` from T6 (fix: move to T2). |
| **W3** | T12, T13, T14, T15, T16, T20 | **No (broken)** | **Blocker:** T20 depends on T10, T11, T14, T16, **T17 (W4)**, and **T19 (W5)** — cannot compile in W3. **Collisions:** T12 & T16 share `tests/support/mod.rs`; T13 uses `support::bin_path` (T12) and edits `camdeck-bridge-testkit` (shared with T12); T14 & T15 share `camdeck-lan/src/lib.rs` (+ `Cargo.toml`). **Hidden dep:** T14 uses `CameraConfig` from T6 (fix: decouple per B6). |
| **W4** | T17, T18 | **Yes** | Disjoint crates (`camdeck-media` vs `camdeck-bridge`), provided `--stderr-flood` moves to T8 (otherwise T18 touches `camdeck-bridge-testkit`). |
| **W5** | T19, T21 | **No** | T19 implicitly depends on T17 (`TileRunner` in `tests/bridge_media.rs`) and T16 (`MediaMtx`); T21's `wiring.rs` already references `BridgeProvider` (T19) via T20. |
| **W6** | T22, T23 | **No** | **Collisions:** Both T22 and T23 must modify `camdeck-app/src/ui/mod.rs`, `wiring.rs`, and `state.rs` (T23 also omits T21 from `Depends on`). |
| **W7** | T24 | Yes (solo) | Also modifies `camdeck-app/src/main.rs` for `--perf-report`. |

### Recommended Collision-Free Wave Schedule
Assume T1 pre-declares all workspace/crate `Cargo.toml` deps and `support::bin_path`, T2 owns `DecodeMode`, and T8 owns all 7 fake-bridge CLI flags:

- **W0:** T1
- **W1:** T2, T3, T4 *(disjoint crates: `core`, `bridge`, `config`)*
- **W2:** T5 (`core`), T6 (`config`), T8 (`testkit`), T9 (`lan`), T10 (`media`) *(1 task per crate — zero shared files)*
- **W3:** T7 (`config`), T11 (`media`), T12 (`testkit` conformance), T13 (`bridge::host`), T14 (`lan` ONVIF/provider) *(1 task per crate — zero shared files)*
- **W4:** T15 (`lan` discovery), T16 (`media` pipeline + `MediaMtx` in `tests/support/mod.rs`), T18 (`bridge` supervisor), T20a (`app` shell/logging/single-instance/pure `AppState`/`i18n`, no provider wiring yet) *(1 task per crate)*
- **W5:** T17 (`media` runner/snapshot/device-loss), T19 (`bridge` `BridgeProvider` — move `bridge_media.rs` to W6 or after T17) *(or put T17 in W5 and T19 in W6 if `bridge_media.rs` stays in T19)*
- **W6:** T20b+T21 (`app` `wiring.rs` + grid + GL upload)
- **W7:** T22 (`app` PTZ + snapshot UI) → **W8:** T23 (`app` settings/add/import/bridges UI) *(or keep T22 & T23 parallel only if `ui/mod.rs` stubs and `wiring.rs` hooks are pre-split in T21)*
- **W9:** T24 (`perf.rs`, `sentinel.rs`, `perf.rs` integration)
