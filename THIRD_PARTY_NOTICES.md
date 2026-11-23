# Third-party notices

CamDeck is licensed under MIT OR Apache-2.0. It uses the third-party software below.
T24 regenerates the full Rust crate list.

## FFmpeg (LGPL-2.1-or-later)

CamDeck uses libraries from the FFmpeg project (libavcodec, libavutil, libswscale,
libswresample) under the GNU Lesser General Public License version 2.1 or later.

- CamDeck links FFmpeg **dynamically**. The DLLs ship unmodified next to `camdeck.exe`
  and can be replaced with any ABI-compatible build: `avcodec-63.dll`, `avutil-61.dll`,
  `swscale-10.dll` and `swresample-7.dll`.
- Version: FFmpeg n9.0.2 (build `n9.0.2-61-gd59078794d`).
- Binary build: BtbN FFmpeg-Builds, `win64-lgpl-shared` variant,
  https://github.com/BtbN/FFmpeg-Builds (no GPL or non-free components).
- Source code: https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz and
  https://git.ffmpeg.org/ffmpeg.git (tag `n9.0.2`). The exact BtbN commit is
  `d59078794d`.
- License text: https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html

## Development-only tools (not shipped)

- **mediamtx** (MIT), https://github.com/bluenviron/mediamtx: a local RTSP server that the
  integration tests, perf tests and `scripts/dev-mtx.ps1` use to replay fixture streams. It is
  not part of the CamDeck package.
- **ffmpeg.exe** from the same LGPL build: used only to make and publish test fixtures.

## ffmpeg-sys-next (WTFPL)

The Rust bindings `ffmpeg-sys-next` (and `ffmpeg-next`, if used later) are licensed
under the WTFPL: "DO WHAT THE FUCK YOU WANT TO PUBLIC LICENSE, Version 2".
https://github.com/zmwangx/rust-ffmpeg-sys

## Other licenses in the UI stack

- `epaint_default_fonts` (via eframe/egui) bundles fonts under the SIL Open Font License 1.1 and the
  Ubuntu Font Licence 1.0.
- `clipboard-win` and `error-code` (clipboard support) are licensed under BSL-1.0.
