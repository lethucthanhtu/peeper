# Sharper digital zoom: upscaling options for live tiles

- Status: research note; the decision is the proposed [ADR-0053](../adr/0053-zoom-sharpening.md). No product code changed.
- Date: 2026-12-07 (owner wave 6, item 10).
- Question: when the user zooms a live tile (`ui/zoom.rs`), how do we get a sharper picture than the plain bilinear stretch we show today?

## 1. Summary

1. **The renderer is glow (OpenGL), not wgpu.** `Cargo.toml:55` enables eframe `glow` only, and ADR-0005 rejects wgpu (+54 MB private working set, +218 MB GPU in spike S1). "GPU shaders in the egui wgpu path" therefore means a glow `PaintCallback` with GLSL, or it means reopening ADR-0005. Every GPU option below is written for glow.
2. **The biggest loss is not the stretch, it is the decode size.** The decoder scales each frame to the *tile size* before the app sees it (`physical_size` and `set_target` in `ui/grid.rs:107,512`; `decode_hw.rs` blits to a tile-sized BGRA texture; `decode_cpu.rs:224` uses `SWS_BILINEAR`). `zoom.uv_rect()` then magnifies a sub-rectangle of that small texture (`ui/tile.rs:664`, `paint_picture`). At 4x zoom in a 960x540 tile the user sees 240x135 real pixels stretched four times, even though the camera sent 2560x1440. No upscaler can recover that; it only guesses. Cropping the *source* before scaling gives real detail for free.
3. **Recommendation.** (a) Default **auto**: when a tile is zoomed above 1.25x, ask the decoder for the zoom crop of the source at tile size (a crop-aware decode target; `VideoProcessorSetStreamSourceRect` is already called in `decode_hw.rs:381`, and `sws_scale` takes a source slice on the CPU path). (b) Add a cheap GLSL pass in the glow callback, **Lanczos-2/bicubic resample plus CAS-style sharpen**, for the part that crop-decode cannot cover (source fully used, zoom still above 1x on a low-resolution sub stream). (c) **Do not ship ONNX super-resolution now**; keep it as an opt-in experiment per focused tile, off by default. Details in section 6.

## 2. How the picture reaches the screen today

| Step | Where | Fact |
|---|---|---|
| Decode target | `ui/grid.rs:107-130` | `physical_size(cell, ppp)`; the target is the whole cell, the decoder fits the frame inside it |
| Scale | `decode_hw.rs` (D3D11 VideoProcessor), `decode_cpu.rs:224` (`SWS_BILINEAR`) | Down to tile size, BGRA |
| Upload | `gl_upload.rs` | One RGBA8 texture per tile, `LINEAR` min/mag |
| Zoom | `ui/zoom.rs`, `ui/tile.rs:664` | `TileZoom { scale 1..8, center }` becomes a `uv` rect on a mesh |
| Stream choice | `media/select.rs` | 9- and 16-up use the sub stream; one-up and fullscreen use main |

Consequence: in a grid the sub stream is often 640x360 or smaller, so zoom starts from very little detail. In fullscreen the tile is capped at screen size: a 4x zoom on a 2560x1440 main stream shown on a 1080p screen displays a 480x270 patch of the 1920x1080 decoded picture, while the source holds 640x360 real pixels for that same region. Source detail is thrown away before the zoom happens.

## 3. Options compared

Latency figures marked "measured" come from the throwaway bench in section 4 (i5-13600K, 14 cores, single run process, release build, FFmpeg n9.0.2 BtbN LGPL, tract 0.23.11). GPU figures are not measured (the bench has no GL context); they are order-of-magnitude estimates from the shader's arithmetic and published vendor claims and must be confirmed in a live check.

| Option | Quality | Latency per frame | CPU / GPU cost | Licence | Binary size | Fit in glow + egui |
|---|---|---|---|---|---|---|
| A. Crop-aware decode (scale the zoom crop of the source to tile size) | Best: real source pixels, no hallucination | No extra pass; the scaler already runs. GPU VideoProcessor crop is free; CPU `sws` on a crop is cheaper than full-frame | None extra | n/a | 0 | Media gets a `crop` field next to `TileSize`; app sends it when zoom changes. Touches `camdeck-media` and `FrameSlot` (the frame must say which crop it shows, so the UV math stays right) |
| B. GLSL bicubic (Catmull-Rom, 4 taps with bilinear trick) | Smooth, mild ringing, no new detail | well under 0.1 ms estimated | GPU only, trivial | own code | ~30 lines | `egui_glow::CallbackFn` draws a quad into the tile rect |
| C. GLSL Lanczos-2/3 | Crisper edges than bicubic, some ringing | about 0.1 ms estimated (16 or 36 taps) | GPU only | own code | ~50 lines | Same |
| D. GLSL CAS-style sharpen after B or C | Restores local contrast; amplifies noise and compression blocks at high strength | well under 0.1 ms estimated | GPU only | MIT (AMD CAS) | ~40 lines | Same shader, second term; no extra target needed if folded in |
| E. FSR1 (EASU then RCAS) in GLSL | Best classical spatial upscaler, edge-directed, good on 1.5x-2x; RCAS sharpens | two passes, about 0.2-0.5 ms estimated at 1080p output | GPU only, needs an intermediate FBO | MIT, [GPUOpen](https://gpuopen.com/fidelityfx-superresolution/) | ~700 lines of GLSL (EASU 12 taps) | Doable with glow, but the callback must manage FBO, viewport, program and blend state, then restore egui's state. Higher risk than C+D for little visible gain on noisy camera video |
| F. FFmpeg swscale `lanczos`/`spline` on the zoomed crop (CPU) | Same class as C; good | measured: see table below | CPU only, scales with area | LGPL FFmpeg we already ship | 0 | Runs in the decode thread, so it is option A with a better filter than bilinear |
| G. ONNX super-resolution (ESPCN, FSRCNN, Real-ESRGAN-lite) | Learned; on clean text and edges it can add detail, on noisy H.264/H.265 low light it invents texture and amplifies blocks | measured on tract CPU: 100-2200 ms (below), far over a 33 ms frame | Heavy CPU; DirectML would move it to the GPU | model-dependent; tract MIT/Apache, ORT MIT | tract is already linked; ORT adds a runtime DLL | Result must be re-uploaded as a texture; latency means a stale frame, so only usable on a frozen or throttled view |

### 3.1 FFmpeg swscale on a 1080p crop (measured)

Input 1920x1080 BGRA rawvideo (`testsrc2`), crop 960x540 from the centre, scale to 1920x1080 BGRA (a 2x zoom drawn full size), 300 frames, null muxer. `utime` is CPU time of the whole `ffmpeg` process (several threads), `fps` is end-to-end.

| Filter | fps | CPU time for 300 frames |
|---|---|---|
| crop only (baseline, no scale) | about 86 | 2.9 s (mostly the rawvideo read) |
| `bilinear` | about 76 | 7.5 s |
| `bicubic` | about 50 | 10.8 s |
| `lanczos` | about 54 | 13.8 s |
| `spline` | about 81 | 19.2 s |

The baseline already costs 2.9 s (reading 8 MB per frame from a pipe), so the filter-only cost is the difference: bilinear about 15 ms of CPU per frame, bicubic about 26 ms, lanczos about 36 ms, spline about 54 ms. These are numbers for a 2 MP output; a 960x540 tile output (0.5 MP) is about 4x cheaper, so lanczos at tile size is about 9 ms CPU per frame per zoomed tile. (The 480x270 to 960x540 run did 110 fps end to end, with 2.4 s of user time for 300 frames, about 8 ms per frame.) That is affordable for one focused tile, not for 16.

### 3.2 ONNX super-resolution on tract (measured)

Throwaway models with the real layer shapes but random weights (latency does not depend on weights), 1-channel for ESPCN and FSRCNN (they work on luma), 3-channel for the "compact" nets, x2 output, fp32, tract 0.23.11 `into_optimized`, median of 15 runs after 2 warm-ups.

| Network (layer shape) | Input 480x270 | Input 960x540 |
|---|---|---|
| ESPCN (5x5x64, 3x3x32, subpixel) | 118 ms | 562 ms |
| FSRCNN (d=56, s=12, m=4) | 160 ms | 834 ms |
| Compact 8 layers x 32 channels (Real-ESRGAN-lite scale) | 352 ms | 1530 ms |
| Compact 16 layers x 64 channels (about SRVGGNetCompact-class) | 2160 ms | not run |

Even the smallest model needs 3-4 frames of budget at 480x270 on a 14-core desktop CPU, and the numbers grow with area. tract is not the limiting piece alone: these networks are convolution-bound, and a CPU simply lacks the throughput. Real-time needs a GPU runtime (ONNX Runtime with the DirectML provider through the [`ort`](https://github.com/pykeio/ort) crate, or a custom compute shader port of ESPCN), which adds the ORT DLL (tens of MB on disk, an estimate, not measured here) and GPU memory. That fights G1 (125 MB private working set) and the "lightweight" goal.

The trained models would behave as follows (from the model cards, not measured here): ESPCN ([Shi et al. 2016](https://arxiv.org/abs/1609.05158)) and FSRCNN ([Dong et al. 2016](https://arxiv.org/abs/1608.00367)) are tiny (tens of thousands of parameters) but trained on clean bicubic-downscaled images, so on real camera compression they add little; [Real-ESRGAN](https://github.com/xinntao/Real-ESRGAN) (BSD-3-Clause) and its compact `realesr-general-x4v3` model are trained against real degradations and look better on video, but they are the largest of the above and tuned for x4.

## 4. Method and limits of the bench

- Throwaway code in `E:\Applications\CargoTarget\camdeck\scratch\upscale` (not in the repo): `ffmpeg.exe` from `tools/ffmpeg`, a 40-line tract program, and a Python-generated ONNX graph per row. Nothing was added to the repo or to C:.
- Synthetic input, so quality was **not** judged by eye or by PSNR; the quality column is from the algorithms' known behaviour and the cited sources. Quality on real H8c footage must be judged in a live check.
- Single machine, one run each; treat the numbers as +/-25 %.
- GPU shader costs are estimates, see section 3.

## 5. How a glow callback would work

- `egui::PaintCallback` with `egui_glow::CallbackFn` runs raw GL inside the egui frame with the tile's clip rect set. It needs the tile texture's native GL id, which `gl_upload.rs` already owns (`TileTexture`).
- The tile picture is currently an egui mesh with rounded corners (`picture_outline`, `ui/tile.rs`). A callback draws a plain quad, so the rounded clip must be kept: either keep the mesh and swap only the fragment shader (not possible in egui without a callback), or draw the callback quad then paint the corners over it with the background colour. This is the main UI cost of options B to E.
- Single-pass B/C/D need no framebuffer. E (EASU then RCAS) needs one intermediate texture per focused tile and state save/restore. Prefer single-pass.
- Only the focused/zoomed tile should use the callback; unzoomed tiles keep the existing mesh path, so the cost and the risk are limited to zoomed tiles.
- Shader work is per painted frame, not per decoded frame, so it should be skipped while the tile is not repainting (existing Eco repaint throttling applies).

## 6. Recommendation

| Layer | Default | When active | Budget |
|---|---|---|---|
| Crop-aware decode (A) | **Auto, on** | `zoom.scale > 1.25`, tile visible, one tile or the focused tile of a grid | Zero extra passes; cap the crop's source area so it never exceeds the unzoomed decode cost |
| Lanczos + CAS sharpen shader (C+D) | **Auto, on** | `zoom.scale > 1.25` and tile is the zoomed one | GPU < 0.5 ms per zoomed tile; none when no tile is zoomed |
| swscale `lanczos` for the CPU decode path (F) | Auto, only on CPU decode path | same condition, only the focused tile | CPU about 9 ms per frame at tile size; fall back to bilinear if the decoder thread falls behind the frame rate |
| FSR1 (E) | Off, not built | n/a | Revisit only if C+D look soft on real footage |
| ONNX SR (G) | **Off**, hidden experimental setting | Only the focused tile, only above 2x, only on a paused or 5 fps throttled view | Needs a GPU runtime; do not run on CPU |

Reasons:
- A beats every upscaler because it adds real information; the others only redistribute what the tile texture holds.
- C+D is the cheapest visible improvement for the case A cannot help (the source is already fully used), and it is small, our own code, with no licence problem (AMD CAS is MIT if we port its formula).
- Settings: one switch, "Sharper zoom" (Auto / Off), under video. Off restores today's bilinear. No "strength" slider in v1; a fixed CAS strength of about 0.4 is a starting guess for the live check.
- Auto never applies to unzoomed tiles, so the 125 MB RAM goal and the idle CPU budget are untouched. Option A adds one more per-tile crop value, not a new buffer.

## 7. Work breakdown if the owner accepts the ADR

1. `camdeck-media`: add `crop: Option<NormRect>` to the target (set with `set_target`), apply it in `decode_hw.rs` (source rect) and `decode_cpu.rs` (`sws_scale` slice), and stamp the frame with the crop it shows. Tests: pure crop math and a fake-decoder integration test.
2. App: send the crop from `TileZoom` with hysteresis (resize only after the user pauses, about 150 ms) so wheel zoom does not thrash the decoder, and map UVs relative to the stamped crop (a frame decoded for an older crop must still draw correctly).
3. Glow callback with Lanczos + CAS for zoomed tiles; a golden-image test of the shader math on the CPU side and a live check on the owner's PC.
4. Setting, user-guide line, changelog.

Open risks: the hysteresis (a zoom change shows a low-quality frame until the new crop arrives, so keep the old uv mapping until then); the sub stream in grids may be too small to benefit, so zoom on a grid tile may also want a switch to the main stream (the runner already can upgrade in the background, `runner.rs`).

## 8. Sources

- AMD FidelityFX Super Resolution 1 (EASU, RCAS; MIT): https://gpuopen.com/fidelityfx-superresolution/ and https://gpuopen.com/manuals/fidelityfx_sdk/techniques/super-resolution-spatial/
- FSR1 algorithms overview: https://deepwiki.com/GPUOpen-Effects/FidelityFX-FSR/2.1-easu-and-rcas-algorithms
- AMD FidelityFX CAS: https://gpuopen.com/fidelityfx-cas/
- Real-ESRGAN: https://github.com/xinntao/Real-ESRGAN
- ESPCN: https://arxiv.org/abs/1609.05158; FSRCNN: https://arxiv.org/abs/1608.00367
- tract: https://github.com/sonos/tract; ONNX Runtime Rust bindings (`ort`): https://github.com/pykeio/ort; DirectML provider: https://onnxruntime.ai/docs/execution-providers/DirectML-ExecutionProvider.html
- FFmpeg scaler flags: https://ffmpeg.org/ffmpeg-scaler.html
- egui_glow paint callbacks: https://docs.rs/egui_glow/latest/egui_glow/struct.CallbackFn.html
- Repo: ADR-0005, `docs/research/gpu-decoding.md`, `ui/zoom.rs`, `ui/grid.rs`, `ui/tile.rs`, `gl_upload.rs`, `camdeck-media` decoders.

The web sources above were found by search; only the GPUOpen and DeepWiki pages were returned and read in this session. The other links are well-known project pages cited for their licence and model facts and were not re-read here.

## GPU super-resolution spike (2026-12-08)

- Status: spike, measurement only. No product code, `Cargo.toml`, `deny.toml` or build changed; nothing shipped. Follows [ADR-0053](../adr/0053-zoom-sharpening.md) decision 4 ("revisit ONNX as an opt-in experiment on a paused view").
- Question: is ONNX Runtime with the DirectML execution provider (Path A), or a hand-written ESPCN fragment shader in the glow renderer (Path B), viable for a learned 2x/4x upscale of a zoomed tile, and what would the owner have to accept to ship it?

### Summary

1. **Latency is no longer the problem on a GPU; memory, DLL weight and licence are.** On this machine ESPCN x2 runs in 1.0 ms (480x270 input) and 3.7 ms (960x540) through ORT + DirectML, and even Real-ESRGAN `general-x4v3` takes 6 ms (240x135 to 960x540) and 22 ms (480x270 to 1920x1080). Section 3.2 above (tract, 118-2160 ms) overstated the CPU cost: ORT's own CPU provider runs ESPCN x2 at 480x270 in 9.6 ms (on 14 cores).
2. **The cost of DirectML is a fixed footprint**: about +125 MB private working set and about 23 MB of VRAM the moment a session exists (measured with a 16x16 model), about 0.4-0.7 s to create the session, and 39.6 MB of DLLs on disk. The G1 target is 125 MB private working set for the whole app, so the runtime alone costs as much as the budget.
3. **Quality on the only footage available (synthetic fixtures) does not justify it.** The small SR nets (ESPCN, FSRCNN) are no better than Lanczos (PSNR within 0.1-0.6 dB, below Lanczos in all 6 cases); `general-x4v3` is sharper-looking on edges but erases the sensor-noise texture and invents worm-like patterns on the checkerboard noise. Crop-aware decode (ADR-0053 decision 1) gives real detail that no model matches.
4. **Recommendation:** keep ONNX out of the default build. See "Recommendation and owner decisions" below.

### Method

- Machine: Intel Core i5-13600K (14 cores, 20 threads), 31.7 GB RAM, NVIDIA GeForce RTX 5070 (12 GB, driver 621.47), Windows 11 Pro 10.0.26340. Display GPU is the same card; no integrated or low-end GPU was tested.
- Software (all on E:, in a throwaway folder `E:\Applications\CargoTarget\camdeck\tmp\sr-spike`, not in the repo): Python 3.13 venv, `onnxruntime-directml` 1.24.4 (Python wheel; its `onnxruntime.dll` is the DML build), Microsoft.AI.DirectML 1.15.4 NuGet package (read for licence and DLL size), psutil, Pillow, numpy.
- Models. There was no ready ESPCN or FSRCNN ONNX, so the real pretrained weights of the OpenCV `dnn_superres` models (TensorFlow `.pb`: `fannymonori/TF-ESPCN` `ESPCN_x2.pb`, `Saafke/FSRCNN_Tensorflow` `FSRCNN_x2.pb`) were parsed from the GraphDef protobuf and written as ONNX (HWIO to OIHW, `DepthToSpace` in DCR mode, PReLU for FSRCNN). Real-ESRGAN `realesr-general-x4v3.pth` (SRVGGNetCompact, 32 conv layers) was exported with PyTorch. All are fixed-shape fp32. ESPCN and FSRCNN work on the Y channel only (the app would keep chroma bicubic); `x4v3` is RGB and 4x only.
- Latency: `session.run` with a random tensor of the model's input shape, 10 warm-up runs, then 120 timed runs for ESPCN/FSRCNN and 100 for `x4v3` on DML. CPU `x4v3` is much slower, so only 30 (240x135) and 15 (480x270) runs were timed. Median and p95 over the timed runs. DML session: `enable_mem_pattern=False`, sequential execution. ORT CPU provider with default threading (all cores); CPU utilisation was not recorded.
- RAM: private working set (USS, psutil) of the process after the runs minus the process after `import onnxruntime` (about 29 MB); one model per fresh process, one heavy process at a time. VRAM: per-process "GPU Process Memory\Dedicated Usage" counter, with the `nvidia-smi` memory.used delta shown as a cross-check. First run (kernel compile) is reported separately.
- Quality: frames at t=2 s and 6 s of `tests/fixtures/media/hevc-1440p.mp4` and `h264-720p.mp4` (ffmpeg PNGs). The decoder's tile picture is a 960x540 Lanczos downscale; a 480x270 window of it is shown at 960x540 (2x zoom), and a 240x135 window (4x zoom). Windows: "centre" and "detail" (checkerboard and colour ramp). Panels: bilinear, Lanczos (PIL), ESPCN, FSRCNN, `x4v3` (2x: 480x270 in, 1920x1080 out, Lanczos down to 960x540; 4x: 240x135 in), and "crop_aware_ref" (the same window cut from the full-resolution source and Lanczos-scaled to 960x540, i.e. what ADR-0053 decode gives).
- Limits: one machine, one run each; treat latency as +/-25 %. The fixtures are synthetic (colour bars, noise-filled checkerboard, a ramp, a dotted curve), not camera footage; **quality was judged by eye on them and by PSNR on a degrade-then-upscale test, not on real H8c video**. PSNR was computed against the ground-truth 960x540 crop after a bicubic downscale (2x or 4x).

### Results (RTX 5070, DirectML 1.15.4, ORT 1.24.4)

Median ms per frame (p95 in brackets); RAM is the private working-set increase of the process; VRAM is the process's dedicated GPU memory (`nvidia-smi` delta in brackets).

| Model, input to output | DML ms | DML RAM | DML VRAM | CPU ms | CPU RAM | Model file |
|---|---|---|---|---|---|---|
| ESPCN x2, 480x270 to 960x540 | 0.99 (1.21) | +160 MB | 147 MB (135) | 9.6 (12.8) | +117 MB | 0.08 MB |
| ESPCN x2, 960x540 to 1920x1080 | 3.72 (4.68) | +175 MB | 347 MB (357) | 40.8 (49.4) | +452 MB | 0.08 MB |
| FSRCNN x2, 480x270 to 960x540 | 1.18 (1.49) | +198 MB | 145 MB (128) | 40.7 (56.6) | +181 MB | 0.03 MB |
| FSRCNN x2, 960x540 to 1920x1080 | 5.25 (6.43) | +178 MB | 347 MB (346) | 178 (228) | +706 MB | 0.03 MB |
| Real-ESRGAN x4v3, 240x135 to 960x540 | 6.02 (6.80) | +198 MB | 115 MB (105) | 187 (340) | +57 MB | 4.6 MB |
| Real-ESRGAN x4v3, 480x270 to 1920x1080 | 22.5 (24.3) | +211 MB | 189 MB (174) | 1020 (1489) | +195 MB | 4.6 MB |

- Fixed DirectML overhead, measured with a 16x16 ESPCN: session create 0.59 s, **+131 MB private working set, 23 MB VRAM**, 0.12 ms per run. So most of the RAM column is the runtime, not the model; the CPU provider needs only +4 MB for the session itself, and its RAM column is activation buffers.
- First DML run: 4-9 ms for most rows, but 170 ms for ESPCN at 960x540 (kernel compilation). Session create 0.4-0.7 s per model and shape. Models are fixed-shape, so each zoom window size needs its own session, or a padded canonical size.
- Effective throughput of the DML ESPCN: 5.5 GFLOP in 0.99 ms is about 5.5 TFLOPS, so the card is lightly loaded; a weaker or integrated GPU would be several times slower. Not measured.
- Not in these numbers: upload of the Y plane, read back of the result and re-upload as a GL texture (about 0.5 to 2 MB each way for 480x270 to 960x540 luma/BGRA, small but unmeasured), and CPU load while the CPU provider runs all cores.
- The earlier tract numbers (section 3.2, 118 ms for ESPCN at 480x270) were 12x slower than ORT's CPU provider for the same layers. tract is the wrong yardstick for a CPU path; with ORT, ESPCN at 480x270 fits a 30 fps budget on this CPU while using many cores.

### Disk size

| File | Size |
|---|---|
| `DirectML.dll` (x64, 1.15.4) | 18.5 MB (18,527,768 bytes) |
| `onnxruntime.dll` (DirectML build, 1.24.4) | 21.1 MB (21,111,840 bytes) |
| `onnxruntime_providers_shared.dll` | 21.5 KB |
| **Total DLLs** | **about 39.6 MB** |
| Models (ESPCN + `x4v3`) | about 4.7 MB |

A CPU-only ORT build would be smaller; it was not downloaded or measured. Windows ships an inbox `DirectML.dll`, but ORT's DirectML provider is built against a redistributable version; whether the inbox one is new enough was not tested.

### Path B: ESPCN as a GLSL fragment shader (analytic, not measured)

ESPCN x2 as shipped: 5x5x1x64, 3x3x64x32, 3x3x32x4 convolutions plus a depth-to-space, which is 1,600 + 18,432 + 1,152 = **21,184 multiply-adds per input pixel**.

| Input | Pixels | MACs | FLOP (2 per MAC) |
|---|---|---|---|
| 480x270 | 129,600 | 2.75 G | 5.5 G |
| 960x540 | 518,400 | 10.98 G | 22 G |

- On this card the ideal at 30 TFLOPS fp32 is 0.2 ms and 0.7 ms. The DML measurement above shows about 5.5 TFLOPS effective, so a shader port should land around 1-4 ms here if it is as efficient as DML and several times worse if not. It cannot use tensor cores or fp16 matrix units from GLSL. On an integrated GPU (below 1 TFLOPS) the same shader would take tens of ms.
- The cost is memory traffic, not arithmetic: the 64-channel intermediate is 16.6 MB at 480x270 (66 MB at 960x540; the 32-channel one is half of that) in fp16, and each layer must be a separate render pass writing RGBA16F layers (16 slices per 64 channels), then read back as texture arrays. That is 3 passes plus a depth-to-space pass, an FBO and per-pass state save and restore in the egui_glow callback (section 5 above), which is the risky part, not the maths.
- Weights (about 20k floats) go into a uniform buffer or a small texture; OpenGL 3.3 (glow's baseline) has no compute shaders, so everything must be fragment passes. ESPCN has no GAN or training licence problem (Apache-2.0 weights, section Licences).
- Verdict: no DLL, no runtime and no 125 MB fixed overhead, but 1-2 weeks of engineering plus a live-GPU matrix test (NVIDIA, AMD, Intel), for a gain that the quality check below says is small. A prototype was skipped as the brief allowed.

### Quality notes (by eye and PSNR)

Images in `E:\Applications\CargoTarget\camdeck\tmp\upscale-shots\ai-spike\` (not in the repo): `sheet_<frame>_<window>_<2x|4x>.png` is a labelled contact sheet of the sharpest 240x135 detail region shown at 2x nearest-neighbour for every method; `<frame>_<window>_<zoom>_<method>.png` are the full 960x540 panels. Frames: `hevc1440_t2`, `hevc1440_t6`, `h264720_t6`.

- **Bilinear and Lanczos**: bilinear is soft; Lanczos is visibly crisper at the checkerboard edges and the ramp, with mild ringing, and it keeps the noise texture inside the squares.
- **ESPCN and FSRCNN (x2)**: very close to Lanczos. A slightly cleaner staircase on the diagonal ramp, a little more local contrast, and a faint extra halo on the colour edges. FSRCNN is nearly indistinguishable from ESPCN. They add no new detail on these frames; the noise squares stay as blurred as in Lanczos.
- **Real-ESRGAN x4v3**: the most different. Edges and the ramp look smooth and clean, but the noise in the checkerboard squares is erased (this model was trained to denoise) and on the 720p H.264 frame it paints worm-like, hallucinated patterns inside some squares and washes out the pink squares. On the 4x zoom the squares look sharp and tidy but they are not what the source contains. That is the camera-footage failure mode ("it invents texture") that section 3.2 predicted.
- **Crop-aware reference**: shows the real noise grain, the real stair-stepped diagonal and the true edge positions. It is clearly the best on every frame, at no model cost.

PSNR against ground truth (dB, higher is better; degrade by bicubic downscale, then upscale; six cases = three frames x two windows, ranges shown):

| Method | 2x zoom | 4x zoom |
|---|---|---|
| Bilinear | 27.5 to 32.5 | 24.2 to 28.7 |
| Lanczos (PIL) | 28.7 to 34.4 | 25.0 to 29.5 |
| ESPCN | 28.6 to 33.8 | n/a |
| FSRCNN | 28.5 to 33.8 | n/a |
| Real-ESRGAN x4v3 | 24.9 to 31.2 | 20.5 to 27.4 |

ESPCN and FSRCNN beat bilinear by 0.9 to 1.6 dB but sit 0.1 to 0.6 dB below Lanczos; the 20-30 dB range is dominated by the incompressible noise of the fixtures. `x4v3` scores lowest because it removes noise, which PSNR counts as error; that is not proof it looks worse to a person, but on these frames it did not look more faithful either. **The fixtures are synthetic, so none of this predicts real camera video** (low-light noise, H.265 blocking, text and faces); a real-footage check is the only way to settle the quality question.

### Licences

| Item | Licence | Note |
|---|---|---|
| ONNX Runtime (`onnxruntime.dll`, wheel and NuGet) | MIT (Microsoft) | Fits `deny.toml` allow list |
| DirectML (`DirectML.dll`, NuGet Microsoft.AI.DirectML 1.15.4) | **Microsoft Software License Terms, proprietary** (`license type="file"`, `LICENSE.txt`), not OSI | Section 1(a) lets you "copy and distribute the software ... in applications and services you develop in the build with Machine Learning tools and frameworks, and/or games that run on Windows and Xbox", only for Windows and Xbox. Section on data collection: the software "may collect information about you and your use of the software, and send that to Microsoft". Binding arbitration and class-action waiver for US users, no reverse engineering, no stand-alone redistribution. Needs a lawyer's read before bundling in a public-source MIT project |
| `ort` crate (pykeio, 2.0.0-rc.15 at time of check) | MIT OR Apache-2.0 | Pre-release (release candidates only); features `load-dynamic` (load `onnxruntime.dll` at run time, no static link) and `download-binaries` (build-time download, a supply-chain and offline-build concern) |
| ESPCN weights `fannymonori/TF-ESPCN` | Apache-2.0 | Original ESPCN paper by Shi et al. 2016 |
| FSRCNN weights `Saafke/FSRCNN_Tensorflow` | Apache-2.0 | |
| Real-ESRGAN `realesr-general-x4v3` | BSD-3-Clause (`xinntao/Real-ESRGAN`) | Training data licence of the weights was not checked |

`cargo deny` reasoning (not run; no cargo build allowed in this spike): adding `ort` would pull its own crate licences (MIT OR Apache-2.0 passes) and its dependency set (`ort-sys`, which with `download-binaries` fetches Microsoft binaries and needs a TLS stack at build time, to be checked against the TLS bans in `deny.toml`, ADR-0012). With `load-dynamic` and no `download-binaries`, no TLS crate is needed. The DirectML and ORT DLLs are not crates, so `cargo deny` does not see them: their licence would have to be recorded by hand (third-party notices, installer) and the `all-features = true` graph must be rechecked. wgpu stays banned; DirectML would be the only route to the GPU outside glow.

### Recommendation and owner decisions

**Recommendation.** Do not ship ONNX super-resolution in v1 and do not add the ORT or DirectML DLLs to the default install: they cost 39.6 MB of disk and about 125 MB of private working set plus about 23 MB of VRAM as soon as one session exists, they add a proprietary licence with data-collection terms to a public MIT project, and on the available footage the small models are not better than the Lanczos + CAS pass the app already has (ADR-0053), while the strong model hallucinates. Keep crop-aware decode and the Lanczos/CAS shader as the zoom story. If an AI option is wanted later, make it an opt-in, separately downloaded add-on, used only on a paused or throttled view, with `ort` in `load-dynamic` mode so the main binary never links it.

**What the owner needs to decide**

1. Whether an optional add-on that costs about 125-200 MB of RAM and about 40 MB on disk is acceptable when it is on, given goal G1 (125 MB private working set), or whether the app must stay GPU-runtime free.
2. Whether Peeper may redistribute `DirectML.dll` at all (proprietary terms, data collection, US arbitration clause, Windows-only). If yes, a lawyer's review first; if not, only the ORT CPU provider remains, which is MIT but slower (9.6 ms ESPCN at 480x270 on a 14-core CPU, 1 s for `x4v3`).
3. Whether to depend on a pre-release crate (`ort` 2.0.0-rc.x) or on the C API through a thin hand-written loader.
4. Whether quality is worth a real-footage check first: run ESPCN and `x4v3` on a few minutes of H8c low-light footage with the owner. That is a half-day job and decides whether anything above matters.
5. Whether Path B (GLSL ESPCN, no DLL, about 1-2 weeks, GPU matrix) is worth building instead, given the modest quality gain over Lanczos in this spike.

**Not measurable here**: quality on real camera footage; behaviour on AMD, Intel or integrated GPUs and on a lower-end CPU; CPU utilisation of the ORT CPU provider; GPU time of the GLSL port; the end-to-end texture upload and readback cost; whether the inbox Windows `DirectML.dll` is usable; the size of a CPU-only ORT build; and any `cargo deny` or `cargo build` result for the `ort` crate.
