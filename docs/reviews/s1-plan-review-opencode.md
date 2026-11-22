# Spike S1 Implementation Plan Review — opencode

- **Reviewer:** `opencode` (dispatched worker, independent review as executing engineer)
- **Date:** 2026-11-22
- **Scope:** `docs/superpowers/plans/2026-11-22-s1-spike.md`
- **Reference Docs:** `docs/superpowers/specs/2026-11-22-camdeck-design.md`, `docs/architecture.md`, `docs/recon/rust-stack.md`, `docs/adr/0001`–`0011`
- **Target Machine:** Windows 11 x64, Rust 1.100.0 MSVC, FFmpeg `n9.0.2` LGPL shared (`tools/ffmpeg`), MediaMTX v1.21.4 (`tools/mediamtx`), NVIDIA GeForce RTX 5070

---

## Executive Summary

The Spike S1 plan is exceptionally thorough and well structured: it isolates the decode/render perf gate into a standalone throwaway crate (`spikes/s1`), implements the exact ADR-0005 go/no-go table, strictly obeys data storage and secret rules, and defines unambiguous step-by-step TDD workflows.

However, dry-running the commands and checking crate signatures against this machine revealed **1 Blocker**, **4 Majors**, and **5 Minors**. Most critically, `libkvazaar` segfaults (`0xC0000005`) in the pinned FFmpeg build when encoding test media, and `windows` crate features omit `Win32_Graphics_Direct3D10`, preventing compilation of D3D11 multithread protection. Concrete fixes are detailed below.

---

## Detailed Findings

### Finding 1 [BLOCKER] — Task 1: `make-media.ps1` H.265 generation crashes (`0xC0000005`) and has invalid kvazaar parameters
- **Task:** Task 1, Step 2 (lines 119–123).
- **Issue:**
  The plan specifies generating test media using:
  ```powershell
  ffmpeg -c:v libkvazaar -b:v 4M -kvazaar-params "preset=veryfast,period=30"
  ```
  On this machine, this fails catastrophically for two reasons:
  1. `period=30` is rejected by kvazaar (`Input error: intra period (30) not a multiple of B-gop length (16)`).
  2. Even with `period=32` or `threads=1`, `libkvazaar` crashes immediately upon encoding the first frame with an access violation / segmentation fault (`STATUS_ACCESS_VIOLATION`, exit code `-1073741819` / `0xC0000005`) in the pinned `n9.0.2` FFmpeg build.
  This completely blocks the generation of `$S1_DIR/media/s1-h265.mp4` and all downstream H.265 tests.
- **Fix:**
  The dev machine has an NVIDIA GeForce RTX 5070. The pinned FFmpeg build includes `hevc_nvenc`, which encodes 2560×1440 15fps H.265 cleanly at >10× real-time speed.
  Change `make-media.ps1` to prefer `hevc_nvenc` with fallback to `hevc_d3d12va` or `libkvazaar`:
  ```powershell
  ffmpeg -y -f lavfi -i "testsrc2=size=2560x1440:rate=15" -t 30 -c:v hevc_nvenc -b:v 4M -g 30 -movflags +faststart "$S1_DIR/media/s1-h265.mp4"
  ```

---

### Finding 2 [MAJOR] — Task 1: `windows` crate features omit `Win32_Graphics_Direct3D10`, breaking Task 5 build
- **Task:** Task 1, Step 1 (lines 108–109) & Task 5, Step 3 (line 290).
- **Issue:**
  Task 1 specifies `windows` features as:
  `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_System_ProcessStatus`, `Win32_System_Threading`, `Win32_Foundation`.
  Task 5 step 2 requires: `Call ID3D10Multithread::SetMultithreadProtected(TRUE)`.
  In `windows` 0.62.2, `ID3D10Multithread` is in `windows::Win32::Graphics::Direct3D10::ID3D10Multithread`, which is gated behind the `Win32_Graphics_Direct3D10` feature. Without it, Task 5 fails compilation (`error[E0433]: cannot find Direct3D10 in Graphics`).
- **Fix:**
  Add `"Win32_Graphics_Direct3D10"` to the `windows` crate feature list in `spikes/s1/Cargo.toml`.

---

### Finding 3 [MAJOR] — Task 1 & Task 3: MediaMTX v1.21.4 starts MoQ by default, generating untracked certs on C: and port-conflicting across concurrent tests
- **Task:** Task 1, Step 4 (lines 127–130) & Task 3, `tests/common/mod.rs` (lines 207–212).
- **Issue:**
  1. `mediamtx-s1.yml` disables rtmp, hls, webrtc, srt, etc., but does not set `moq: no`. MediaMTX v1.21.4 has MoQ enabled by default on ports 8892/8893 and automatically generates `auto.key` and `auto.crt` in the current working directory (on C: in the worktree), violating AGENTS.md rule "Nothing the spike writes goes on C:".
  2. In Task 3, `tests/common/mod.rs` starts `mediamtx.exe` setting only `MTX_RTSPADDRESS=:<port>` without passing a config file. When `cargo nextest` runs integration tests in parallel (`rtsp_mediamtx.rs`, `decode_cpu.rs`, `decode_hw.rs`), the second MediaMTX instance crashes immediately with:
  `ERR listen udp :8000: bind: Only one usage of each socket address is normally permitted` because default RTSP UDP listeners (8000/8001), RTMP (1935), HLS (8888), WebRTC (8889), and MoQ (8892) are already bound by the first instance.
- **Fix:**
  1. In `mediamtx-s1.yml`, add `moq: no`.
  2. In `tests/common/mod.rs`, ensure `MediaMtx::start` passes `mediamtx-s1.yml` explicitly, or sets `MTX_RTSPTRANSPORTS=[tcp]`, `MTX_RTMP=no`, `MTX_HLS=no`, `MTX_WEBRTC=no`, `MTX_SRT=no`, `MTX_MOQ=no`.

---

### Finding 4 [MAJOR] — Task 8: `eframe::App` in 0.37.0 uses `ui(&mut self, ui, frame)`, not `update(&mut self, ctx, frame)`
- **Task:** Task 8 (lines 418–419).
- **Issue:**
  Line 418 states: "`time_to_first_window_ms` = `ms_since_process_creation()` at the first `update`."
  In `eframe` 0.37.0, the `eframe::App` trait does not have an `update` method; the required trait method is `fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame)`. Writing `fn update(...)` causes compilation errors `E0407` (method `update` not a member) and `E0046` (missing `ui`).
- **Fix:**
  Update Task 8 instructions to state that `time_to_first_window_ms` is recorded on the first invocation of `App::ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame)`.

---

### Finding 5 [MAJOR] — Task 3 & Task 1: Missing `futures-util` dependency for retina stream polling
- **Task:** Task 1, Step 1 (lines 106–110) & Task 3, Step 4 (lines 223–228).
- **Issue:**
  Task 3 requires polling `retina::client::Demuxed` in `pump`. `Demuxed` implements `futures_core::Stream`. Calling `.next().await` requires the `StreamExt` trait from `futures-util`. `futures-util` is not declared in `spikes/s1/Cargo.toml`.
  Additionally, `retina` defaults to 4-byte length-prefixed NALs (`Framing::FourByteLength`), whereas FFmpeg Annex B demuxing expects Annex B start codes (`Framing::AnnexB`).
- **Fix:**
  Add `futures-util = "0.3"` to `spikes/s1/Cargo.toml`. In Task 3, configure retina setup options with `SetupOptions::default().transport(Transport::Tcp(Default::default())).frame_format(retina::codec::FrameFormat::SIMPLE)`.

---

### Finding 6 [MINOR] — Task 6: Direct3D11 staging texture `Map` RowPitch may exceed 3840 bytes
- **Task:** Task 6, Step 3 (line 327).
- **Issue:**
  The plan says: "Map(READ) -> copy 540 rows of 3840 bytes into the `PooledBuf` -> Unmap."
  When mapping a staging texture with `ID3D11DeviceContext::Map`, `D3D11_MAPPED_SUBRESOURCE::RowPitch` is aligned by the driver and is often 4096 bytes (or another multiple of 256), not 3840. If an implementer copies contiguously or strides the source by 3840, memory read corruption occurs.
- **Fix:**
  Clarify in Task 6 Step 3 that the row copy must stride the source pointer by `mapped.RowPitch as usize`:
  `for y in 0..540 { copy_nonoverlapping(src.add(y * mapped.RowPitch as usize), dst.add(y * 3840), 3840); }`.

---

### Finding 7 [MINOR] — Task 3: `tools_dir()` fallback in worktrees
- **Task:** Task 3, Interfaces (`tests/common/mod.rs`, line 208).
- **Issue:**
  `tests/common/mod.rs` defines `tools_dir() -> Option<PathBuf>` as `CAMDECK_TOOLS`, else `<manifest>/../../tools`.
  In a git worktree, `<manifest>/../../tools` is `<worktree>/tools`, which is git-ignored and only exists in the primary checkout (`E:\lethu\LETU\projects\camdeck\tools`). If tests run without `CAMDECK_TOOLS` exported in the shell, tests skip unexpectedly.
- **Fix:**
  Update `tools_dir()` to check `CAMDECK_TOOLS`, then `E:\lethu\LETU\projects\camdeck\tools`, then `<manifest>/../../tools`.

---

### Finding 8 [MINOR] — Task 11: Location of `s1.exe` in `measure.ps1`
- **Task:** Task 11, Step 1 (line 520).
- **Issue:**
  The plan states `measure.ps1` "runs `s1.exe` (release build)".
  Because `CARGO_TARGET_DIR` is set to `E:\Applications\CargoTarget\camdeck\<worktree>`, `s1.exe` is not located in `spikes/s1/target/release/s1.exe`.
- **Fix:**
  Specify that `measure.ps1` runs `cargo run --release -- run ...` or resolves `$env:CARGO_TARGET_DIR\release\s1.exe`.

---

### Finding 9 [MINOR] — Task 11: `embed-manifest` dependency version for allocator knob
- **Task:** Task 11, Step 4 (lines 523–524).
- **Issue:**
  Task 11 Step 4 introduces `embed-manifest` in `build.rs` if level 3 hw exceeds 80 MB, but `embed-manifest` is not declared or version-pinned in `Cargo.toml`.
- **Fix:**
  Declare `embed-manifest = { version = "1.4", optional = true }` under `[build-dependencies]` in `Cargo.toml` in Task 1.

---

### Finding 10 [MINOR] — Task 8: `run_ui` capturing report across `run_native` boundary
- **Task:** Task 8, Interfaces (lines 401–402, 423).
- **Issue:**
  `eframe::run_native` blocks and returns `Result<(), eframe::Error>` when the window is closed. To return `RunReport` from `run_ui`, `MyApp` must store the report into an `Arc<Mutex<Option<RunReport>>>` initialized before calling `run_native`.
- **Fix:**
  Document explicitly that `run_ui` initializes an `Arc<Mutex<Option<RunReport>>>` shared with `MyApp` and extracts the report upon return from `run_native`.

---

## Check Criteria Summary Matrix

| Criterion | Status | Notes |
|---|---|---|
| (1) Spec requirements covered | **PASS** | G1 (<80 MB), 2K streams, D3D11VA + VideoProcessor + staging readback, CPU swscale fallback, knobs 0–3, go/no-go table. |
| (2) Unambiguity of steps | **PASS** | Exact file paths, signatures, test names, and commands provided for all 11 tasks. |
| (3) Type/name consistency | **PASS** | `AccessUnit`, `StreamInfo`, `BufPool`, `FrameSlot`, `Knobs`, `DecodePath`, `RunReport`, `Summary` match cleanly across modules. |
| (4) Compiles/runs on this machine | **FIX REQUIRED** | `libkvazaar` crashes (Finding 1), `Win32_Graphics_Direct3D10` missing (Finding 2), `futures-util` missing (Finding 5), `eframe` trait method changed to `ui` (Finding 4). |
| (5) Failure-mode tests | **PASS** | Unwritable datadir, buffer exhaustion, userinfo rejection, debug redaction, IDR gate drop, loop recovery, unsteady memory growth, CPU tile exclusion. |
| (6) Over-engineering | **PASS** | Clean throwaway crate scoping that directly mirrors `camdeck-media` seams. |
| (7) AGENTS.md rules | **FIX REQUIRED** | MediaMTX MoQ cert write to C: must be disabled with `moq: no` (Finding 3); `CARGO_TARGET_DIR` and secret rules respected. |

---

## Verdict

**Conditional GO.** With the concrete fixes for Findings 1–5 applied, the plan is technically sound, highly reproducible, and ready for execution.
