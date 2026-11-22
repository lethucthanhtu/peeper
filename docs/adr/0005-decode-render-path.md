# ADR-0005: Decode and render: FFmpeg D3D11VA, one GPU copy at tile size, glow

- Status: accepted (with spike gate S1)
- Date: 2026-11-22

## Context

Up to 16 tiles of 2K H.264/H.265 must render within the RAM target. glow has no zero-copy path from D3D11 textures. A CPU readback of full frames (`av_hwframe_transfer_data`) does not scale to 16 streams ([rust-stack "Decode and the path to the screen"]).

## Considered options

1. FFmpeg D3D11VA → `ID3D11VideoProcessor` blit into a tile-sized BGRA shared texture → `WGL_NV_DX_interop2` → a native glow texture in egui.
2. The same decode, with a CPU readback of the tile-sized BGRA texture into an egui texture.
3. Switch eframe to wgpu (DX12) and import the D3D11 texture.
4. Software decode.

## Decision outcome

Option 1 is the default. Option 2 is the automatic fallback when the interop extension is missing.

Spike gate S1 is the first spike in [rust-stack "What to measure first"]:

- Run 2 retina sessions against 2K MediaMTX streams.
- Measure the private working set and the time to first frame.
- If options 1 and 2 both miss the RAM/CPU budget, switch to option 3 and measure again.

Main/sub selection by tile size keeps layouts with many tiles on sub streams.

## Consequences

- Good: decoding and scaling happen on the GPU, and only tile-sized textures exist.
- Bad: `camdeck-media` contains `unsafe` D3D11/WGL interop code, and GPU vendor differences need testing on the owner's hardware.

## Sources

[rust-stack "Decode and the path to the screen", "UI", "What to measure first"].
