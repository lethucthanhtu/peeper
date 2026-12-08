# Explicit GPU decoding, GPU picker and "what is decoding now"

Date: 2026-12-08. Lane: w13-claude-gpu-decode. Owner request: "Settings > Advanced > Decoding
has no option for GPU."

## Problem

`DecodeMode` is `Auto | Cpu`. Auto prefers the D3D11VA path on the first hardware DXGI
adapter and quietly falls back to the CPU. The user cannot force the GPU, cannot pick which
GPU decodes, and cannot see which decoder is running.

## Decisions

1. `DecodeMode` becomes `Auto | Gpu | Cpu` (serde `auto`, `gpu`, `cpu`). No schema bump: the
   new value and the new optional key are additive; old files load unchanged (test it).
2. Meaning of the modes:
   - **Auto**: as today. GPU when a hardware adapter can decode the stream, otherwise CPU.
     A fallback is quiet (info in the status line, no warning colour).
   - **GPU**: always try the hardware decoder on the chosen adapter. If it cannot open
     (codec or profile not supported, adapter gone, driver error, no first frame, device
     lost and recovery gave up) the stream falls back to CPU so video keeps playing, and
     the reason is shown as a warning in the status line. No retry loop: one fallback per
     stream open; the next open (reconnect, stream switch, setting change) tries again.
   - **CPU**: as today, never touches the GPU device.
   - `CAMDECK_DECODE=cpu` still wins over every mode (dev override), reason "forced by
     CAMDECK_DECODE".
3. `MediaConfig.decode_adapter: Option<String>` (serde default, skipped when `None`).
   `None` = system default (first hardware adapter in DXGI order, as today). Used by Auto and
   GPU. The id is stable across boots: lowercase hex `vendor-device-subsys-revision`
   (`10de-2484-146b1458-a1`), plus `#n` for the n-th identical card (n >= 1), never the
   LUID. A saved id that is not present any more falls back to the default adapter and the
   status line says so ("chosen GPU not found, using <name>").
4. Adapters are enumerated once with DXGI (hardware only, WARP and software skipped) off the
   UI thread at startup, and delivered to `AppState` by a message. Cheap: no device created.
5. A decoder change (mode or adapter) restarts the running tiles so it takes effect now; an
   adapter change recreates the process-wide `DeviceManager` on the new adapter.
6. Live state per tile: decode path, the adapter name when on the GPU, and the CPU reason
   when on the CPU (`CpuReason`: mode CPU, env override, no hardware GPU, software adapter,
   codec/profile not supported, open failed, no first frame, device lost). The Settings
   status line summarises: "Now: GPU (NVIDIA GeForce RTX 3060) on all 4 cameras",
   "Now: GPU (...) on 3 of 4 cameras; 1 on CPU: H.265 Main 10 not supported by this GPU",
   "Now: CPU (Decoding is set to CPU)", "Now: no camera is playing". The F3 tile overlay shows
   the decoder too ("HW NVIDIA ..."/"CPU (reason)").
7. Settings UI: segmented `Auto | GPU | CPU` (like Detection device), an adapter picker row
   only when 2+ adapters exist (hidden in CPU mode), the status line under the row. en + vi.
8. Mobile: Android decodes with MediaCodec, so it gets `Auto | Hardware | Software`
   (Auto/Hardware = default MediaCodec decoder for the MIME type, which is hardware where the
   phone has one; Software = a software-only decoder such as `c2.android.*`/`OMX.google.*`;
   Hardware falls back to software with a reason) and shows the active decoder name. iOS
   plays through `AVSampleBufferDisplayLayer`/VideoToolbox, which picks the decoder itself;
   no software choice makes sense there, so iOS shows the active decoder read-only and the
   docs say why.
9. RAM (ADR-0005 G1): no new allocation per frame; enumeration holds no device. Measure
   private working set before/after on the dev fixtures.

## Out of scope

Per-camera decode choice, multi-GPU load balancing, choosing the render adapter.
