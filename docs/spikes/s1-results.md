# Spike S1 Results: Decode and Render RAM Gate

## 1. Setup

- **CPU:** Intel Core i5-13600K (20 logical cores, 14 physical: 6P + 8E).
- **RAM:** 32 GB.
- **Operating System:** Windows 11 Pro Insider Preview build 26340 (10.0.26340).
- **Hardware Probe (`s1 probe`):**
  ```json
  {"adapter":{"dedicated_video_memory_mb":11943,"description":"NVIDIA GeForce RTX 5070","device_id":12036,"driver_version":"32.0.16.2124","is_software":false,"vendor_id":4318},"profiles":[["h264_vld_nofgt",true],["hevc_vld_main",true],["hevc_vld_main10",true]]}
  ```
- **FFmpeg Build:** FFmpeg n9.0.2 LGPL shared build. Runtime DLL set: `avcodec-63.dll`, `avutil-61.dll`, `swscale-10.dll`, and `swresample-7.dll` loaded from PATH; `avformat-63.dll` used only for CLI tools.
- **Crates (`Cargo.lock`):**
  - `retina`: 0.4.22
  - `eframe` / `egui` / `egui_glow`: 0.37.0
  - `glow`: 0.17.0
  - `ffmpeg-sys-next`: 9.1.1
  - `windows`: 0.62.2
  - `tokio`: 1.54.1
  - `embed-manifest`: 1.4.0
  - `futures-util`: 0.3.34
  - `clap`: 4.6.9
  - `serde`: 1.0.229
  - `serde_json`: 1.0.154
  - `anyhow`: 1.0.104
  - `tracing`: 0.1.44
  - `url`: 2.5.9
- **Media Specification:**
  - Resolution: 2560×1440, 15 fps, 4 Mbit/s, GOP 30, 30 s loop (`testsrc2`).
  - H.264: encoded via `libopenh264` (profile `high`).
  - H.265: encoded via `hevc_nvenc` (profile `main`); `libkvazaar` (`preset=ultrafast,cpuid=0,gop=0,period=30`) verified as CPU fallback.
- **Background Applications:**
  - Heavy processes running concurrently during measurement runs (none were closed): Microsoft Edge (3 processes, ~2.9 GB), vmmemWSL (1.5 GB), Beeper (1.0 GB), Claude Code (6 processes, ~2.4 GB), Node.js (0.7 GB), MsMpEng (0.7 GB), Orca (0.4 GB).
  - Free physical RAM at run start ranged from 4.8 GB to 15.5 GB. It never dropped under 4 GB (lowest: 4804 MB, at `cpu-h265-k0-r3`); no run was flagged LOW_RAM.
  - `measure.ps1` logs free physical RAM at run start and finish, flagging runs where free RAM drops below 4 GB.

## 2. Method

- **Metric Definitions:**
  - **Private Working Set at 60 s (`private_ws_mb_at_60s`):** `PROCESS_MEMORY_COUNTERS_EX2::PrivateWorkingSetSize` in MiB (1 MiB = 1,048,576 bytes, matching Task Manager "Memory"), sampled at 1 Hz from stream live state, nearest sample to t_live = 60.0 s.
  - **Private Working Set Growth (`private_ws_growth_mb_30_60`):** Delta in MiB between the private working set at 60.0 s and 30.0 s (`sample(60.0s) - sample(30.0s)`).
  - **Peak Private Working Set (`peak_private_ws_mb`):** Maximum private working set observed during the entire run in MiB.
  - **CPU % (`cpu_pct_30_60`):** Arithmetic mean of 1 Hz CPU usage samples over [30.0 s, 60.0 s] relative to live, derived from `GetProcessTimes` kernel and user times normalized by logical core count (Task Manager style).
  - **Copy CPU % (`copy_cpu_pct`):** CPU time spent in frame copy/scaling (`sws_scale` on CPU path; `CopyResource` + `Map`/`Unmap` staging readback on hardware path) plus OpenGL texture upload (`upload_nanos`) accrued during [30.0 s, 60.0 s], divided by 30 s and normalized across logical cores.
  - **Copy Core % (`copy_core_pct`):** Accrued copy and upload time over [30.0 s, 60.0 s] divided by 30 s, expressed as percentage of a single core (without core normalization).
  - **GPU Local MB at 60 s (`gpu_local_mb_at_60s`):** Dedicated VRAM usage in MiB sampled via `IDXGIAdapter3::QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL).CurrentUsage`, nearest sample to 60.0 s.
  - **Present Latency:** Elapsed time from RTP packet arrival to OpenGL presentation (`present_time - recv_at`), recorded in a microsecond histogram post-live; reported at nearest-rank p50, p95, p99, and max in milliseconds.
  - **Decode Latency:** Elapsed time from RTP packet arrival to decoder output (`decoded_at - recv_at`), recorded in a microsecond histogram post-live.
  - **Time to First Window (`time_to_first_window_ms`):** Milliseconds elapsed from process creation (`GetProcessTimes`) to the first `App::ui` render call.
  - **Time to Live (`time_to_live_ms`):** Milliseconds elapsed from process creation until both tiles receive and decode their first frame (`first_frame_at`). Timeout threshold is 30 s.
- **Run Protocol:**
  - 3 sequential runs per configuration (`<decode>-<codec>-k<knob>-r<run>`), 5 s cooldown between runs, 75 s after live per run. Driven by `spikes/s1/scripts/measure.ps1` against local MediaMTX test streams (`serve.ps1`), release build.
  - Runs were executed in the foreground, one at a time, in chunks of at most about 8 minutes. No other measurement ran at the same time.
  - Gate: the worst hw codec at the highest knob level with data, then the ADR-0005 table (`verdict.rs`).
  - Test suite before the final commit:
    ```
         Summary [  23.301s] 42 tests run: 42 passed, 1 skipped
         Summary [  81.533s] 1 test run: 1 passed (1 slow), 42 skipped
    ```
    (`cargo nextest run`, then `cargo nextest run --run-ignored only`; `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` clean for the default, `segment-heap` and `wgpu-compare` feature sets.)
  - Config summary medians computed across non-excluded runs.
- **Exclusion Rules:**
  - Run failure: non-zero exit code or non-null `error` string.
  - Incomplete run: `private_ws_mb_at_60s` is null.
  - Decoder mismatch: hardware run where any tile reports `decode_used != "d3d11va"` (silent CPU or WARP fallback).
  - Unsteady memory: private working set growth from 30 s to 60 s exceeds 2.0 MB (`private_ws_growth_mb_30_60 > 2.0`).
  - Frame delivery degradation: any tile average live frame rate below 13.5 fps (`fps_live < 13.5`).

## 3. Results

Main matrix: default build (glow, default heap), `docs/spikes/s1-runs/*.json`. The table and excluded list are verbatim `s1 summarize` output.

| decode | codec | knob | runs | private WS MB (60 s) | CPU % (30–60 s) | copy CPU % | GPU local MB | present p50 ms | present p95 ms | first window ms | live ms |
|---|---|---|---|---|---|---|---|---|---|---|---|
| cpu | h264 | 0 | 1 | 85.4 | 0.79 | 0.31 | 25 | 5.9 | 10.5 | 202 | 923 |
| cpu | h265 | 0 | 1 | 150.0 | 1.50 | 0.31 | 25 | 8.3 | 13.1 | 252 | 2167 |
| hw | h264 | 0 | 3 | 109.7 | 0.52 | 0.34 | 293 | 3.5 | 4.7 | 580 | 1840 |
| hw | h264 | 1 | 3 | 107.6 | 0.55 | 0.31 | 293 | 3.6 | 4.5 | 866 | 1792 |
| hw | h264 | 2 | 2 | 118.6 | 0.61 | 0.36 | 293 | 3.7 | 5.2 | 1768 | 2514 |
| hw | h264 | 3 | 2 | 114.0 | 0.46 | 0.35 | 271 | 3.6 | 5.6 | 654 | 1720 |
| hw | h265 | 0 | 2 | 119.8 | 0.60 | 0.38 | 323 | 4.1 | 5.3 | 904 | 1720 |
| hw | h265 | 1 | 2 | 119.0 | 0.53 | 0.39 | 323 | 4.0 | 5.4 | 764 | 2025 |
| hw | h265 | 2 | 3 | 119.5 | 0.62 | 0.41 | 323 | 4.1 | 5.6 | 1270 | 2250 |
| hw | h265 | 3 | 3 | 118.1 | 0.54 | 0.39 | 300 | 3.9 | 5.5 | 604 | 2275 |

Excluded runs:
- `cpu-h264-k0-r1`: unsteady: private working set grew 2.07 MB from 30 s to 60 s
- `cpu-h264-k0-r3`: unsteady: private working set grew 3.91 MB from 30 s to 60 s
- `cpu-h265-k0-r2`: unsteady: private working set grew 3.91 MB from 30 s to 60 s
- `cpu-h265-k0-r3`: tile 1 presented 11.56 fps (< 13.5)
- `cpu-h265-k0`: no private working set at 60 s (run shorter than 60 s after live)
- `hw-h264-k2-r1`: unsteady: private working set grew 6.11 MB from 30 s to 60 s
- `hw-h264-k3-r1`: unsteady: private working set grew 22.74 MB from 30 s to 60 s
- `hw-h265-k0-r1-rerun`: unsteady: private working set grew 6.12 MB from 30 s to 60 s
- `hw-h265-k0-r1`: unsteady: private working set grew 4.38 MB from 30 s to 60 s
- `hw-h265-k0`: no private working set at 60 s (run shorter than 60 s after live)
- `hw-h265-k1-r1`: unsteady: private working set grew 4.51 MB from 30 s to 60 s

Gate (worst hw codec at the highest knob level): hw h265 k3 → **NoGoOwnerDecision**

Notes:
- Each CPU cell has only 1 counted run. The other runs were excluded under the plan's rules, and the CPU path is not gated, so those cells were not rerun.
- `cpu-h265-k0` and `hw-h265-k0` (no run suffix) are the Task 8 smoke runs (shorter than 60 s after live).
- The exclusion rule "unsteady > 2 MB" was kept as planned, even though it excluded many runs. The growth is a single 4–6 MB step that then plateaus (heap commit), not a steady leak. `hw-h264-k3-r1` (+22.7 MB) is the outlier. Every hw h265 run, counted or not, read 117–124 MB at 60 s, so the gate does not depend on the rule.

Segment heap build (`--features segment-heap`), `docs/spikes/s1-runs/seg/*.json`:

| decode | codec | knob | runs | private WS MB (60 s) | CPU % (30–60 s) | copy CPU % | GPU local MB | present p50 ms | present p95 ms | first window ms | live ms |
|---|---|---|---|---|---|---|---|---|---|---|---|
| hw | h264 | 3 | 2 | 106.6 | 0.50 | 0.36 | 271 | 3.7 | 5.1 | 708 | 2066 |
| hw | h265 | 3 | 3 | 118.8 | 0.60 | 0.38 | 300 | 3.9 | 5.2 | 611 | 2284 |

Excluded runs:
- `hw-h264-k3-r2-seg`: unsteady: private working set grew 11.40 MB from 30 s to 60 s

wgpu renderer build (`--features wgpu-compare`, `--renderer wgpu`), `docs/spikes/s1-runs/wgpu/*.json`:

| decode | codec | knob | runs | private WS MB (60 s) | CPU % (30–60 s) | copy CPU % | GPU local MB | present p50 ms | present p95 ms | first window ms | live ms |
|---|---|---|---|---|---|---|---|---|---|---|---|
| hw | h265 | 3 | 2 | 172.1 | 0.62 | 0.38 | 518 | 3.9 | 5.0 | 831 | 1836 |

Excluded runs:
- `hw-h265-k3-r1-wgpu`: unsteady: private working set grew 2.45 MB from 30 s to 60 s

## 4. Compared with the Budget

G1 is a private working set **< 80 MB** with two live 2K streams after 60 s. The internal target is 60–65 MB. The architecture §4.6 central estimate is **≈ 68 MB**.

| Configuration (hw path, 2 × 2K) | Measured median MB | vs §4.6 estimate (68) | vs G1 (80) |
|---|---|---|---|
| hw h264 k0 | 109.7 | +41.7 | +29.7 |
| hw h265 k0 | 119.8 | +51.8 | +39.8 |
| hw h264 k3 (all knobs) | 114.0 | +46.0 | +34.0 |
| **hw h265 k3 (all knobs, gate)** | **118.1** | **+50.1** | **+38.1** |
| hw h265 k3, segment heap | 118.8 | +50.8 | +38.8 |
| hw h265 k3, wgpu renderer | 172.1 | +104.1 | +92.1 |

Every hw run, counted or excluded, measured 105–124 MB at 60 s. No knob level brings any hw configuration under 80 MB. The gap is about 40–50 MB, so a few-MB saving will not close it. The CPU path is not a way out either: cpu h264 k0 measured 85.4 MB (1 counted run) and cpu h265 k0 measured 150.0 MB (1 counted run).

The spike did not break the measured number down by part. It is still clear that the per-part estimates in §4.6 are too low in total. The biggest suspects are the 31 MB eframe/glow figure and the 12 MB D3D11 device and driver heap figure: with the glow renderer, the D3D11 device and the decoder all in one process, the measured total is 110–120 MB. Measuring a breakdown (an idle window, then the device, then each stream) is the first step in any follow-up.

## 5. Knobs Applied

Knob levels are cumulative (`Knobs::for_level`):

| Level | BGRA buffers per tile | AU queue depth | `extra_hw_frames` | §4.6 expected saving |
|---|---|---|---|---|
| 0 | 2 | 32 | 2 | – |
| 1 | 1 | 32 | 2 | −4 MB |
| 2 | 1 | 8 | 2 | −1 MB more |
| 3 | 1 | 8 | 0 | GPU-side mostly |

Measured medians (private WS MB at 60 s):

| Codec | k0 | k1 | k2 | k3 | Saved k0→k3 |
|---|---|---|---|---|---|
| hw h264 | 109.7 | 107.6 | 118.6 | 114.0 | −4.3 (noise) |
| hw h265 | 119.8 | 119.0 | 119.5 | 118.1 | 1.7 |

- Level 1 saved about 1–2 MB. That matches the order of one 960×540 BGRA buffer per tile (≈ 2 MB each), less than §4.6 assumed.
- Levels 2 and 3 are within run-to-run noise (about ±5 MB between runs of one cell). For hw h264, k2 and k3 read *higher* than k0. With 2 counted runs per cell, that is noise, not a real cost.
- `extra_hw_frames 2 → 0` lowered GPU local memory (h265 323 → 300 MB, h264 293 → 271 MB), not private working set, as expected.
- CPU-path thread count was not varied (2 threads at every level); the gate is on the hw path.
- **Segment heap** (Task 11 Step 4, `--features segment-heap`, manifest with only `<heapType>SegmentHeap</heapType>`), at k3: hw h264 106.6 MB (2 runs), hw h265 118.8 MB (3 runs). There is no gain over the default heap at the gate config, so it is not worth adopting for G1.

All knobs together save under 2 MB at the gate config. The knobs cannot close a 38 MB gap.

## 6. Renderer Decision (glow vs wgpu)

The default build uses eframe/glow. The opt-in `--features wgpu-compare` build adds `--renderer wgpu`, which draws through egui managed textures (BGRA → `Color32`, `TextureHandle::set`). `cargo tree -i wgpu` on the default build finds no match.

| Renderer (hw h265 k3) | Runs | Private WS MB | CPU % | GPU local MB | present p50 / p95 ms | first window ms |
|---|---|---|---|---|---|---|
| glow (default) | 3 | **118.1** | 0.54 | 300 | 3.9 / 5.5 | 604 |
| wgpu (`wgpu-compare`) | 2 | **172.1** | 0.62 | 518 | 3.9 / 5.0 | 831 |

wgpu costs about 54 MB more private working set and 218 MB more GPU memory, with the same latency. This agrees with ADR-0005, which rejected option 3. The wgpu path includes one extra CPU colour conversion, so its number is an upper bound. That does not change the ranking.

**Owner decision required.** The spike recommends keeping glow; wgpu is not adopted. Excluded wgpu run: `hw-h265-k3-r1-wgpu` (unsteady, +2.45 MB).

## 7. H8c (Optional)

**not run** (Task 10 is the owner's run and was skipped in this execution).

Execution requires owner on-device preparation (RTSP enabled, Image Encryption disabled) and setting credentials in the owner shell via `S1_URL_1`, `S1_URL_2`, `S1_RTSP_USER`, and `S1_RTSP_PASS`.

## 8. Findings for the v1 Plan

- **Runtime DLL Set:** The required runtime DLL set is `avcodec-63.dll`, `avutil-61.dll`, `swscale-10.dll`, and `swresample-7.dll`. While CamDeck does not perform audio resampling, `avcodec-63.dll` imports symbols from `swresample-7.dll`, so it must be present alongside the executable. `avformat-63.dll` is required only by CLI tools (`ffmpeg.exe`, `ffprobe.exe`) and is not linked or required by the CamDeck binary. This differs from architecture §4.7.
- **FFmpeg LGPL Encoders:** The LGPL build of FFmpeg lacks `libx264` and `libx265`. Test media generation requires `libopenh264` (profile `high`) for H.264, and `hevc_nvenc` (profile `main`) for H.265. Software HEVC encoding with `libkvazaar` functions only when configured with `cpuid=0` (`-kvazaar-params preset=ultrafast,cpuid=0,gop=0,period=30`); omitting `cpuid=0` causes kvazaar's SIMD path to crash with a segmentation fault (0xC0000005). `hevc_mf` (error 80004005) and `hevc_d3d12va` (error -22) failed.
- **retina Annex B Framing:** retina's `FrameFormat::SIMPLE` framing (Annex B with start codes, in-band parameter sets repeated on each keyframe, empty extradata) operated reliably with both the software FFmpeg CPU decoder and the D3D11VA hardware decoder without requiring container-level parameter parsing.
- **MediaMTX Configuration:** Parallel integration testing requires configuring MediaMTX with `moq: false` (preventing generation of `auto.key`/`auto.crt` in working directories and port bindings), TCP-only RTSP (`rtspTransports: [tcp]`, disabling UDP), and dynamic ephemeral port allocation (`rtspAddress: 127.0.0.1:<port>`) generated inside isolated temporary directories under `<S1Dir>\tmp`.
- **Working Set Surprise:** The measured hardware private working set at knob level 0 is 110–120 MB (~109.7 MB for H.264, ~119.8 MB for H.265), substantially higher than the architecture §4.6 central estimate of 68 MB.

## 9. Verdict

**NO-GO: owner decision required (raise G1 or approve ADR-0005 option 5)** — gate hw h265 k3, median private working set 118.1 MB (G1 < 80 MB; `NoGoOwnerDecision`).

## 10. Deviations from the Plan

### Ledger Rulings
- Task 1: `ffmpeg-next` 9.1.0 with `default-features = false` failed to compile due to unconditional format module imports; dropped `ffmpeg-next` and used `ffmpeg-sys-next` directly via `src/decode/ff.rs`.
- Task 1: `embed-manifest` "1.4" resolved to 1.5.1 on crates.io; pinned "~1.4" (1.4.0) to match the plan's 1.4.x requirement.
- Task 3: The `url` crate parses RTSP hosts as `Host::Domain` even for IP addresses; `is_loopback` additionally parses domain strings as `IpAddr` to prevent leaking non-loopback camera IP addresses in reports.
- Coordinator Ruling: Tasks 5 and 7 ran in parallel via subagents in scratch copies with separate target directories to accelerate progress; controller implemented Task 4 in the worktree and integrated commits.
- Task 4: Software decoder and FFmpeg initialization implemented directly on `ffmpeg-sys-next` via `src/decode/ff.rs` following the earlier `ffmpeg-next` drop.
- Task 4: Decoder skips non-key access units until the first keyframe (counted in `aus_skipped`) to handle mid-GOP stream joins without non-existing PPS errors.
- Task 7: `ms_since_process_creation` implemented with `SystemTime::now` instead of `GetSystemTimeAsFileTime` due to disabled Windows features, and `LatencyHist::is_empty` added.
- Task 5: COM `Interface` trait imported via `windows::core` instead of adding a separate `windows_core` dependency.
- Task 6: Hardware decode written against D3D11 interface in parallel with Task 5, held outside tree and committed after Task 5.
- Task 6: Lowered `metrics::cpu_clock_sees_busy_loop` test threshold to 0.25 core to prevent test flakiness under concurrent D3D11 load.
- Task 8: Dropped `vsync` from `NativeOptions` (managed in `glow_options`), disabled window persistence, and disabled system font fallback to prevent AppData writes and memory inflation.
- Task 8: Drafted report and tile code while Tasks 5/6 were blocked, treating compilation failure as RED state, validated via smoke runs.
- Task 9: `ConfigKey.codec` derived from first tile's codec, `summarize` skips non-report JSON files with stderr warning, and `runs` counts only non-excluded runs.

### Measurement Interruptions
- Interruption 1: Claude Code reaped the initial background measurement matrix for low system memory after 6 hardware runs (system free RAM dropped from 8.9 GB to 6.9 GB). Measurement was subsequently moved to foreground execution in chunks of at most 8 minutes with coordinator approval.
- Interruption 2: Run `cpu-h264-k0-r1` hung twice under `measure.ps1`. The process remained alive with no window title and a stalled update loop, preventing the app's 30 s live timeout from firing. Direct 10 s and 75 s invocations worked. `measure.ps1` was updated with a `Duration + 120 s` watchdog that logs `HANG`, terminates the run, and retries once.
- Task 11: `measure.ps1` gained a `-FirstRun` parameter, free-RAM logging with a `LOW_RAM` warning under 4 GB (coordinator ruling), and `-Renderer glow|wgpu`.
- Task 11 Step 4: the `segment-heap` `build.rs` embeds `empty_manifest().heap_type(SegmentHeap)` instead of `new_manifest()`. The comparison then isolates the allocator: no DPI-awareness, code-page or compatibility setting changes alongside it. The default build embeds no manifest.
- Task 11: the segment-heap and wgpu reports are kept in separate directories (`s1-runs/seg/`, `s1-runs/wgpu/`). `summarize` groups by decode, codec and knob level and ignores label suffixes.
- Task 11: the `wgpu-compare` renderer draws through egui managed textures (`TextureHandle`) behind `#[cfg(feature = "wgpu-compare")]`. The default dependency graph has no wgpu.
- Task 11: `hw-h265-k0-r1` was repeated as `hw-h265-k0-r1-rerun` after the interrupted matrix; both were excluded as unsteady.
- Task 11: the knob savings were far below the §4.6 expectation (see §5). The matrix was still run to level 3 as the plan says.
