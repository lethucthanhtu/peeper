# ADR-0053: Sharper digital zoom: crop-aware decode first, a small shader second, no ONNX yet

- Status: Proposed
- Date: 2026-12-07
- Relates to: ADR-0005 (decode and render, glow), `docs/research/zoom-upscale.md`

## Context

Digital zoom (`ui/zoom.rs`) magnifies a sub-rectangle of the tile-sized texture, so detail is already lost when the decoder scales the frame to tile size. The renderer is eframe glow; wgpu was rejected in ADR-0005 for RAM. The research note compares crop-aware decode, GLSL resampling and sharpening, FSR1, swscale filters and ONNX super-resolution, with a measured bench (swscale lanczos at tile size about 9 ms CPU per frame; tract ESPCN/FSRCNN-class networks 118-834 ms per frame on a 14-core CPU).

## Decision (proposed)

1. **Crop-aware decode, automatic.** While a visible tile is zoomed above 1.25x, the decoder scales the zoom crop of the source to the tile size instead of the whole frame. The frame carries the crop it shows so the UV mapping stays correct. Debounce crop changes (about 150 ms).
2. **Lanczos plus CAS-style sharpen in one GLSL pass**, through an egui_glow paint callback, only for zoomed tiles. Off restores today's bilinear. One setting, "Sharper zoom": Auto (default) or Off.
3. **swscale `lanczos`** on the CPU decode path for the zoomed focused tile only, falling back to bilinear when the decoder falls behind.
4. **No ONNX super-resolution in v1.** CPU inference is far over a frame budget; a GPU runtime (ORT + DirectML) adds a DLL and GPU memory against G1. Revisit as an opt-in experiment on a paused view.
5. FSR1 is not built; revisit if Lanczos + CAS looks soft on real footage.

## Consequences

- Good: real source detail instead of guessed detail; idle and unzoomed cost stay zero; no new dependency; no licence issue (own code, MIT-licensed CAS formula).
- Bad: `camdeck-media` target gains a crop, and `FrameSlot` frames must stamp it; a zoom change shows the old mapping until the new crop arrives.
- Bad: the glow callback must keep the rounded tile corners, which the current mesh gives for free.
- Open: quality on real H8c footage and GPU cost of the shader are not measured; both need a live check before this is Accepted.
