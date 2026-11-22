# Rust stack survey

Date of survey: 2026-11-22. Target: Windows 11 x64, 2–16 cameras, 2K H.264/H.265 over RTSP,
live grid plus PTZ. Idle RAM goal is under 80 MB for the UI process with two streams, start
under 1 second. Findings are for CamDeck as a multi-brand viewer (in-process standard
protocols, out-of-process brand bridges), not for one vendor.

Numbers below were read from the crates.io API, the OSV API (`ecosystem: crates.io`),
upstream READMEs, and vendor download indexes on that date. "Recent downloads" is the
crates.io 90-day window. "Advisories" means OSV records whose affected range still includes
the listed version. Historical advisories that are already fixed in that version are not
counted as open.

## Recommendation

Ship the first viewer as one process:

| Layer | Choice | Why this one |
| --- | --- | --- |
| RTSP client | `retina` 0.4.22 | Pure Rust, H.264 and H.265 depacketizers, digest auth, RTP-over-TCP, built for ONVIF cameras in Moonfire NVR. No C toolchain. |
| Decode | `ffmpeg-next` 9.1.0 + `ffmpeg-sys-next` 9.1.1, LGPL shared FFmpeg 9.0, D3D11VA | One decoder covers H.264 and H.265 with hardware decode. Link the shared LGPL build; do not vendor GPL `libx264`/`libx265` (decode does not need them). |
| UI | `eframe` / `egui` 0.37.0, **glow** backend, `accesskit` on | Lowest measured RAM of the serious options. wgpu/DX12 measured far above the 80 MB budget on an idle window. |
| ONVIF / HTTP | `reqwest` 0.13.5 + `diqwest` 3.2.0 + `quick-xml` 0.42.0 | No maintained ONVIF crate exists. Write a thin SOAP client. |
| Secrets | `keyring` 4.2.0 (Windows Credential Manager via `windows-native-keyring-store`) | OS store, no secret in the repo or in a file. |
| Tests | MediaMTX + FFmpeg test pattern, `wiremock`, `cargo-nextest`, `cargo-deny` | RTSP integration without a camera; HTTP mocks; supply-chain gate in CI. |

Rejected for the first version, kept as documented fallbacks:

- **GStreamer (`gstreamer` 0.25.4) as the in-process stack.** It is the only option that
  already does D3D11 decode and `d3d11videosink` with no CPU copy of the decoded surface.
  The cost is the runtime: the 1.28.9 MSVC x64 installer is **516 MB**
  (`gstreamer-1.0-msvc-x86_64-1.28.9.exe`, 2026-11-19). A trimmed plugin set would still
  be a second framework beside FFmpeg. Use it only if a later measurement shows the
  FFmpeg upload path cannot hold 16× 2K.
- **FFmpeg's own RTSP demuxer (`avformat`) instead of `retina`.** It reconnects and speaks
  more dialects, but it pulls the whole LGPL FFmpeg into the session layer and makes a
  demuxer bug a process crash. Keep `retina` on the hot path; fall back to `avformat` per
  camera when `retina` cannot parse that camera's SDP.
- **Windows Media Foundation via the `windows` crate, as the only decoder.** H.264 and
  HEVC hardware MFTs exist and can emit a `ID3D11Texture2D`. There is no maintained Rust
  crate for this (`media-foundation` is not on crates.io). The COM surface (decoder
  enumeration, DXVA device manager, sample lifetime) is a large unsafe blob with no test
  story. Revisit only if FFmpeg's D3D11VA path cannot share the texture with the renderer.
- **`iced` 0.14.0.** Last release 2025-12-07, eleven months before this survey, and it
  renders through wgpu. wgpu is the wrong default under an 80 MB idle budget.
- **Slint 1.19.0.** Actively maintained and the right shape for an HMI, but the license
  is `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`.
  Royalty-free terms still need an owner decision; do not take that dependency silently.
- **Raw `winit` 0.30.13 + `wgpu` 30.0.2.** Maximum control of the texture path, and the
  most code to write before a grid, PTZ pad, and settings window exist. eframe already
  sits on winit; drop down to raw winit only for the video surface if egui's image widget
  cannot keep up.

## RTSP

| | `retina` | FFmpeg RTSP demuxer | GStreamer `rtspsrc` |
| --- | --- | --- | --- |
| Crate / version | `retina` 0.4.22 (2026-11-12) | via `ffmpeg-next` 9.1.0 | `gstreamer` 0.25.4 + `gstreamer-app` (base 0.25.2) |
| H.265 | Yes. RFC 7798 depacketizer, Annex B out. H.264 (RFC 6184) and MJPEG too. | Yes, including HEVC with D3D11VA. | Yes (`rtph265depay`). |
| Transport | RTP-over-TCP interleaved is supported. RTP-over-UDP is experimental and **drops out-of-order packets** (no reorder buffer). | TCP interleaved and UDP with reorder. | Both, mature. |
| Auth | Basic and digest. | Basic and digest. | Basic and digest. |
| Reconnect | The library returns the error. Reconnect is the application's job. Production users (Moonfire NVR, Savant's Retina RTSP service) loop and reopen. | Application loops on `av_read_frame` errors. Demuxer itself is stateful and harder to reset cleanly. | `rtspsrc` has built-in retry properties. |
| Latency | No decode step, so the client adds one frame of depacketizing plus jitter. Sub-second is normal on TCP interleaved. | Depends on probe size and reorder window; typically higher than `retina` before the first frame. | Configurable, usually the highest of the three unless the pipeline is tuned. |
| What it does not do | No RTSP/2.0, no SRTP, no ONVIF replay, no server, API not stable (upstream issue #47). Tokio only. | Links the whole of libavformat into the process. | See install size below. |

Use RTP-over-TCP by default. UDP without a reorder buffer will tear 2K streams on Wi-Fi.

## Decode and the path to the screen

Neither recommended library gives a true zero-copy path into an egui/glow texture today.

- **FFmpeg D3D11VA.** `AV_HWDEVICE_TYPE_D3D11VA` decodes H.264 and HEVC into an
  `AVD3D11VADeviceContext` whose `ID3D11Device` the caller owns
  (`libavutil/hwcontext_d3d11va.h`). A decoded frame is an `ID3D11Texture2D` array slice.
  `ffmpeg-next` exposes the device and frame types thinly; selecting the hw context and
  keeping the texture alive is still unsafe FFI. Getting those pixels onto a GL texture
  (glow) needs either a shared `ID3D11Texture2D` opened through WGL/DXGI, or one
  GPU copy into a staging texture and an upload. Budget the copy. Do not plan on
  `av_hwframe_transfer_data` back to system memory for 16 streams.
- **Media Foundation.** `d3d11h264dec`-class MFTs and the H.264/HEVC video decoders can
  write a decoder output texture directly. Same interop problem afterwards, and no crate
  wraps it. The `windows` crate (0.62.2) can call the COM interfaces, but every interface
  pointer is unsafe.
- **GStreamer `d3d11h264dec` / `d3d11h265dec` into `d3d11videosink`.** This is the one
  path that is actually zero-copy today: the sink presents the decoder texture, and the
  only extra GPU work is the YUV-to-RGB conversion inside the sink. It does not help an
  egui UI unless the whole video surface is a GStreamer sink window embedded beside the
  egui grid. That split is the fallback, not the design.

Practical v1 path: `retina` → Annex B access units → FFmpeg D3D11VA → one GPU copy into
the glow texture used by `egui::Image`. Measure at 2 and at 16 streams before writing a
custom renderer.

## UI

| | eframe 0.37.0 glow | eframe 0.37.0 wgpu | iced 0.14.0 | Slint 1.19.0 | winit 0.30.13 + wgpu 30 |
| --- | --- | --- | --- | --- | --- |
| Last release | 2026-10-15 | same crate, feature flag | 2025-12-07 | 2026-11-16 | winit 2026-03-02, wgpu 2026-11-12 |
| Idle RAM | ~31 MB task manager / ~54 MB working set for an idle eframe window (egui issue #7761, measured on 0.33.3 vs its glow and wgpu builds) | DX12 ~142 MB task manager / ~176 MB working set; Vulkan ~90 / ~129 MB | wgpu, so the same class as the wgpu column | Native backend is small; not measured here | Same wgpu figures plus whatever the app adds |
| Video upload | `egui::Image` from an RGBA texture, or a glow texture id. Copy required. | `egui-wgpu` can sample a `wgpu::Texture`. A D3D11 texture still needs a DXGI shared handle or a copy to become one. | Custom shader widget on wgpu. | `Image` from pixel data, or a renderer-specific texture. Copy. | Full control; most code. |
| HiDPI | winit scale factor, per-monitor. egui is logical pixels. | same | winit | Built in, physical pixels mapped by the style. | Manual. |
| Accessibility | AccessKit on by default in eframe (UI Automation on Windows). | same | Limited, not AccessKit-wide. | AccessKit support is partial and version-dependent. | Bring your own. |

The #7761 numbers are one contributor's Windows measurements of the eframe example, not a
CamDeck build. Treat them as a direction: glow sits under the budget, wgpu DX12 spends the
whole budget on an empty window. Re-measure on the real grid before freezing the backend.
eframe's `wgpu` feature stays available behind a flag if glow cannot present a shared
D3D11 texture and a wgpu renderer can.

## ONVIF and HTTP

Do not depend on an ONVIF crate.

- `onvif-cam-rs` 0.2.1 (2023-09-09, ~15.5k all-time downloads, ~113 in 90 days, owner
  `gsuyemoto`) is unmaintained in practice.
- `onvif` 0.0.0 (2026-03-21, 65 downloads) is a placeholder.

ONVIF Profile S for live view and PTZ is a handful of SOAP actions (`GetStreamUri`,
`GetProfiles`, `ContinuousMove`, `Stop`, `GotoPreset`). Implement those with:

- `reqwest` 0.13.5 for HTTP. Camera firmware often needs HTTP/1.1 and a short timeout;
  keep the client per camera so one stalled PTZ call cannot block the grid.
- `diqwest` 3.2.0 for RFC 2617 digest, which is what ONVIF devices actually send. It wraps
  `reqwest`. Maintainer: Mathias Oertel, one owner, last release 2026-02-03 — acceptable,
  but small enough that an in-tree digest header is the backup.
- `quick-xml` 0.42.0 for the SOAP body. 0.41.0 fixed both open advisories below, so stay
  on >= 0.41.

## Secrets

`keyring` 4.2.0 (2026-08-29, maintainers Walther Chen and Daniel Brotsky). On Windows the
default store is `windows-native-keyring-store`, which calls Credential Manager
(`CredWriteW` / `CredReadW`). Service name `camdeck`, user name the camera id. No
verification code, cloud password, token, or appKey in the repo, in logs, or in a config
file. Tests use fake credentials only.

Known sharp edge, not an advisory: concurrent `CredWriteW` from many threads can lose
updates (upstream `windows-native-keyring-store` issue #20). CamDeck writes a secret when
the user adds a camera, so serialize those writes and this does not matter.

## Testing

- **RTSP.** [MediaMTX](https://github.com/bluenviron/mediamtx) v1.21.4 (2026-11-15, MIT,
  ~20.7k stars) is a single `mediamtx.exe`. Publish a test pattern with FFmpeg, for
  example `ffmpeg -re -f lavfi -i testsrc=size=2560x1440:rate=15 -c:v libx264 -preset
  veryfast -tune zerolatency -f rtsp rtsp://127.0.0.1:8554/cam1`, and point `retina` at
  it. Run H.264 and HEVC (`libx265`) variants. This is an integration test, gated so a
  missing binary skips rather than fails CI.
- **HTTP.** `wiremock` 0.6.5 (2025-08-24, Luca Palmieri) for ONVIF SOAP fixtures: digest
  challenge, `GetStreamUri`, PTZ faults.
- **Runner.** `cargo-nextest` 0.9.152 (2026-11-13). Process-per-test isolation matters
  once FFmpeg global init is in the suite.
- **Supply chain.** `cargo-deny` 0.22.0 (2026-11-19) for licenses, duplicate versions, and
  advisories; `cargo-audit` 0.23.0 (2026-11-10) as a second look. Both read the RustSec
  database. Fail CI on a new advisory in a direct dependency.

## Build prerequisites (Windows 11 x64)

| Toolchain | Needed for | Install size (order of magnitude) |
| --- | --- | --- |
| Rust stable via rustup | everything | ~1 GB with the toolchain and cargo registry cache after the first release build |
| MSVC Build Tools 2022 (C++ workload) | `windows` crate, ffmpeg-sys link, most native crates | ~2–3 GB (VS Build Tools, not full Visual Studio) |
| LLVM / libclang | `ffmpeg-sys-next` bindgen | ~600 MB–1 GB (`LLVM-*-win64.exe`) |
| FFmpeg LGPL shared dev build | decode | **74.1 MB** zip for the 9.0 shared LGPL win64 build (`ffmpeg-n9.0-latest-win64-lgpl-shared-9.0.zip`, FFmpeg-Builds release `latest`, 2026-11-22). Headers, import libs, and DLLs. Runtime DLLs to ship are a subset, roughly 30–40 MB. |
| FFmpeg GPL shared (not recommended) | only if an encoder such as x264/x265 is linked | 83.1 MB zip (9.0 GPL shared, same release). Changes the app's license obligations. |
| GStreamer 1.28.9 MSVC x64 (rejected default) | only the fallback path | **516 MB** installer (`gstreamer-1.0-msvc-x86_64-1.28.9.exe`, 2026-11-19). 1.28 uses one Inno Setup installer per arch rather than the old runtime.msi + devel.msi split. A runtime-only deploy is smaller but still hundreds of DLLs unless plugins are cut by hand. |
| MediaMTX v1.21.4 + FFmpeg CLI | integration tests only | MediaMTX Windows zip is a single binary, well under 50 MB. FFmpeg CLI can be the same LGPL zip as above. |

Do not enable `ffmpeg-sys-next`'s `build` feature. Building FFmpeg from the crate on
Windows needs MSYS and routinely fails. Point `FFMPEG_DIR` at the unpacked BtbN LGPL
shared tree instead.

## Crate table

Downloads are all-time and last-90-days. Advisory column is "open against this version",
queried from OSV on 2026-11-22. Unsafe/FFI is the crate's own boundary, not its whole
dependency tree.

| Crate | Version | Released | Downloads (all / 90d) | Owners | License | Unsafe / FFI | Advisories on this version |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `retina` | 0.4.22 | 2026-11-12 | 265k / 117k | scottlamb | MIT OR Apache-2.0 | Safe API over std/tokio. No C. MSRV 1.96. | none |
| `h264-reader` | 0.9.0 | 2026-09-14 | 3.0M / 1.3M | scottlamb, dholroyd | MIT OR Apache-2.0 | Safe. | none |
| `sdp-types` | 0.3.2 | 2026-11-06 | 723k / 254k | sdroege, tp-m | MIT | Safe. | none |
| `ffmpeg-next` | 9.1.0 | 2026-11-11 | 9.2M / 2.7M | zmwangx, Polochon-street, AdrianEddy | WTFPL | Safe-ish wrapper; hwaccel and raw frames are unsafe. | none |
| `ffmpeg-sys-next` | 9.1.1 | 2026-11-11 | 9.6M / 2.7M | zmwangx, Polochon-street, AdrianEddy, dmtrKovalenko | WTFPL | Raw FFI. bindgen needs libclang. | none |
| `gstreamer` | 0.25.4 | 2026-09-21 | 13.6M / 3.8M | sdroege, tp-m, gstreamer team | MIT OR Apache-2.0 | FFI to libgstreamer. MSRV 1.92. | none |
| `gstreamer-app` | 0.25.2 | 2026-05-11 | 11.0M / 3.4M | sdroege, tp-m | MIT OR Apache-2.0 | FFI. Appsink callbacks. | none |
| `gstreamer-video` | 0.25.4 | 2026-09-21 | 8.9M / 1.7M | sdroege, tp-m | MIT OR Apache-2.0 | FFI. | none |
| `eframe` | 0.37.0 | 2026-10-15 | 26.0M / 8.9M | emilk, rerunio | MIT OR Apache-2.0 | Glow/wgpu underneath. MSRV 1.95. | none |
| `egui` | 0.37.0 | 2026-10-15 | 32.8M / 10.7M | emilk, rerunio | MIT OR Apache-2.0 | Safe. | none |
| `egui-wgpu` | 0.37.0 | 2026-10-15 | 19.1M / 8.5M | emilk, rerunio | MIT OR Apache-2.0 | wgpu. | none |
| `iced` | 0.14.0 | 2025-12-07 | 3.5M / 875k | hecrj | MIT | wgpu. MSRV 1.88. | none |
| `slint` | 1.19.0 | 2026-11-16 | 2.7M / 1.2M | ogoffart, tronical | GPL-3.0-only OR Slint-Royalty-free-2.0 OR Slint-Software-3.0 | Some renderer FFI. MSRV 1.95. | none |
| `winit` | 0.30.13 | 2026-03-02 | 68.5M / 18.2M | rust-windowing | Apache-2.0 | Win32 FFI inside. MSRV 1.70. | none |
| `wgpu` | 30.0.2 | 2026-11-12 | 53.4M / 21.0M | gfx-rs | MIT OR Apache-2.0 | GPU API. MSRV 1.87. | none |
| `glow` | 0.18.0 | 2026-07-09 | 61.0M / 23.3M | grovesNL and others | MIT OR Apache-2.0 OR Zlib | GL function loader. | none |
| `accesskit` | 0.25.2 | 2026-10-25 | 37.4M / 13.5M | mwcampbell and others | MIT OR Apache-2.0 | UI Automation FFI on Windows. | none |
| `reqwest` | 0.13.5 | 2026-09-08 | 944M / 280M | seanmonstar | MIT OR Apache-2.0 | Safe. rustls or native-tls. MSRV 1.85. | none |
| `diqwest` | 3.2.0 | 2026-02-03 | 912k / 370k | maoertel | MIT | Safe, wraps reqwest. | none |
| `quick-xml` | 0.42.0 | 2026-08-22 | 570M / 188M | tafia, Mingun, dralley | MIT | Safe. MSRV 1.86. | none (0.41.0 fixed both below) |
| `keyring` | 4.2.0 | 2026-08-29 | 42.1M / 20.4M | hwchen, brotskydotcom | MIT OR Apache-2.0 | FFI to Credential Manager. MSRV 1.88. | none |
| `windows` | 0.62.2 | 2025-10-06 | 422M / 119M | kennykerr | MIT OR Apache-2.0 | The Win32/COM bindings. MSRV 1.82. | none (RUSTSEC-2022-0008 fixed in 0.32.0) |
| `wiremock` | 0.6.5 | 2025-08-24 | 109M / 38.2M | LukeMathWalker | MIT OR Apache-2.0 | Safe. | none |
| `tokio` | 1.54.1 | 2026-10-21 | 1.23B / 324M | tokio-rs | MIT | Runtime, some unsafe. MSRV 1.85. | none on 1.54.1 (RUSTSEC-2026-0384 covered 1.54.0 only, fixed in 1.54.1) |
| `bytes` | 1.12.2 | 2026-11-17 | 1.32B / 349M | tokio-rs | MIT | Some unsafe. | none (RUSTSEC-2026-0007 fixed in 1.11.1) |
| `url` | 2.5.9 | 2026-11-20 | 1.10B / 279M | servo | MIT OR Apache-2.0 | Safe. | none (RUSTSEC-2026-0592 fixed in 2.5.9) |
| `cargo-nextest` | 0.9.152 | 2026-11-13 | 14.1M / 1.9M | sunshowers | Apache-2.0 OR MIT | dev tool | none checked (binary, not a library dep) |
| `cargo-deny` | 0.22.0 | 2026-11-19 | 7.8M / 2.6M | embark-studios | MIT OR Apache-2.0 | dev tool | none checked |
| `cargo-audit` | 0.23.0 | 2026-11-10 | 15.5M / 4.6M | rustsec | Apache-2.0 OR MIT | dev tool | none checked |

### Advisories that are real but already fixed

Pinned here so a later bump does not walk backwards.

| ID | Crate | Fixed in | Issue |
| --- | --- | --- | --- |
| RUSTSEC-2026-0194 | `quick-xml` | 0.41.0 | Quadratic time on duplicate attributes. |
| RUSTSEC-2026-0195 | `quick-xml` | 0.41.0 | Unbounded namespace allocation in `NsReader` (memory DoS). Stay off `NsReader` for untrusted SOAP anyway. |
| RUSTSEC-2026-0007 | `bytes` | 1.11.1 | Integer overflow in `BytesMut::reserve`. |
| RUSTSEC-2026-0592 | `url` | 2.5.9 | Stack overflow in `Url::origin()` on nested `blob:` URLs. |
| RUSTSEC-2026-0384 | `tokio` | 1.54.1 | Race in `tokio::time::Interval` on 1.54.0 only. |
| RUSTSEC-2026-0386 | `tokio` | 1.51.6 / 1.53.3 | `AsyncFd::new` I/O-safety break. Older line only. |
| RUSTSEC-2022-0008 | `windows` | 0.32.0 | Delegate functions missing `Send`. |

OSV still serves those records, so a naive "any hit means vulnerable" reading is wrong.
`cargo-audit` / `cargo-deny` apply the range correctly; trust those, not a raw OSV count.

### Crates deliberately not used

| Crate | Version | Why not |
| --- | --- | --- |
| `onvif-cam-rs` | 0.2.1 (2023-09-09) | Effectively unmaintained. 113 downloads in 90 days. |
| `onvif` | 0.0.0 (2026-03-21) | 65 downloads ever. Not a library. |
| `digest-auth` | 0.3.1 (2023-05-09) | Superseded for our use by `diqwest`, which already speaks reqwest. |
| `ffmpeg-the-third` | 6.0.0+ffmpeg-9.0 (2026-08-09) | The "maintained fork" story is stale. `ffmpeg-next` shipped 9.1.0 on 2026-11-11 and has 40× the downloads. One binding, not two. |
| `media-foundation` | not published | No crate. A hand-written MF decoder is a fallback project, not a dependency. |

## License notes

- `retina`, egui, winit, wgpu, reqwest, quick-xml, keyring, windows: MIT and/or Apache-2.0.
  No notice burden beyond the usual.
- `ffmpeg-next` and `ffmpeg-sys-next` are **WTFPL**. That is permissive, but unusual; record
  it in the third-party notices. The **FFmpeg binaries** are a separate license. The LGPL
  shared build keeps CamDeck able to ship without going GPL, as long as the LGPL DLLs stay
  replaceable and their notices are included. Do not switch on `build-license-gpl`.
- Slint's royalty-free license is not MIT/Apache. Rejected until the owner accepts it.

## What to measure first

The 80 MB and 1 s targets are not demonstrated by this survey. The first spike should be
a throwaway binary that opens two `retina` sessions against MediaMTX, decodes with
D3D11VA, and presents through eframe/glow, then records idle working set, GPU process
memory, and time from `main` to the first presented frame. If glow cannot import the
D3D11 texture without a full-frame CPU readback, switch the renderer to wgpu and
re-measure before rewriting the UI.
