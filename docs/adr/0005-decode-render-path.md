# ADR-0005: Decode and render: FFmpeg D3D11VA, tile-sized readback, glow upload, CPU fallback

- Status: accepted (with spike gate S1); revised 2026-11-22 after design review; amended 2026-11-23 (G1 raised to 120 MB, then to 125 MB) and 2026-12-08 (GPU mode, GPU picker, mobile decoder choice), see Addenda
- Date: 2026-11-22

## Context

Up to 16 tiles of 2K H.264/H.265 must render within the RAM target (G1: < 80 MB private working set with two 2K streams; internal target 60–65 MB). glow has no zero-copy path from D3D11 textures. A CPU readback of full 2K frames (`av_hwframe_transfer_data`) does not scale to 16 streams ([rust-stack "Decode and the path to the screen"]). CI machines and some PCs have no usable D3D11VA (WARP, missing profiles). `camdeck-media` must not depend on egui or glow, so the media crate can be tested without a window.

## Considered options

1. FFmpeg D3D11VA → `ID3D11VideoProcessor` blit to a **tile-sized** BGRA texture → staging readback into a pooled CPU buffer → the app uploads it to a GL texture.
2. As 1, but share the tile texture with GL through `WGL_NV_DX_interop2` (no readback, no upload).
3. Switch eframe to wgpu (DX12) and import the D3D11 texture.
4. FFmpeg software decode + swscale to a tile-sized BGRA buffer.
5. A native D3D11 swap chain per video area (child window), with egui used only for the chrome.

## Decision outcome

- **Default: option 1.** Media hands frames to the app as the core type `DecodedFrame` through a latest-wins `FrameSlot`; the app owns the GL texture and the upload (architecture §4.2). At 960×540 a tile buffer is about 2 MB.
- **Fallback: option 4**, chosen at runtime per stream (architecture §4.2): `[media] decode = "cpu"` or `CAMDECK_DECODE=cpu`; WARP or software adapter; failed device creation; `CheckVideoDecoderFormat` says no; hw open or first frame fails; failed GPU device recovery (architecture §4.8). On the CPU path, multi-tile layouts always use sub streams. CI runs this path.
- **Option 2 is optional** and only built if S1 shows the readback costs more than about 10 % CPU with two streams.
- **Option 3 (wgpu) is rejected**, not a fallback: its idle footprint alone is about 142 MB on DX12 and about 90 MB on Vulkan, against about 31 MB for eframe/glow ([rust-stack "UI"]). It cannot meet G1 under any knob setting.
- **Option 5 is the escalation path** if S1 still exceeds 80 MB after all knobs. It needs an owner decision (raise G1 or approve option 5), because it changes the UI architecture.

**Spike gate S1** is implementation task 1 and blocks everything else. It builds retina → D3D11VA → VideoProcessor → readback → egui with two tiles on the owner's PC, after the owner's GPU characterisation, and records private working set after 60 s, CPU %, GPU memory and the chosen decode path, for both paths. Go/no-go:

| S1 (hw path, 2 × 2K, after 60 s) | Decision |
|---|---|
| ≤ 65 MB | GO as designed |
| 65–80 MB | GO; apply the RAM knobs in order (architecture §4.6) |
| > 80 MB after all knobs | Stop; owner decision: raise G1 or approve option 5 |
| readback CPU > 10 % | build option 2 and re-measure |

Main/sub selection by tile size keeps layouts with many tiles on sub streams.

## Consequences

- Good: decode and scaling happen on the GPU; only tile-sized buffers cross to the CPU. Media has no UI dependency and is testable headless. Every machine can show video (CPU path).
- Good: GPU device loss is contained in media; the app's GL textures are plain CPU-filled textures and are unaffected (architecture §4.8).
- Bad: one copy per frame per tile (readback + upload), costing some CPU; S1 measures it.
- Bad: `camdeck-media` contains `unsafe` D3D11 code, and GPU vendor differences need testing on the owner's hardware.

## Addendum 2026-11-23: S1 result and owner decision

S1 measured the hw path at 118.1 MB (2 x 2K H.265, knob 3) and 114.0 MB (H.264), against the 80 MB gate; every RAM knob together saved under 2 MB (`docs/spikes/s1-results.md`). The owner chose to **raise G1 to 120 MB** private working set (two 2K streams, after 60 s) instead of option 5. The design above stands unchanged. Two optimisations are recorded as later, non-blocking work: decode the sub stream for small tiles, and share textures through WGL_NV_DX_interop2 (option 2). Wherever this ADR, the architecture or the plan says 80 MB as the gate, read 120 MB.

## Addendum 2026-11-23 (2): G1 measured on hardware, raised to 125 MB

The v1 hardware run (2 tiles, after 60 s) measured 121.6-123.7 MB private working set (`docs/spikes/v1-perf.md`), slightly above the 120 MB gate set in the first addendum. The owner accepts this measured result and **raises G1 to 125 MB** private working set (2 tiles, after 60 s). The design above stands unchanged. Wherever this ADR, the architecture or the plan says 80 MB or 120 MB as the G1 gate, read 125 MB.

## Addendum 2026-12-08: GPU mode, GPU picker and the decoder in use

Owner request: Settings > Advanced > Decoding had no option for GPU. The design above stands; this adds a choice on top of it. Spec: `docs/superpowers/specs/2026-12-08-gpu-decode-choice.md`.

### Modes and fallback rules

`[media] decode` is `Auto | Gpu | Cpu` in memory.

- **Auto** is the behaviour above: the hardware path when an adapter can decode the stream, otherwise the CPU. The fallback is quiet (information in the status line, no warning colour).
- **Gpu** always tries the hardware decoder on the chosen adapter. If it cannot open (codec or profile not supported, adapter gone, driver error, no first frame, device lost and recovery gave up), the stream falls back to the CPU so video keeps playing, and the reason is shown as a warning. There is one fallback per stream open and no retry loop. The next open (reconnect, stream switch, setting change) tries the GPU again.
- **Cpu** never touches the GPU device.
- `CAMDECK_DECODE=cpu` still wins over every mode (reason "forced by CAMDECK_DECODE").

Every way to land on the CPU has a typed reason (`CpuReason`). Each tile reports its decode path, the adapter name on the GPU, and the reason on the CPU. The Settings status line summarises the tiles ("Now: GPU (...) on 3 of 4 cameras; 1 on CPU: ..."), and the F3 overlay shows the decoder per tile.

### Adapter choice

- `[media] decode_adapter` is an optional string. `None` is the system default, the first hardware adapter in DXGI order, as before. Auto and Gpu both use it.
- The id is stable across boots: lowercase hex `vendor-device-subsys-revision` (for example `10de-2484-146b1458-a1`), plus `#n` for the n-th identical card (n >= 1). It has no LUID.
- If the saved id is not present, Peeper uses the default adapter and the status line says "Chosen GPU not found, using <name>". The saved value is kept, so the choice applies again when the card returns.
- Adapters are enumerated once at startup with DXGI, hardware only (WARP and software adapters are skipped), off the UI thread, and delivered to `AppState` by a message. Enumeration creates no device, so it holds no GPU memory.
- A mode or adapter change restarts the running tiles so it takes effect at once. A tile that is recording or talking is skipped (its next open takes the new decoder), and a restarted tile keeps the password typed for the session. An adapter change recreates the process-wide `DeviceManager` on the new adapter.

### On-disk encoding

On disk `decode` stays `auto` or `cpu`. GPU mode is written as `decode = "auto"` plus `decode_force_gpu = true` (the flag is omitted when false). A build from before this change fails to parse `decode = "gpu"` and would treat the whole file as corrupt and reset it to defaults. With the flag it sees only unknown keys and warns. Such a build runs the GPU choice as Auto. On read, `cpu` wins over the flag, and a hand-written `decode = "gpu"` is still accepted but never written. No schema bump: the new key and the new value are additive.

### Mobile

- **Android** decodes with MediaCodec and gets `Auto | Hardware | Software`. Auto and Hardware use the default decoder for the MIME type, which is hardware where the phone has one. Software uses a software-only decoder (`c2.android.*`, `OMX.google.*`). If the requested kind cannot open, the other kind is used and the reason is shown (a warning for Hardware and Software, quiet for Auto). Settings and the single-camera screen name the decoder in use.
- **iOS** plays through `AVSampleBufferDisplayLayer`, so VideoToolbox picks the decoder. There is no software choice to offer, so Settings shows the decoder read-only.

### RAM (G1)

Nothing is allocated per frame: the status data is a few small values per tile, and enumeration holds no device. Measuring the private working set before and after on real hardware is left to the owner's PC.

### Rejected alternatives

- Write `decode = "gpu"` on disk. A downgrade would reset the config. See the on-disk encoding.
- Key the adapter by LUID. It changes across boots, so the saved choice would break.
- A per-camera decoder choice, GPU load balancing and choosing the render adapter. Out of scope.

## Sources

[rust-stack "Decode and the path to the screen", "UI", "What to measure first"], architecture §4.2, §4.6, §4.8.
