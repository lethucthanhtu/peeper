# ADR-0001: Rust on Windows 11 x64 with a fixed crate stack

- Status: accepted
- Date: 2026-11-22

## Context

CamDeck replaces EZVIZ Studio for LAN viewing. Studio takes 752 MB on disk, about 70 % of it unrelated to RTSP, and it runs 32-bit CEF, three media stacks and TRACE logging ([ezviz-studio-inspection §3, §5]). Targets: under 80 MB of RAM at idle with 2 live 2K streams, and under 1 s cold start.

## Decision drivers

- The RAM and start-up targets; a small, native Windows binary.
- Mature RTSP, hardware decode, and an immediate-mode UI without a browser engine.
- Licences that allow closed or open distribution (LGPL only through dynamic linking).

## Considered options

1. Rust: retina, ffmpeg-next 9 + BtbN LGPL shared FFmpeg (D3D11VA), egui/eframe on glow, reqwest + diqwest + quick-xml, keyring.
2. Rust with GStreamer (a runtime of about 516 MB) ([rust-stack "Recommendation"]).
3. Rust with Media Foundation decode, or with the iced, Slint or raw winit+wgpu UIs ([rust-stack "Recommendation", "UI"]).

## Decision outcome

Option 1, exactly as in [rust-stack "Recommendation"]. Test tooling: MediaMTX, wiremock, cargo-nextest, cargo-deny ([rust-stack "Testing"]). Slint is rejected for its licence and GStreamer for its size. wgpu is rejected for its idle RAM: about 142 MB on DX12 against about 31 MB on glow ([rust-stack "UI"]).

Build prerequisites follow [rust-stack "Build prerequisites"] and the owner's rule that everything installs on E::

- Rust goes under `E:\Applications\Rust` (RUSTUP_HOME/CARGO_HOME).
- LLVM goes under `E:\Applications\LLVM` (LIBCLANG_PATH).
- MSVC Build Tools go on E:.
- FFmpeg LGPL shared and MediaMTX go in the repo's git-ignored `tools/` folder, with `FFMPEG_DIR` pointing there. The `ffmpeg-sys-next` `build` feature and `build-license-gpl` are never used.

The app installs to a path the user chooses; the default suits an E: drive. Runtime data lives in `<DataDir>`. `<DataDir>` is resolved once at start-up: the `CAMDECK_HOME` environment variable if set, otherwise `<install dir>\data` (portable layout). The default install dir is `E:\Applications\CamDeck`, so data lives in `E:\Applications\CamDeck\data`. Owner decision 2026-11-22: nothing CamDeck writes may go on C: (low storage). CamDeck never writes to `%APPDATA%` or `%LOCALAPPDATA%`; the only exception is the secrets, which Windows Credential Manager stores itself. If `<DataDir>` is not writable, CamDeck shows an error naming the path and exits; it does not fall back to C:.

## Consequences

- Good: one language, a small binary, no browser engine, and GPU decode.
- Bad: the FFmpeg LGPL DLLs (about 30–40 MB for avcodec, avformat, avutil and swscale) ship next to the exe and must stay replaceable (LGPL) ([rust-stack "License notes"]).
- Risk: glow has no zero-copy path from D3D11. ADR-0005 uses a tile-sized readback with a CPU-decode fallback, and spike gate S1 decides whether that meets the RAM target. wgpu is not a fallback.

## Sources

[rust-stack "Recommendation", "UI", "Build prerequisites", "License notes"], [ezviz-studio-inspection §3, §5].
