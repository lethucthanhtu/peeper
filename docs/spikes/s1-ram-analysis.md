# S1 RAM analysis: where the ~110–120 MB goes

Status: desk analysis (code, docs and the k0 reports only; nothing was run). Date: 2026-11-23.
Metric: private working set (`PrivateWorkingSetSize`, `spikes/s1/src/metrics.rs::mem_sample`). G1 < 80 MB, target 60–65 MB.

## Evidence (hw path, knob level 0, RTX 5070)

| Run | Private WS at "both live" | Private WS at 60 s |
|---|---|---|
| H.264 r1/r2/r3 | ~75 MB | 109.7 / 109.5 / 113.6 (r3 peak 119.2) |
| H.265 r1/rerun/r2/r3 | ~76–79 MB | 122.3 / 124.3 / 117.8 / 121.7 |
| CPU path smoke | 60 MB | 146 MB after 10 s |

Private WS jumps +30–43 MB within ~2 s of the first frames, then stays flat (30→60 s: +0.2–0.4 MB H.264, +4–6 MB H.265). So this is a fixed working set, not a leak. gpu_local is ~292/322 MB, so decode surfaces are in VRAM. Readback CPU is ~0.35%.

## 1. Likely breakdown (H.264 ~110 MB; H.265 adds ~8–12 MB)

| Part | MB | Evidence / code |
|---|---|---|
| eframe/glow window + NVIDIA OpenGL driver (nvoglv64) | 31–40 | `app.rs` `Renderer::Glow`, 1920×600, vsync. Recon: idle eframe/glow ~31 MB (`docs/recon/rust-stack.md`). |
| Fonts + atlas | 2–4 | `app.rs::load_font` reads all of `segoeui.ttf` (~1 MB) on top of egui `default_fonts`. |
| tokio + retina + RTSP buffers | 2–3 | `app.rs` tokio `worker_threads(2)`; retina 0.4.22. |
| FFmpeg DLL private pages, misc heap | 3–8 | The CPU path reaches 60 MB at live, with no D3D11. |
| **Subtotal: base** | **~60** | Matches the CPU-path value at live. |
| D3D11 device + video decoders + NVIDIA D3D11 UMD (nvwgf2umx) | ~15 | 75 MB (hw, live) − 60 MB (CPU, live). One shared device already exists: `decode/d3d11.rs::create_device`, `Arc<GpuDevice>`. |
| CPU frame buffers (`BufPool`) touched after the first frames | 8.3 | `frame.rs::BufPool::new` makes 2 tiles × 2 bufs × 960×540×4 = 2.07 MB each. Zero pages count only once written. |
| FFmpeg per-picture side data under hwaccel (DPB fills) | 8–15 (H.264), 15–25 (HEVC) | `decode/hw.rs::open_hw_concrete`. The software decoder context still allocates per-picture tables at 2K (H.264 mb_type/motion_val/ref_index; HEVC tab_mvf/rpl tables, which are larger). This explains why H.265 is ~10 MB higher. *Hypothesis; needs a heap snapshot.* |
| GL upload staging for 2 MB `tex_sub_image_2d` per tile per frame | 4–12 | `app.rs` uploads from client memory; the NVIDIA driver copies it to its own pinned/staging memory (with threaded optimization). *Uncertain.* |
| D3D11 staging textures (CPU_READ, 2 × 2 MB) + VP input-view cache | 0–4 | `decode/hw.rs::Vp` (`tile_tex`, `staging`); may be section-backed rather than private. |
| Decode surface pool (`extra_hw_frames`) | ~0 private | It lives in VRAM on this dGPU (gpu_local ~300 MB). |

## 2. Reduction levers (ranked by expected MB saved)

| # | Lever | Saves (private WS) | Risk | Knob? |
|---|---|---|---|---|
| 1 | **One GPU API: egui on D3D11 instead of GL**, so nvoglv64 never loads | ~10–25 | High: new renderer path, eframe has no D3D11 backend | No. ADR-0005 option 5 as written keeps the egui chrome on GL, so it only saves the readback part (lever 2). |
| 2 | **No CPU readback** (`WGL_NV_DX_interop2`, or D3D11 shared texture) | ~8–18 at k0 (~5–14 beyond knob 1) | Medium: vendor quirks, CPU path must stay as fallback | No. Its ADR trigger (readback CPU > 10%) is **not** met (0.35%); the reason here is RAM. |
| 3 | **Sub stream for 960×540 tiles** | ~10–20 (smaller DPB tables, smaller decode) | Low technically; changes the policy and the G1 definition ("2 live 2K streams"). Today's §4.4 rule picks Main at 2×1. | No. |
| 4 | Segment heap (`segment-heap` feature; `build.rs` stub is empty) | ~2–8 | Low, cheap | Plan Task 11 Step 4, after level 3 only. |
| 5 | Knob 1: 1 BGRA buffer per tile | ~4.1 | Low | **Level 1** |
| 6 | Fonts: drop or subset `segoeui.ttf` | ~1–3 | Low | No |
| 7 | Knob 2: queue 32→8 | ~0–2 (the queue never fills; latest-wins slot) | Low | **Level 2** |
| 8 | Knob 3: `extra_hw_frames` 2→0 | ~0 private (~20 MB VRAM) | Low; a frame-starvation risk on some streams | **Level 3** |
| 9 | Trim working set (`SetProcessWorkingSetSizeEx` / EmptyWorkingSet) | 10–30 *displayed*, partly transient | Cosmetic, commit is unchanged; should not count for the gate | No |
| — | Shared D3D11 device; fewer tokio workers | 0 / <1 | — | Already done |

**Prediction for the pending k1–k3 runs:** knobs 1–3 together save only ~4–6 MB, giving ~104–106 MB (H.264) and ~114–118 MB (H.265). That is still > 80 MB, so it lands in the ADR-0005 "owner decision" row. Adding segment heap + fonts + interop gives a best case of ~85–95 MB. Only adding the sub stream (lever 3) or removing GL (lever 1) is likely to get under 80 MB.

## 3. Recommendation for the owner

1. **Do not expect knobs to reach G1.** Make the decision now and use the k1–k3 runs only to confirm it.
2. **Preferred: raise G1 to ~110 MB for "2 × 2K main"** (≈120 MB for H.265), and keep 80 MB as the target for the multi-tile layouts on sub stream. This is still far below EZVIZ Studio (two Qt + OpenCV runtimes, 32-bit main process + decode subprocess). Ship knob level 1–2 + segment heap as cheap wins.
3. **Alternative (keep 80 MB): GO with knobs + sub stream for 2×1 tiles + interop.** This needs a policy change in architecture §4.4 and a new G1 wording, plus the interop work (medium risk).
4. **ADR-0005 option 5 (never wgpu, D3D11 only) is not worth it in its current form**: if the chrome stays on GL it saves no more than lever 2. It pays off only as "egui on D3D11, no GL at all" (~10–25 MB), which is a large UI-renderer project.
5. Before deciding, run one cheap attribution step after s1-exec finishes: a VMMap or heap snapshot at 60 s for H.264 and H.265 k0. It confirms or refutes the FFmpeg side-data and GL-staging estimates, which are the two uncertain rows above.
