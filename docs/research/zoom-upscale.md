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
