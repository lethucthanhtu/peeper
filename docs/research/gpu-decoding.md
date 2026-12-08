# GPU (hardware) video decoding: research and design

- Status: research note, not an ADR. No production code was changed and no cargo build was run. A follow-up ADR (next free number: 0048) should record the policy once the owner agrees.
- Date: 2026-12-06. All web sources were accessed 2026-12-06 (see "Sources and how far each was read").
- Scope: what CamDeck/Peeper decodes with today, what hardware decoding already exists, what is missing, and how to close the gaps without breaking the RAM goal (G1, 125 MB).

## 1. Summary

1. **Hardware decoding already exists.** `camdeck-media` decodes H.264/H.265 with FFmpeg D3D11VA on a shared `ID3D11Device`, scales on the GPU with `ID3D11VideoProcessor` to a tile-sized BGRA texture, reads it back through a staging texture, and the app uploads it to a plain GL texture for egui (ADR-0005, `decode_hw.rs`). The setting is `[media] decode = "auto" | "cpu"`; Auto already means "GPU if possible".
2. **The gaps are policy, not plumbing.** There is no explicit `GPU` choice (the detection setting of ADR-0030 has Auto/GPU/CPU, decode does not). A hardware failure *after* the first good frame ends the pipeline (`fatal`); the tile reconnects and tries the GPU again, with no memory, so a stream the GPU cannot decode loops through the retry schedule. Only open failure and "no first frame" fall back to CPU.
3. **No other API is worth building yet.** The pinned FFmpeg (BtbN n9.0.2 LGPL shared) has `d3d11va`, `dxva2`, `d3d12va`, `cuda` (cuvid), `qsv`, `amf` and `vulkan`. D3D11VA drives the same vendor decode engines through the driver and is the only option that keeps frames on the D3D11 device the app already owns. NVDEC/QSV become a backend only if D3D11VA shows a driver-specific fault on real hardware.
4. **Zero-copy is optional and conditional.** On the spike (2 x 2K, RTX 5070) readback plus upload costs 0.34-0.41 % of total CPU, about 7-8 % of one core, which is roughly two thirds of what the hardware path still spends. That is below ADR-0005's trigger for option 2 (readback above about 10 % CPU with two streams). Zero-copy (`WGL_NV_DX_interop2`) stays a measured follow-up; wgpu stays rejected (S1: +54 MB private WS, +218 MB GPU).
5. **Recommended work.** Phase 0 measures first; it also needs the owner's H8c codec and resolution, which nothing in the repo confirms. Phase 1 adds a `Gpu` mode, an in-place CPU reopen after a runtime error streak, and a remembered demotion per (camera, stream, codec).

## 2. Current stack (file:line evidence)

### 2.1 Crates and the FFmpeg build

| Item | Evidence |
|---|---|
| FFmpeg binding is `ffmpeg-sys-next` 9.1.1 directly (features `avcodec`, `avformat`, `swscale`); `ffmpeg-next` is not used | `Cargo.toml:55-57` (comment: ffmpeg-next 9.1.0 does not compile without its `format` feature). `Cargo.lock` has `ffmpeg-sys-next 9.1.1` and no `ffmpeg-next`, `rsmpeg` or `wgpu` entry |
| RTSP is `retina` 0.4.22, Annex B access units, no FFmpeg demux | `Cargo.toml:58`, ADR-0004, `docs/spikes/s1-results.md:191` |
| UI is eframe 0.37 with the **glow** renderer only | `Cargo.toml:50-51` ("No `persistence`, no `wgpu`; glow comes from `eframe::glow`") |
| `windows` 0.62.2 provides D3D11/DXGI | `Cargo.toml:59`, `src/camdeck-media/Cargo.toml` (`[target.'cfg(windows)'.dependencies]`) |
| FFmpeg is a pinned download, not vcpkg: BtbN `autobuild-2026-10-31-12-59` (month-end build, kept longer), `ffmpeg-n9.0.2-39-g7adfbe40dc-win64-lgpl-shared-9.0.zip`, SHA-256 checked | `scripts/fetch-tools.ps1:13-14` |
| Build wiring: `FFMPEG_DIR = $CAMDECK_TOOLS\ffmpeg`; `CAMDECK_DECODE = cpu` is set in every dev and test shell | `scripts/env.ps1:48`, `scripts/env.ps1:52`; `wt-build.ps1` dot-sources `env.ps1` |

Read-only inspection of that build on disk (`tools/ffmpeg`: `ffmpeg.exe -hwaccels`, `-decoders`, `-h decoder=...`, `-buildconf`, and `include/`):

- Hardware methods compiled in: `cuda vaapi dxva2 qsv d3d11va opencl vulkan d3d12va amf`.
- The native `h264` and `hevc` decoders both report supported hardware devices `dxva2 d3d11va d3d12va cuda vaapi vulkan`.
- Standalone hardware decoders exist for both codecs: `h264_cuvid`/`hevc_cuvid` (`--enable-ffnvcodec`), `h264_qsv`/`hevc_qsv` (`--enable-libvpl`), `h264_amf`/`hevc_amf` (`--enable-amf`). The build only provides the FFmpeg side; each needs the vendor runtime at run time (NVIDIA driver, Intel oneVPL runtime, AMD driver).
- Headers present: `hwcontext_d3d11va.h`, `hwcontext_dxva2.h`, `hwcontext_d3d12va.h`, `hwcontext_cuda.h`, `hwcontext_qsv.h`, `hwcontext_amf.h`, `hwcontext_vulkan.h`.
- `AV_CODEC_FLAG_LOW_DELAY` exists (`libavcodec/avcodec.h:314`); nothing in `src/` sets it.
- The build is LGPL: no `libx264`/`libx265`. That only affects encoders; software H.264/H.265 decode uses FFmpeg's native decoders (`docs/spikes/s1-results.md:190`).

### 2.2 Decode path

| Step | Where |
|---|---|
| One decoder thread per stream, named `camdeck-decode`, fed by a bounded channel, polling every 100 ms | `src/camdeck-media/src/pipeline/mod.rs:439-441`, `:37`, `:554` |
| Path chosen per stream open, at the first keyframe: `select_path(cfg, env_cpu, probe, codec, profile, w, h)`. Checks: setting/env, device exists, not WARP/software, `CheckVideoDecoderFormat` plus a decoder config count | `pipeline/mod.rs:714-755`, `src/camdeck-media/src/path.rs:87-125`, `pipeline/decode_hw.rs:110-140` |
| Setting type `DecodeMode { Auto (default), Cpu }`; env `CAMDECK_DECODE=cpu` forces CPU | `src/camdeck-core/src/caps.rs:70-77`, `path.rs:80-82` |
| Config key and UI: `[media] decode`; the Settings row is a two-way `Auto | CPU` control; `Msg::SetDecodeMode` saves config | `src/camdeck-config/src/model.rs:585-589`, `src/camdeck-app/src/ui/settings.rs:623-633`, `src/camdeck-app/src/state.rs:2451-2454` |
| Lazy shared D3D11 device, created on the UI thread under the tokio handle, only when the setting is not CPU | `src/camdeck-app/src/composition/runtime.rs:443-453` |
| Device creation: first non-software DXGI adapter in enumeration order, flags `VIDEO_SUPPORT | BGRA_SUPPORT`, `ID3D10Multithread::SetMultithreadProtected(true)` | `src/camdeck-media/src/d3d.rs:56-87`, `:236`, `:247-252` |
| Device loss: tile goes `DeviceLost`, the `DeviceManager` recreates the device, then a 60 s retry loop on CPU | `pipeline/mod.rs:684-700`, `src/camdeck-media/src/device_manager.rs:21`, `docs/architecture.md` section 4.8 |

### 2.3 Where the decoder is opened (codec context, threads, hw device)

- Shared opener `Decoder::open(codec, threads, configure)` in `pipeline/decode_cpu.rs:66-103`: `avcodec_find_decoder` (the **native** `h264`/`hevc`), `avcodec_alloc_context3`, then `thread_count = threads` and `thread_type = FF_THREAD_SLICE` (`:92-94`; the comment says frame threading adds a frame of latency and a frame-sized buffer per thread), then `configure(ctx)`, then `avcodec_open2`.
- CPU: `CPU_THREADS = 2` (`decode_cpu.rs:21`, `:438`), then one `sws_scale` with `SWS_BILINEAR` straight into the pooled BGRA buffer (`:216-224`).
- Hardware: `HwDecoder::open` (`decode_hw.rs:246-255`) calls the same opener with `threads = 1` and a `configure` closure that sets `hw_device_ctx` (built in `:188-214`: `av_hwdevice_ctx_alloc(D3D11VA)`, our `ID3D11Device` stored in `AVD3D11VADeviceContext.device`, `av_hwdevice_ctx_init`), `extra_hw_frames = 3` (`:48`), and a `get_format` callback that accepts only `AV_PIX_FMT_D3D11` (`:167-181`). Returning `NONE` for anything else makes the open fail instead of silently decoding in software.
- The native decoder object serves both paths; FFmpeg selects the D3D11VA hwaccel when `get_format` picks `AV_PIX_FMT_D3D11`. No `h264_cuvid` or `_qsv` decoder is ever looked up.
- Snapshots: the latest decoded frame stays referenced; `encode_jpeg` calls `av_hwframe_transfer_data` for D3D11 frames and MJPEG-encodes at full resolution (`decode_cpu.rs:298-313`). So a full-resolution readback already exists, on demand only.

### 2.4 From decoded frame to egui texture

1. `HwDecoder::convert` (`decode_hw.rs:396-486`): take the `ID3D11Texture2D` and array slice from `AVFrame.data[0]` and `data[1]`; cache one `ID3D11VideoProcessorInputView` per (texture, slice); `VideoProcessorBlt` into a BGRA `D3D11_BIND_RENDER_TARGET` texture sized to the **tile**; `CopyResource` to a staging texture; blocking `Map(READ)`; row-copy from pitch to packed into the pooled buffer (`copy_rows`, `:147-165`). The video processor is rebuilt per (source size, tile size) (`:276-392`). Colour space is fixed: input BT.709 studio range, output RGB full (`:51-55`).
2. `Output::deliver` (`pipeline/mod.rs:227-256`): fit the picture inside the tile (`fit_target`, `:261-276`), take a pooled buffer, call the fill closure, wrap as `DecodedFrame { seq, width, height, stride, data }`, `FrameSlot::put` (latest wins, one slot; `src/camdeck-core/src/frame.rs:104-129`) and call `RepaintFn`.
3. Repaint: `main.rs:261-267` calls `request_repaint()` per frame, or `request_repaint_after(100 ms)` while Eco is on or the window is hidden to tray (`eco.rs:17`). There is **no frame pacing of our own**: frames are shown as they arrive, newest wins.
4. Upload on the UI thread: `src/camdeck-app/src/ui/grid.rs:494-504` takes the frame and calls `TileTextures::upload` (`src/camdeck-app/src/gl_upload.rs:81-119`): one `RGBA8` texture per tile, filled with BGRA bytes through `tex_sub_image_2d(..., glow::BGRA, UNSIGNED_BYTE, ...)` with `UNPACK_ROW_LENGTH` for the stride, registered once with `frame.register_native_glow_texture` (`gl_upload.rs:66`). The same `DecodedFrame` is also offered to the detection worker (`grid.rs:501-503`), so the CPU copy of the tile frame has a second consumer.

### 2.5 Selection, fallback and what is remembered

| Failure | Today | Evidence |
|---|---|---|
| Setting or env says CPU | CPU, no device created | `path.rs:101`, `runtime.rs:444` |
| No device, WARP or software adapter, no D3D11VA profile for this codec/size | CPU for this stream, one INFO line | `path.rs:103-122` |
| `avcodec_open2` or hw device init fails | CPU; WARN once per (adapter, codec, profile) per run | `pipeline/mod.rs:743-749`, `path.rs:127-148` |
| Error before the first frame, or 30 access units without a frame (`MAX_AUS_WITHOUT_FRAME`) | CPU reopen in place, `PipelineEvent::HwFallback`, tile path label becomes CPU | `decode_hw.rs:46`, `:524-531`, `:540-542`; `pipeline/mod.rs:673-683`; `runner.rs:951-955` |
| 50 consecutive errors **after** a good frame (`MAX_CONSECUTIVE_ERRORS`) | the hw decoder returns `Err`; the device is not removed, so `fatal` -> `PipelineEvent::Error` -> tile fails -> backoff reconnect (2, 5, 15, 30, then 60 s) -> opens **hardware again** | `decode_cpu.rs:19`, `decode_hw.rs:543-548`, `pipeline/mod.rs:701`, ADR-0035 |
| Device removed | tile `DeviceLost`; recover, or CPU with a GPU retry every 60 s | `pipeline/mod.rs:684-700`, `device_manager.rs:21` |
| Hardware stops producing frames without an error | the runner's stall timer reconnects, then opens hardware again | `runner.rs:1064-1077` |
| Remembered across opens or runs | nothing (only the WARN de-duplication set) | `HW_FALLBACK_LOG`, `pipeline/mod.rs:40` |

Stream choice also depends on the path: `choose_stream` forces the **sub** stream on the CPU path in a 4-up layout (`src/camdeck-media/src/select.rs:42-44`). A demotion to CPU therefore changes which stream plays. The runner already updates `TileView::path` on `HwFallback` (`runner.rs:951-955`), and the stream chooser reacts after its debounce.
### 2.6 What was measured so far (repo evidence)

Spike S1 (`docs/spikes/s1-results.md:75-84`; i5-13600K with 20 logical cores, RTX 5070; 2 x 2K; after 60 s). "CPU %" is total process CPU divided over 20 logical cores, so multiply by 20 to get "% of one core".

| Path | Codec | Private WS MB | CPU % (x20 = of one core) | Copy+upload CPU % | GPU local MB | Present p50 / p95 ms |
|---|---|---|---|---|---|---|
| cpu | h264 | 85.4 | 0.79 (15.8) | 0.31 | 25 | 5.9 / 10.5 |
| cpu | h265 | 150.0 | 1.50 (30.0) | 0.31 | 25 | 8.3 / 13.1 |
| hw | h264 | 109.7 | 0.52 (10.4) | 0.34 | 293 | 3.5 / 4.7 |
| hw | h265 | 119.8 | 0.60 (12.0) | 0.38 | 323 | 4.1 / 5.3 |

Full app (`docs/spikes/v1-perf.md`, 1440p HEVC fixtures through MediaMTX): 2 tiles read 121.6-123.7 MB on hw and 144.0-144.2 MB on cpu; 16 tiles read 540.8 MB on hw and 887.6 MB on cpu (informational only). That gives about 30 MB per extra tile on hw against about 53 MB on cpu (derived, not measured per tile). First present: hw 703-772 ms, cpu 453-481 ms (the D3D11 device is created first). The CPU-path S1 cells have one counted run each.

One uncontrolled live sample of the owner's running `peeper` (2026-12-06, read-only: `measure-peeper.ps1` plus perf counters). Layout, tile count and Eco state were not known, so this is **not a baseline**. Working set 94 MB, private working set 68 MB, committed private bytes 451 MB, 38 threads, lifetime CPU average 23.7 % of one core, 25.6 % of one core over a 10 s window, GPU `videodecode` engine 1.0 % (instant), 3D 1.7 %, dedicated GPU memory 271 MB. A busy `videodecode` engine suggests the app is using hardware decode, but nothing here attributes the 25 % to decoding.

## 3. Hardware decoding in FFmpeg: the options

### 3.1 How FFmpeg exposes it (API facts)

- There are two ways to enable a hwaccel on the native decoder. Set `AVCodecContext.hw_device_ctx` (FFmpeg then builds `hw_frames_ctx` itself) and install a `get_format` callback that picks the hardware pixel format; or build the frames context by hand from inside `get_format` with `avcodec_get_hw_frames_parameters`. The doxygen text says that setting `hw_device_ctx` "sets up `hw_frames_ctx` fully automatically" and that the helper must be called from `get_format` ([libavcodec decoding group](https://ffmpeg.org/doxygen/trunk/group__lavc__decoding.html)). The repo uses the first form.
- `av_hwframe_transfer_data(dst, src, flags)` copies data to or from a hardware surface ([libavutil/hwcontext.h](https://ffmpeg.org/doxygen/trunk/hwcontext_8h.html)). The official `hw_decode.c` example uses `get_hw_format`, `av_hwdevice_ctx_create` and `av_hwframe_transfer_data` ([source](https://ffmpeg.org/doxygen/trunk/hw__decode_8c_source.html)).
- D3D11VA specifics ([hwcontext_d3d11va.h](https://ffmpeg.org/doxygen/trunk/hwcontext__d3d11va_8h.html)): the default pool allocates from one **array texture**, and "decoding requires a single array texture". The header on disk adds that `AVD3D11VADeviceContext.BindFlags`/`MiscFlags` apply to every frames context from that device, that `AVD3D11VAFramesContext.BindFlags` must include `D3D11_BIND_DECODER` for decoding, and that `AVD3D11FrameDescriptor` gives the texture plus the array index. The `lock`/`unlock` callbacks protect `device_context` and `video_context` calls and the staging texture used by `av_hwframe_transfer_data`, not decoder state, and the lock must be recursive. This is why a shared device needs `SetMultithreadProtected(true)` (`d3d.rs:247-252`).
- Microsoft describes the same decode surface: a texture array whose `BindFlags` include `D3D11_BIND_DECODER`, with one decoder output view per array slice ([Supporting Direct3D 11 Video Decoding in Media Foundation](https://learn.microsoft.com/en-us/windows/win32/medfound/supporting-direct3d-11-video-decoding-in-media-foundation)). `VideoProcessorBlt` performs a video processing operation and writes the result to a Direct3D surface ([ID3D11VideoContext::VideoProcessorBlt](https://learn.microsoft.com/en-us/windows/win32/api/d3d11/nf-d3d11-id3d11videocontext-videoprocessorblt)); the repo uses it for NV12/P010 to BGRA and for scaling.
- Shareable textures use `D3D11_RESOURCE_MISC_SHARED_*` flags such as `SHARED_NTHANDLE` and `SHARED_KEYEDMUTEX` ([D3D11_RESOURCE_MISC_FLAG](https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ne-d3d11-d3d11_resource_misc_flag)), opened on another device with `ID3D11Device1::OpenSharedResource1` ([page](https://learn.microsoft.com/en-us/windows/win32/api/d3d11_1/nf-d3d11_1-id3d11device1-opensharedresource1)). Only the enum values were read, not the semantics of each flag.

### 3.2 Rust bindings

- `ffmpeg-sys-next` (in use) exposes all of the above as unsafe FFI; `decode_hw.rs` already compiles against the pinned headers.
- `ffmpeg-next` 9.1.0: I found no hardware-device or hwframe wrapper in the docs.rs item index (searched for hwaccel/hw_/hwdevice/hwframe: no match), and the workspace notes it does not build without its `avformat` feature. It would not remove any `unsafe`.
- `rsmpeg` 0.18.0 (+ffmpeg.8.0) lists `AVHWDeviceContext`, `AVHWFramesContext` and `av_hwframe_transfer_data` ([docs.rs](https://docs.rs/rsmpeg/latest/rsmpeg/all.html)). It targets FFmpeg 8.0 while the workspace pins 9.0.2, and swapping binding crates is churn without a gain here. Recommendation: stay on `ffmpeg-sys-next`.

### 3.3 Backends compared (decode side)

| Option | In this FFmpeg build | Vendors | Frames stay on our D3D11 device | Scale on GPU | Extra runtime | Verdict |
|---|---|---|---|---|---|---|
| **D3D11VA** (current) | yes (`d3d11va`) | all (we exclude WARP) | yes, array texture NV12/P010 | yes, `VideoProcessor` | none | **Keep as the one hardware backend** |
| DXVA2 | yes (`dxva2`, `hwcontext_dxva2.h`) | all, D3D9 era | no, D3D9 surfaces | no | none | Do not build; at most a fallback for a driver with broken D3D11VA, and nothing shows one |
| D3D12VA | yes (`d3d12va`) | modern drivers | D3D12 resources | via D3D12 | none | Only useful with wgpu/DX12, which is rejected |
| NVDEC via `h264_cuvid` / `hevc_cuvid` | yes (`--enable-ffnvcodec`) | NVIDIA only | no, CUDA memory | yes: decoder options `resize` and `crop` exist | NVIDIA driver loaded at run time | Candidate second backend only if D3D11VA misbehaves on NVIDIA; then read back NV12 at tile size and `sws_scale` |
| NVDEC via native decoder + `cuda` hwaccel | yes (`cuda`) | NVIDIA only | no, CUDA | needs extra filters | as above | No advantage over cuvid |
| QSV (`h264_qsv` / `hevc_qsv`) | yes (`--enable-libvpl`) | Intel only | needs a D3D11 device on the Intel adapter | VPP in oneVPL | Intel oneVPL runtime | Only if an Intel-iGPU machine appears; the owner's PC lists one NVIDIA GPU |
| AMF (`h264_amf` / `hevc_amf`) | yes (`--enable-amf`) | AMD only | no | n/a | AMD driver | Not now |
| Vulkan video | yes (`vulkan`) | partial | no | n/a | Vulkan loader | Not now |
| Software (native `h264` / `hevc`, 2 slice threads) | yes | all | no | `swscale` on CPU | none | Always-available fallback |

Why a vendor API adds little: D3D11VA is implemented on the same fixed-function decode engines in the driver, and the live sample showed the `videodecode` engine active. The vendor APIs mainly bring a driver-bug escape hatch and, for cuvid, GPU-side resize. They cost another runtime dependency, another frame type, and a second D3D11 interop story. NVIDIA's guide describes decode into video memory with optional on-GPU scaling, cropping and colour conversion through CUDA ([NVDEC Video Decoder API Programming Guide](https://docs.nvidia.com/video-technologies/video-codec-sdk/13.0/nvdec-video-decoder-api-prog-guide/index.html)). I did not find a per-GPU concurrent-session limit in the text I searched; check it on the RTX 5070 rather than assume.

### 3.4 Getting the frame to the screen (transfer options)

| Option | CPU copies per frame | RAM / GPU cost | Fits eframe glow | Notes |
|---|---|---|---|---|
| A. Current: GPU scale to tile size, staging readback, row copy, `tex_sub_image_2d` | 2 (readback, upload), tile-sized BGRA, about 2 MB at 960x540 | RAM and GPU numbers in section 2.6 | yes, as built | The blocking `Map(READ)` makes the decoder thread wait for the GPU blit. Detection also needs this CPU copy |
| B. `hwdownload` full frame NV12 + `swscale` to BGRA | full-frame readback (about 5.5 MB for 2K) plus CPU colour convert plus scale | RAM grows with source size, not tile size | yes | Rejected in ADR-0005 (does not scale to 16 streams). It is how snapshots work today, on demand only |
| C. Share the tile texture with GL through `WGL_NV_DX_interop2` | 0 for display; keep one small readback for detection and snapshots | no extra device; one extra texture per tile for double buffering | yes: eframe's glow context is a glutin WGL context (`eframe-0.37.0/src/native/glow_integration.rs`), and `register_native_glow_texture` already takes a raw GL texture | NVIDIA-led extension, vendor support varies. The GL context and the D3D11 device must be on the **same adapter**, but `pick_adapter` takes the first non-software adapter (`d3d.rs:56-87`), not the GL one. Needs lock/unlock around GL use and a GPU fence from the decoder thread. glow does not wrap WGL, so `wglGetProcAddress` through the `windows` crate is needed. The registry spec returned HTTP 403, so this row is design intent to verify |
| D. wgpu/DX12 import of a D3D11 shared handle | 0 | S1: +54 MB private WS (172.1 vs 118.1) and +218 MB GPU (518 vs 300) | no, replaces the renderer | Rejected by ADR-0005 and S1 section 6 |
| E. Native swap chain per video area (ADR-0005 option 5) | 0 | unknown | partly, child windows over egui | Escalation path only; changes the UI architecture and needs an owner decision |
| F. cuvid `resize`, then `av_hwframe_transfer_data` of NV12 at tile size, `sws_scale` NV12 to BGRA | 2 (readback at 1.5 bytes per pixel, upload) | CUDA context per process | yes | Cheaper readback than A (1.5 vs 4 bytes per pixel) but NVIDIA-only, so only with the NVDEC backend |

Pacing facts that bound every option: newest-wins slot, immediate repaint, no presentation logic of our own, Eco throttle 100 ms (`eco.rs:17`). Latency added by the hardware path is therefore the decoder's reorder/DPB depth (the hw decoder runs with `threads = 1`, so no frame-thread delay), the blocking staging `Map`, and up to one UI frame. The CPU path also avoids frame threading (`decode_cpu.rs:92-94`).
## 4. Recommended design

### 4.1 Settings: Auto / GPU / CPU

Mirror ADR-0030 (`[detection] device = "auto" | "gpu" | "cpu"`):

- `DecodeMode { Auto, Gpu, Cpu }` in `src/camdeck-core/src/caps.rs:73`. The Settings row becomes a three-way control (`settings.rs:623-633`, new i18n key `SettingsDecodeGpu`; the `SettingsDecodeTooltip` text is updated).
- **Auto** (default, as today): use D3D11VA when the device, adapter, profile and size checks pass; demote a stream to CPU when it fails at run time and **remember** that (4.3).
- **GPU**: the user's explicit choice. Same checks, but a demotion is **not remembered across opens**: every reconnect retries hardware. A failing stream still plays on the CPU for the current session (no black tile) and the tile says "CPU (GPU unavailable)", the text ADR-0030 uses for "wanted the GPU, running the CPU". `GPU` does not override the software-adapter rule: D3D11VA on WARP is not a GPU.
- **CPU**: never create a D3D11 device (as now, `runtime.rs:444`, `path.rs:101`).
- `CAMDECK_DECODE=cpu` keeps winning over the setting (`path.rs:80`). No other env values are needed.
- **Config compatibility hazard.** `DecodeMode` is a plain serde enum, so an older build that reads `decode = "gpu"` cannot parse the file and treats it as corrupt: it backs the file up and loads defaults (`src/camdeck-config/src/store.rs:184-205`, `:285-297`). New builds can read an unknown value as `Auto`, but old builds cannot be changed. Either accept the downgrade risk (the owner controls the only installs) or keep `decode` as `auto|cpu` and add a separate key. This is an owner/ADR decision (section 8).

### 4.2 Selection order (per stream open, extends `select_path`)

1. Env or setting `Cpu` -> CPU.
2. A stored demotion for (camera, stream, codec) under the current adapter key, in mode `Auto` -> CPU, with one INFO line that names the reason class only.
3. No device, software adapter, or no D3D11VA profile for codec/profile/size (`supports`) -> CPU.
4. Open hardware; the first frame must arrive (existing rule), otherwise CPU and record a demotion.
5. At run time, see 4.3.

The profile table stays (`decode_hw.rs:63-76`): H.264 VLD (including Baseline and Main, which the H.264 VLD decoder also handles), HEVC Main (NV12), HEVC Main10 (P010).

### 4.3 Runtime failure: error streak, reopen in software, remember per camera

Today a streak ends the pipeline (`pipeline/mod.rs:701`). Design:

- `HwDecoder::decode` returns a typed error (for example `HwError::Streak { count, last }`, `NoFirstFrame`) instead of `String`, so `DecoderThread::decode` can tell "hardware gave up" from any other failure.
- On a streak, do what the no-first-frame branch already does (`pipeline/mod.rs:673-683`): `fall_back_to_cpu`, build a `CpuDecoder`, which waits for the next keyframe (`awaiting_key = true`, `decode_cpu.rs:443`). The retina session, the RTSP connection and the `FrameSlot` stay up: no reconnect and no tile error. The picture freezes until the next IDR (the interval on these cameras is not known; measure it).
- Emit `PipelineEvent::HwFallback` (exists) with a reason `{ NoFirstFrame, ErrorStreak, Stall }`. The runner already flips `TileView::path` to `Cpu` (`runner.rs:951-955`), and `choose_stream` then moves a 4-up tile to the sub stream after its debounce (`select.rs:42-44`).
- **Remember per camera.** A small `DemotionMap` keyed by `(DeviceId, StreamId, Codec)` with value `{ adapter vendor, adapter name, driver version, reason, time }`. Per **stream**, not per camera: a 2K H.265 main stream can fail while the small H.264 sub stream is fine. Held in memory by the runner and persisted in its own small file in the data dir, not in `config.toml` (which holds user-edited settings and is rewritten from app state), written atomically like the other stores. An entry is ignored and dropped when the adapter or driver key changes, when the mode is `Gpu` or `Cpu`, on a "Retry GPU" tile action, and when the decode setting changes. A plain restart keeps it (ADR-0030's rule). The file holds camera ids, so it is never logged; log lines carry only the reason class, as ADR-0030 does.
- **Stall without an error** (`runner.rs:1064-1077`): hardware that silently stops producing frames triggers the stall timer and a reconnect. Count a stall while `path == Hw` as a strike and demote on the second strike within a window (10 minutes is a starting value to tune). This avoids a reconnect loop without turning every network stall into a demotion; a stall also happens when the camera stops sending.
- **Native driver crash.** A crash inside the driver cannot be caught. ADR-0030's crash marker (write a file before the risky call, delete it after) would apply to the first hardware open of a stream. It is not needed now because hardware decode has already shipped, but it is cheap if a driver update ever crash-loops the app (section 7).

### 4.4 Colour parity between paths (check before shipping the fallback)

The hardware path converts with a fixed BT.709 studio-range input (`decode_hw.rs:51-55`). The CPU path calls `sws_getCachedContext` and `sws_scale` with defaults and never sets colour details (`decode_cpu.rs:216-250`; `sws_setColorspaceDetails` appears only in the JPEG encoder, `:365`). If swscale's default for this call is BT.601, the same stream would look slightly different after an in-place fallback. This is a **hypothesis to verify**, not a finding. Decode one fixture on both paths and compare mean BGRA. If they differ, set the colour details on the `Scaler` from the frame's `colorspace`/`color_range` and pass the stream's matrix to the `VideoProcessor` instead of the constant. A mid-stream path switch must not change colours.

### 4.5 Multi-stream and GPU resources

- Each stream has one `ID3D11VideoDecoder` and one DPB array texture, all on one shared, multithread-protected device (`d3d.rs:247-252`). Every decoder thread and the UI share one immediate-context lock, so many streams contend on it. Measure at 16 tiles before changing anything.
- A failed open is the session-limit signal and is already handled by "first frame must arrive" (architecture 4.2 step 4). The demotion record stops a stream that does not fit from being retried every 60 s.
- Memory: about 30 MB private WS per extra hw tile against about 53 MB on CPU (derived from the 16-tile run); GPU local memory was 271-323 MB at 2 tiles (S1). The 16-tile run recorded no GPU memory; add it.
- Small streams: hardware decode of a tiny sub stream still pays device calls, a `VideoProcessorBlt` and a blocking `Map` per frame. A Phase 2 experiment may route streams below a measured size to CPU in Auto. Do not do it before the numbers exist.
- Multi-adapter laptops: `pick_adapter` takes the first non-software adapter (`d3d.rs:56-87`), not the high-performance one. The owner's PC lists one GPU, so this is low priority, but it must be fixed before any WGL interop (same-adapter rule).

### 4.6 Latency

Candidates to test, not assume: set `AV_CODEC_FLAG_LOW_DELAY` on the codec context (the flag exists, nothing sets it; it applies to both paths), and double-buffer the staging texture (blit frame N, map frame N-1) so the decoder thread never waits on the GPU, at the price of one frame. Keep `thread_count = 1` and slice threading for hardware; do not enable frame threading.

## 5. Phased plan

| Phase | Content | Exit criterion |
|---|---|---|
| 0. Measure (no code) | Run the existing perf harness on the fixtures in both arms (section 6); add the 16-tile copy-CPU and GPU-memory readings; check colour parity between paths. Owner: confirm H8c SKU, codec and resolution (section 8) | Numbers recorded under `docs/spikes/`; zero-copy decision made from them |
| 1. Policy | `DecodeMode::Gpu` plus UI and i18n; typed hw errors; in-place CPU reopen on a streak; `DemotionMap` (memory plus persisted); "Retry GPU" action; ADR-0048. Tests: fake `TileDecoder` for streak, stall and no-first-frame; `select_path` table with demotions; config round-trip and unknown-value read; runner event test for the path flip; a fault-injection hook `decode_errors_after=N` next to `device_lost_after` (`d3d.rs`, `tests/device_loss.rs`) | Full suite green; an injected run-time hw failure ends on CPU with no reconnect, and the next open in Auto does not retry hardware |
| 2. Cheap wins | `LOW_DELAY`, staging double buffer, colour parity fix if Phase 0 confirms the mismatch, optional "small stream stays on CPU" rule. One change per measurement | Each change meets the thresholds in 6.3, or is dropped |
| 3. Zero-copy (conditional) | `WGL_NV_DX_interop2` for display textures; readback only for detection and snapshots at their own rates; same-adapter selection; fall back to the Phase 1 path when registration fails. Only if Phase 0 shows copy+upload above about 10 % of one core in a realistic layout | Copy+upload CPU down at least 80 %, RAM not above Phase 1 |
| 4. Second backend (conditional) | NVDEC (`*_cuvid` with `resize`) behind the same `TileDecoder` trait, only after a documented D3D11VA fault on a real driver | A reproducible D3D11VA failure that the second backend fixes |
## 6. Measurement plan

### 6.1 What `tmp/lanes/measure-peeper.ps1` does

The script is in the main checkout (`E:/lethu/LETU/projects/camdeck/tmp/lanes/measure-peeper.ps1`), not under the `CargoTarget` tree. It only calls `Get-Process peeper`. It prints the working set, "private" (this is `PrivateMemorySize64`, committed private bytes, **not** the private working set that G1 uses: 451 MB against 68 MB in the live sample), the lifetime CPU average and the thread count. Then it reads `.CPU` twice, 10 s apart, and prints CPU over that window as a percentage of one core (20 logical cores). It opens and changes nothing, so it is safe against the running app (it was run once for this note). Use it for the live app only, and do not compare its "private" figure with G1.

Read-only counters that complement it (all present on this machine on 2026-12-06): `\Process(peeper)\Working Set - Private` (the G1 metric), `\GPU Engine(pid_<PID>_*)\Utilization Percentage` summed per engine type (`videodecode`, `3d`, `copy`), and `\GPU Process Memory(pid_<PID>_*)\Dedicated Usage`. To attribute CPU to the `camdeck-decode` threads, use Windows Performance Recorder or Process Explorer; `Get-Process` does not expose thread names.

### 6.2 Protocol (A/B)

1. **Never change the owner's running app or its config.** Run A/B on a separate instance with `CAMDECK_HOME` in a temp folder, a release build and MediaMTX fixtures. That is the existing `tests/perf.rs` flow: `camdeck.exe --perf-report <file>`, the fake secret `FAKE-CODE-123`, the 1440p HEVC fixture republished as `cam1` and `cam2` (`docs/spikes/v1-perf.md`). Real H8c streams only when the owner runs it.
2. `scripts/env.ps1:52` sets `CAMDECK_DECODE=cpu` in every dev shell. The Auto and GPU arms must clear it (`tests/perf.rs` already does for the app it launches).
3. Arms: `decode = "cpu"`, `decode = "auto"`, and `gpu` after Phase 1. Layouts: 2 tiles on main (the G1 case), 4 tiles, 16 tiles on sub streams. Codecs: H.264 and H.265 fixtures, plus the owner's real resolution once known.
4. Per run: 60 s warm-up, then sample for 30-60 s; three runs per cell; drop a run whose private WS grows by more than 2 MB between 30 s and 60 s (the S1 rule). Record private WS (counter and `--perf-report`), CPU as % of one core, copy+upload CPU (the spike metric), GPU `videodecode` and `3d`, GPU dedicated MB, first-present ms, the decode path labels, and the number of `HwFallback` events.
5. Fault runs (Phase 1): inject a decode-error streak at frame N. Check that the path flips to CPU without a reconnect, and that the next open stays on CPU in Auto but retries hardware in GPU mode.
6. Soak: 30 minutes with fixture streams (real streams only with the owner). `HwFallback` must stay at 0 and private WS must not grow.
7. The repo has no glass-to-glass latency tool. Use the spike's present p50/p95 as the proxy. If a Phase 2 change claims a latency gain, add a one-off check: burn a timestamp into a fixture and compare against a screen recording.

### 6.3 Acceptance thresholds

The baselines are the S1 and v1 numbers above; Phase 1 must not regress them.

| Metric | Threshold |
|---|---|
| G1 private WS, 2 tiles, 60 s, Auto on hw | at most 125 MB (owner gate), and at most +3 MB over the same build before the change (121.6-123.7 MB today) |
| Auto picks hardware | `decode_paths == ["hw"]` for healthy fixtures; 0 `HwFallback` events in a 30 min soak |
| Hardware benefit, H.265, 2 x 2K | process CPU at most 50 % of the CPU arm (S1: 0.54-0.60 against 1.50, about 36-40 %) |
| Hardware benefit, H.264, 2 x 2K | process CPU at most 80 % of the CPU arm (S1: 0.46-0.61 against 0.79, 58-77 %; a weak win, so do not oversell it) |
| First present | under 1 s (today 703-772 ms on hw) |
| Present p95 | at most 8 ms at 2 tiles (today 4.7-5.6 ms) |
| Runtime fallback | after an injected streak: path label CPU within 3 s of the next keyframe, no `Error` event, no RTSP reconnect, same `FrameSlot`; the second open in Auto stays on CPU |
| 16 tiles | private WS at most 600 MB (today 540.8) and no more than 30 MB growth per tile; record GPU dedicated MB |
| Phase 3 only | copy+upload CPU down at least 80 % (from 0.34-0.41 % normalised to 0.08 % or less), total CPU down at least 0.25 points, RAM not above Phase 1, GPU memory at most +50 MB |

## 7. Risks

- **Silent behaviour change on a mid-stream CPU switch:** a colour mismatch (4.4) and a switch to the sub stream in 4-up layouts (2.5). Both can be tested before shipping.
- **Config downgrade:** `decode = "gpu"` makes an older build back up and reset `config.toml` (4.1). No data is lost, but the settings reset is a surprise.
- **A demotion that never heals:** a driver update fixes a bug but the stream stays on CPU. Mitigation: key by adapter plus driver version, a "Retry GPU" action, and a setting change clears the record.
- **A demotion that is too eager:** a camera that sends bad data (not a GPU fault) would demote a healthy GPU. Count only errors that follow a clean first frame, keep the 50-error streak, and keep network stalls from counting after the first strike.
- **One immediate-context lock:** under `SetMultithreadProtected`, 16 decoder threads may bottleneck on it. Measure; do not pre-engineer.
- **Driver-native crash at open:** cannot be caught and would crash-loop the app. ADR-0030's marker file is the known remedy.
- **Zero-copy:** adds vendor-specific code, adapter matching and GPU synchronisation, and detection still needs CPU frames. It earns its place only with a measured gain.
- **Spike scope:** the S1 numbers come from the spike binary with one counted CPU-path run per cell; the full-app 2-tile numbers agree within about 4 MB. The 16-tile row is informational and has no GPU-memory reading.
- **Unverified camera facts:** the H8c SKU (1080p, 2K 2304x1296, or 4 MP), its codec per stream and its sub-stream size are not confirmed anywhere in the repo (`docs/recon/ezviz-protocols.md:15-17` and `:64`; `docs/spikes/s1-results.md:181-185`, H8c run "not run").

## 8. Open questions

1. **H8c facts (owner):** which SKU and firmware, which codec on the main and sub streams, and what resolutions? An authenticated RTSP DESCRIBE or `ffprobe` answers it, with the verification code kept out of every log. The vendor sheets list H.265 Main and H.264 (`docs/recon/ezviz-protocols.md:64`), both of which a D3D11VA decoder handles; the answer decides whether sub streams are worth hardware decode and which fixtures Phase 0 uses.
2. **`GPU` semantics:** is "never remember a demotion, still show CPU for the session" the wanted meaning, or should `GPU` show an error instead of falling back? ADR-0030's `GPU` falls back and says so.
3. **Config shape:** accept a third `decode` value (older builds reset the file) or add a separate key to keep older builds safe?
4. **Where to persist demotions:** a new data-dir file (recommended) or memory only (simpler, forgets on restart)?
5. **Zero-copy appetite:** if Phase 0 confirms about 7 % of one core at 2 tiles, is the extra complexity wanted at all, or only if 9- and 16-tile layouts are common?
6. **Second backend:** is any non-NVIDIA machine in scope (Intel or AMD)? If not, NVDEC and QSV stay on paper.
7. **ADR placement:** one new ADR (0048) for the policy (Gpu mode, demotion map, in-place reopen), an amendment to ADR-0005's fallback list, and a "runtime failure" step in architecture 4.2.

## Sources and how far each was read

Local: `docs/architecture.md` sections 4.2 and 4.8; ADR-0004, 0005, 0030 and 0035; `docs/spikes/s1-results.md`; `docs/spikes/v1-perf.md`; `docs/recon/ezviz-protocols.md`; the code files cited above; the pinned FFmpeg under `tools/ffmpeg` (CLI queries and headers only; no device was opened and nothing was written there).

Web, accessed 2026-12-06 (HTTP 200 unless noted):

| Source | How it was used |
|---|---|
| FFmpeg doxygen, libavcodec decoding group: https://ffmpeg.org/doxygen/trunk/group__lavc__decoding.html | read the `get_format` / `hw_device_ctx` passage |
| FFmpeg doxygen, `libavutil/hwcontext.h`: https://ffmpeg.org/doxygen/trunk/hwcontext_8h.html | read the `av_hwframe_transfer_data` index entry |
| FFmpeg doxygen, `hwcontext_d3d11va.h`: https://ffmpeg.org/doxygen/trunk/hwcontext__d3d11va_8h.html | read the array-texture paragraph; field docs read in the on-disk header |
| FFmpeg `hw_decode.c` example: https://ffmpeg.org/doxygen/trunk/hw__decode_8c_source.html | checked that it uses `get_hw_format`, `av_hwdevice_ctx_create`, `av_hwframe_transfer_data` |
| FFmpeg wiki HWAccelIntro: https://trac.ffmpeg.org/wiki/HWAccelIntro | **not read**: the server returned an anti-bot challenge page. Nothing is attributed to it; the build's own `-hwaccels` and `-h decoder=` output was used instead |
| Microsoft, D3D11 video decoding in Media Foundation: https://learn.microsoft.com/en-us/windows/win32/medfound/supporting-direct3d-11-video-decoding-in-media-foundation | read the texture-array and `D3D11_BIND_DECODER` passage |
| Microsoft, `ID3D11VideoContext::VideoProcessorBlt`: https://learn.microsoft.com/en-us/windows/win32/api/d3d11/nf-d3d11-id3d11videocontext-videoprocessorblt | read the summary and signature |
| Microsoft, `D3D11_RESOURCE_MISC_FLAG`: https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ne-d3d11-d3d11_resource_misc_flag | read the enum values only |
| Microsoft, `ID3D11VideoDevice::CheckVideoDecoderFormat`: https://learn.microsoft.com/en-us/windows/win32/api/d3d11/nf-d3d11-id3d11videodevice-checkvideodecoderformat | reachable, body not extracted; a pointer to an API the repo already calls |
| Microsoft, `ID3D11Device1::OpenSharedResource1`: https://learn.microsoft.com/en-us/windows/win32/api/d3d11_1/nf-d3d11_1-id3d11device1-opensharedresource1 | reachable, body not extracted; pointer only |
| NVIDIA NVDEC Video Decoder API Programming Guide 13.0: https://docs.nvidia.com/video-technologies/video-codec-sdk/13.0/nvdec-video-decoder-api-prog-guide/index.html | read the overview and the `cuvidCreateDecoder` and post-processing paragraphs; no session limit found in the text searched |
| ffmpeg-next 9.1.0 on docs.rs: https://docs.rs/ffmpeg-next/latest/ffmpeg_next/all.html | item index searched for hardware wrappers: none found |
| rsmpeg 0.18.0+ffmpeg.8.0 on docs.rs: https://docs.rs/rsmpeg/latest/rsmpeg/all.html | item index lists the hw device and frames types |
| Khronos `WGL_NV_DX_interop2`: https://registry.khronos.org/OpenGL/extensions/NV/WGL_NV_DX_interop2.txt | **not read**: HTTP 403 to automated fetch. Row C of 3.4 is design intent to verify, not a quotation |