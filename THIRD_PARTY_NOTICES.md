# Third-party notices

CamDeck is licensed under MIT OR Apache-2.0. It uses the third-party software below.
T24 regenerates the full Rust crate list.

## FFmpeg (LGPL-2.1-or-later)

CamDeck uses libraries from the FFmpeg project (libavcodec, libavformat, libavutil, libswscale,
libswresample) under the GNU Lesser General Public License version 2.1 or later.

- CamDeck links FFmpeg **dynamically**. The DLLs ship unmodified next to `camdeck.exe`
  and can be replaced with any ABI-compatible build: `avcodec-63.dll`, `avformat-63.dll`,
  `avutil-61.dll`, `swscale-10.dll` and `swresample-7.dll`.
- Version: FFmpeg n9.0.2 (build `n9.0.2-61-gd59078794d`).
- Binary build: BtbN FFmpeg-Builds, `win64-lgpl-shared` variant,
  https://github.com/BtbN/FFmpeg-Builds (no GPL or non-free components).
- Source code: https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz and
  https://git.ffmpeg.org/ffmpeg.git (tag `n9.0.2`). The exact BtbN commit is
  `d59078794d`.
- License text: https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html

## pyezvizapi (Apache-2.0)

The EZVIZ bridge (`camdeck-bridge-ezviz`) calls the private EZVIZ cloud API. Its endpoint
names and request parameters come from pyezvizapi by RenierM26,
https://github.com/RenierM26/pyEzvizApi, licensed under the Apache License 2.0. CamDeck
contains no pyezvizapi code; it is credited for the API knowledge.

## rustls, ring, rustls-webpki, rustls-platform-verifier (EZVIZ bridge only)

`camdeck-bridge-ezviz.exe` links a TLS stack (ADR-0012). `camdeck.exe` does not.

- **rustls** (Apache-2.0 OR ISC OR MIT), https://github.com/rustls/rustls
- **ring** (Apache-2.0 AND ISC), https://github.com/briansmith/ring. It contains code derived
  from BoringSSL and OpenSSL, under their permissive terms (ISC, OpenSSL and SSLeay licences);
  the full text is in the ring repository's `LICENSE` file.
- **rustls-webpki** (ISC), https://github.com/rustls/webpki
- **rustls-platform-verifier** (MIT OR Apache-2.0), https://github.com/rustls/rustls-platform-verifier.
  It checks certificates against the Windows trust store, so no root certificate list is bundled.

## YOLOX-nano object detection model (Apache-2.0)

`models\yolox_nano.onnx` is the YOLOX-nano ONNX export from the YOLOX project by Megvii,
https://github.com/Megvii-BaseDetection/YOLOX (release `0.1.1rc0`), licensed under the Apache
License 2.0, https://www.apache.org/licenses/LICENSE-2.0. It ships unmodified (SHA-256
`c789161ed43c8269fcd4e67c67eeeb4e80c622da2eb296a20bc6007bd18a0b7d`). The model was trained on
the COCO dataset (annotations under CC BY 4.0, https://cocodataset.org/#termsofuse).

## tract (MIT OR Apache-2.0)

Peeper runs the detection model with tract, a pure-Rust neural network inference engine by
Sonos, https://github.com/sonos/tract, licensed under MIT OR Apache-2.0.

## UniFFI (MPL-2.0) and JNA (Apache-2.0), phone apps only

The phone engine `camdeck-mobile` (ADR-0035) is exposed to Kotlin and Swift with UniFFI by
Mozilla, https://github.com/mozilla/uniffi-rs, licensed under the Mozilla Public License 2.0,
https://mozilla.org/MPL/2.0/. Peeper does not modify UniFFI; its source is at that address. The
Android app loads the engine through JNA, https://github.com/java-native-access/jna, used under
the Apache License 2.0. The phone apps also link the TLS stack listed above (ADR-0036), and
there the platform verifier uses the Android or iOS trust store. Neither is part of `camdeck.exe`.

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
