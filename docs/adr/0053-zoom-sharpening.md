# ADR-0053: Sharper digital zoom: crop-aware decode first, a small shader second, no ONNX yet

- Status: Accepted
- Date: 2026-12-07 (accepted 2026-12-08)
- Relates to: ADR-0005 (decode and render, glow), `docs/research/zoom-upscale.md`

## Context

Digital zoom (`ui/zoom.rs`) magnifies a sub-rectangle of the tile-sized texture, so detail is already lost when the decoder scales the frame to tile size. The renderer is eframe glow; wgpu was rejected in ADR-0005 for RAM. The research note compares crop-aware decode, GLSL resampling and sharpening, FSR1, swscale filters and ONNX super-resolution, with a measured bench (swscale lanczos at tile size about 9 ms CPU per frame; tract ESPCN/FSRCNN-class networks 118-834 ms per frame on a 14-core CPU).

## Decision

1. **Crop-aware decode, automatic.** While a visible tile is zoomed above 1.25x, the decoder scales the zoom crop of the source to the tile size instead of the whole frame. The frame carries the crop it shows so the UV mapping stays correct. Debounce crop changes (about 150 ms).
2. **Lanczos plus CAS-style sharpen in one GLSL pass**, through an egui_glow paint callback, only for zoomed tiles. Off restores today's bilinear. One setting, "Sharper zoom": Auto (default) or Off.
3. **swscale `lanczos`** on the CPU decode path for the zoomed focused tile only, falling back to bilinear when the decoder falls behind.
4. **No ONNX super-resolution in v1.** CPU inference is far over a frame budget; a GPU runtime (ORT + DirectML) adds a DLL and GPU memory against G1. Revisit as an opt-in experiment on a paused view.
5. FSR1 is not built; revisit if Lanczos + CAS looks soft on real footage.

## Consequences

- Good: real source detail instead of guessed detail; idle and unzoomed cost stay zero; no new dependency; no licence issue (own code, MIT-licensed CAS formula).
- Bad: `camdeck-media` target gains a crop, and `FrameSlot` frames must stamp it; a zoom change shows the old mapping until the new crop arrives.
- Bad: the glow callback must keep the rounded tile corners, which the current mesh gives for free.
- Bad: while local detection runs on a camera, that camera never gets crop-aware decode (see below).

## Detection trade-off

Local detection (ADR-0025) reads the same decoded frames as the tile. A cropped frame would show the detector only the zoomed part, so it would miss motion outside it and map boxes wrongly. We keep **one decode path per tile** and let detection always see the full frame:

- Crop-aware decode runs only when the setting is Auto **and** local detection is off for that camera. The gate is a pure function (`crop_ok = sharper_zoom == Auto && !detecting`), recomputed every frame, so turning detection on sends a full-frame crop at once and turning it off re-enables the crop after the debounce.
- With detection on, the tile decodes the full frame and the GLSL pass alone sharpens the zoomed view (display only).
- A frame that carries a crop is never offered to the detector, as a second guard.
- Recording and snapshots read the source stream or a full-resolution decode, never the tile frame, so they are unaffected.

A second, crop-only decode for display while detection keeps the full frame would double decode cost per zoomed camera, against the RAM and CPU goals (G1). Not built.

## What was built

- `camdeck-core`: `CropRect` (normalized edges, `FULL`) and `DecodedFrame.crop`, so the app maps UVs from the crop each frame actually shows.
- `camdeck-media`: `TileHandle::set_crop(crop, sharp)` and `PipelineHandle::set_crop(crop, sharp)`. The CPU path crops with `av_frame_apply_cropping` and scales the crop with swscale, Lanczos when `sharp` and the `SharpGovernor` allows it (decode cost under half the frame interval and no queue drops; otherwise bilinear for 5 s). The D3D11 path sets the video processor source rect; it has no Lanczos.
- `camdeck-app`: the zoom state sends a crop only above 1.25x, debounced 150 ms and only on change; `sharp` is asked for the focused tile only (fullscreen, or the tile that has zoom focus). Zoomed tiles draw through `gl_sharp`, an egui_glow paint callback with a 4x4 Lanczos2 resample clamped to the local min/max plus a CAS-style sharpen (strength 0.5). It draws the same rounded-corner mesh as before, so corners are kept; if the shader fails to build it logs once and the tile falls back to the plain mesh. Unzoomed tiles and Off use the plain bilinear mesh.
- Setting **Settings > Advanced > Sharper zoom**: Auto (default) or Off, saved in `config.toml`.

## Measurements

The brief asked for a bench on the README demo feeds; `scripts/dev-mtx.ps1` has no `-Media` option and that media set is not in the repo, so the bench uses the committed fixtures the script publishes (`hevc-1440p.mp4` 2560x1440, `h264-720p.mp4` 1280x720). Test `pipeline::decode_cpu::tests::zoom_paths_bench` (ignored; run with `--ignored --nocapture`), CPU decode with 2 threads, median ms per frame over 150 frames, 2x zoom = centre crop of 60% (zoom plus margin):

| Source -> tile | Decode | Full frame, bilinear | 2x crop, bilinear | 2x crop, Lanczos |
| --- | --- | --- | --- | --- |
| 720p -> 960x540 | 1.5 | 1.29 | 0.93 | 1.91 |
| 1440p -> 960x540 | 6.7-12.3 | 3.72 | 2.30 | 4.77 |
| 1440p -> 1920x1080 | 6.7 | 4.63 | 3.44 | 6.81 |

- Crop-aware bilinear is cheaper than today's full-frame scale (fewer source pixels).
- Lanczos on the crop costs about 1.5x today's full-frame scale; it runs on the focused tile only and the governor drops it when decode falls behind.
- Idle and unzoomed cost is zero by construction: an unzoomed tile never calls `set_crop` (test `an_unzoomed_tile_never_talks_to_its_decoder`), a full crop takes the unchanged scale path, and the GLSL pass runs only for zoomed tiles (tests `a_sharp_tile_draws_its_picture_through_the_paint_callback` and the `gl_sharp::wants` gate).

## Still open

- **Desktop live check (2026-12-08): passed in a dev build on the `dev-mtx` test feeds.** On a real GL context (RTX 5070, glow) the shader compiled; the tile showed the **Sharp** chip from the first zoom step and logged no `gl_sharp` warning. On the 720p test pattern a hard yellow-to-blue edge is 2 px wide with Auto and 7 px with Off at 4x (0 px and 2 px at 2x), and while zoomed the resolution badge showed the cropped decode (522p). A click on the chip saved `sharper_zoom = "off"` and hid it.
- Right-click menus (zoom pill and tile) could not be opened by posted window messages in that check; this is a limit of the automation, not of the menus, which have headless tests.
- **Mobile: fixed in code, awaiting live check.** Android 13+ (AGSL sharpen past 1.25x) and iOS 16+ (pinch zoom) still need a check on a real phone, and the desktop path still needs a look on a real H8c; the iOS code was not compiled here.
- **iOS has no sharpening.** `AVSampleBufferDisplayLayer` offers no hook for a Lanczos or sharpen pass, and its `.trilinear` magnification filter is the same as `.linear` when enlarging (mipmaps only help when shrinking). So iOS pinch-zooms with the plain system scaling and has no Sharper zoom setting or chip; a real sharpen pass would need a Metal view that draws the decoded frames itself.
- GPU cost of the shader is not measured.
