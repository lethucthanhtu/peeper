# Research: Peeper on macOS and Linux

Status: research (2026-12-06, base `main` 0.5.5). No code changed. Effort numbers are my own
estimates for one developer who knows the codebase (about plus or minus 50 percent), not
measurements. Facts read from the repo are cited by path; facts read on the web are listed in
"Sources" with what I could not verify.

Update 2026-12-06: after this report was written, MCP moved into `peeper.exe` over loopback
HTTP (ADR-0047). `peeper-mcp.exe`, its stdio mode and the MCP named pipe are gone, so the MCP
pipe, owner check and Flatpak stdio notes below describe 0.5.5 and need no port. Because
HTTP is plain sockets, MCP has no Windows-only IPC left to move. The web POC pipe (ADR-0045) is a
separate case.

## 1. Short answer

- A port is **feasible and mostly mechanical**. The UI (egui/eframe with glow), RTSP (retina),
  config, LAN discovery and the cloud bridges are already portable Rust. What is Windows-only is a
  ring of about 25 files: window shell, tray, toasts, single instance, named pipes, Job Objects,
  the D3D11/WASAPI media path, MSI installer and updater, and the PowerShell build and test gate.
- The two real design problems are (1) the **media stack is gated behind `cfg(windows)` as a
  whole**, mostly because FFmpeg is only a Windows dependency in `Cargo.toml`, and (2) **FFmpeg
  licensing and packaging** (Homebrew and distro FFmpeg builds are typically GPL; Peeper must ship
  an LGPL build, as on Windows).
- **Recommendation: Linux first (x86_64), macOS (Apple Silicon only) second.** Details in section 9.

## 2. What is Windows-only today

Line counts include inline tests. "Gate" says how the code is excluded on other OSes today.

### 2.1 App shell and OS services (`src/camdeck-app`, 83,064 lines in the crate)

| File | Lines | What it does | Portable replacement |
|---|---|---|---|
| `src/camdeck-app/src/tray.rs` | 785 | `Shell_NotifyIconW` + popup menu on its own message-loop thread; pure decision functions at module level | `tray-icon` (see 4) |
| `src/camdeck-app/src/notify_toast.rs` | 284 | WinRT `ToastNotificationManager`, AUMID `Peeper` (`brand.rs:14`), click activation; `#[cfg(not(windows))]` stub at line 248 is a no-op | `notify-rust` or `objc2-user-notifications` (see 4) |
| `src/camdeck-app/src/single_instance.rs` | 634 | named mutex + `HWND_MESSAGE` window; also reads the light/dark theme from the registry and the UI language via `GetUserDefaultUILanguage` | lock file + Unix socket; egui/winit theme; `sys-locale` |
| `src/camdeck-app/src/snap_layouts.rs` | 522 | Windows 11 Snap Layouts flyout (`WM_NCHITTEST`) | cut on other OSes |
| `src/camdeck-app/src/ui/titlebar.rs` | 417 | custom frameless title bar with Windows-sized caption buttons (default); `system_title_bar = true` already restores native chrome (`state.rs:243`) | default to native decorations on mac and Linux |
| `src/camdeck-app/src/autostart.rs` | 477 | `HKCU\...\Run` value; has a `RunKey` trait (line 37) so tests fake it | LaunchAgent / SMAppService, XDG `.desktop` (`auto-launch` 0.6.1 does both) |
| `src/camdeck-app/src/mcp_pipe.rs` | 277 | named pipe, SDDL DACL, `reject_remote_clients`, current-user SID. MCP no longer uses it (ADR-0047); check whether the web POC pipe still needs it | Unix socket in a 0700 directory, mode 0600, peer uid check (only if the web POC keeps a pipe) |
| `src/camdeck-app/src/eco.rs` | 411 | `EmptyWorkingSet` (line 142) to trim RAM when hidden | no-op (only this call is Windows) |
| `src/camdeck-app/src/perf.rs` | 406 | `--perf-report` via `GetProcessTimes`, `GetProcessMemoryInfo` | `sysinfo` or leave Windows-only (dev tool) |
| `src/camdeck-app/src/detect/winml.rs` | 209 | object detection on the GPU through Windows ML (ADR-0030) | none; CPU `tract` path already exists (`detect/backend.rs`) |
| `src/camdeck-app/src/detect/worker.rs`, `detect/backend.rs` | 1407, 466 | a few `windows::` calls (thread/process times, `windows::core::Error` downcast) | small `cfg` splits |
| `src/camdeck-app/src/update/helper_win.rs`, `update/msi.rs`, `update/winhttp.rs` | 286, 114, 322 | wait for processes, run `msiexec`, Windows Installer API, WinHTTP (system TLS so the app links no TLS crate, ADR-0024) | see 6 |
| `src/camdeck-app/src/update/mod.rs`, `install.rs`, `helper.rs`, `url.rs` | - | asset name `Peeper-<version>-x64.msi` (`mod.rs:306`) | per-OS asset names |
| `src/camdeck-app/src/ui/settings.rs`, `ui/import.rs`, `i18n/en.rs`, `i18n/vi.rs` | - | `#[cfg(windows)]` tests for the "never on C:" rule, "Windows Credential Manager", "notification area", "Follow Windows accent" wording | per-OS strings |
| `src/camdeck-app/src/paths.rs` | - | Videos folder from `USERPROFILE` | `dirs::video_dir()` |
| `src/camdeck-app/Cargo.toml` | - | `windows` is an unconditional dependency with 27 features | move to `[target.'cfg(windows)'.dependencies]` |
| `src/camdeck-app/build.rs` | - | `embed-resource` already skipped unless the target OS is Windows | add an `.icns` / `.desktop` step in packaging |

Not Windows-specific and already fine: `src/camdeck-app/src/gl_upload.rs` (plain `glow` calls:
texture, pixel-store, no WGL interop), `gamepad/`, `composition/`, the state reducer, the egui UI.

### 2.2 Media (`src/camdeck-media`, 15,951 lines, about 10,700 of them in Windows-gated modules)

`src/camdeck-media/src/lib.rs:22-49` gates ten modules with `#[cfg(windows)]`, and
`src/camdeck-media/Cargo.toml:41` makes `ffmpeg-sys-next` and `windows` Windows-only. Two groups:

- **Truly Windows APIs:** `d3d.rs` (551, D3D11 device and VideoProcessor), `device_manager.rs`
  (362, GPU loss and recovery), `pipeline/decode_hw.rs` (600, D3D11VA), `audio/sink.rs` (244,
  WASAPI output), `talk/capture.rs` (259, WASAPI microphone), `pipe.rs` (682, named-pipe media
  source for the EZVIZ helper), `ffmpeg_check.rs` (57, `LoadLibrary` of the FFmpeg DLLs).
- **Gated only because FFmpeg is a Windows dependency:** `runner.rs` (2484), `pipeline/mod.rs`
  and `decode_cpu.rs` (2129 for the folder), `recorder.rs` (1587, fMP4 mux), `snapshot.rs` (341),
  `audio/decode.rs` and `resample.rs`, the rest of `talk/`. They use `ffmpeg_sys_next` and
  a small amount of D3D through traits (`path.rs` already has a `GpuProbe` seam, "the real one is
  `d3d::D3d11Probe`; tests use fakes"). This is where most of the porting work is.

Already portable (they compile for Android and iOS, ADR-0042): `demux.rs` (retina), `session.rs`,
`live.rs`, `pipe_common.rs`, `audio_types.rs`, `path.rs`, `select.rs`, `secret.rs`.

### 2.3 Config, secrets, bridges, IPC

| File | Lines | Windows part |
|---|---|---|
| `src/camdeck-config/src/keyring_store.rs` | 168 | Credential Manager via `windows-native-keyring-store`; `lib.rs:7` and `Cargo.toml:25` gate it. The `SecretStore` trait (ADR-0007) is the seam. |
| `src/camdeck-config/src/import/mod.rs` | - | EZVIZ Studio folders under `%ProgramFiles%` (lines 182-200) |
| `src/camdeck-bridge/src/host/job.rs` | 404 | Job Object with kill-on-close; `host/mod.rs:5` and `Cargo.toml:54` gate it. Mobile already uses an in-process spawner (`host/inproc.rs`). |
| `src/camdeck-bridge-ezviz/bridge.toml`, `src/camdeck-bridge-imou/bridge.toml` | - | `exec = "camdeck-bridge-<id>.exe"`; `host/manifest.rs:131` checks the exec path |
| `src/camdeck-bridge-ezviz/src/stream.rs` | - | pipe name prefix `\\.\pipe\camdeck-` (line 65), `CREATE_NO_WINDOW` (95, 235), `cfg(windows)` tests (1250, 1546); `tests/stream_flow.rs:6` is `#![cfg(windows)]` |
| `src/camdeck-core/src/source.rs` | - | `Source::Pipe { name }` documents a Windows named pipe (line 65) |
| `src/camdeck-mcp-proto/src/lib.rs` | - | pipe name helper `\\.\pipe\peeper-mcp-<hash>` (MCP no longer uses it, ADR-0047) |
| `src/peeper-mcp/src/main.rs`, `owner.rs` | 67, 74 | `tokio::net::windows::named_pipe`, `GetNamedPipeServerProcessId` to check that the pipe owner is the `peeper.exe` next to it. Removed by ADR-0047 (no helper program any more) |
| `helpers/ezviz-cas/` (own workspace, 7,241 lines) | - | `https.rs` (144, WinHTTP), `win.rs` (249, `LoadLibrary`, low-integrity relaunch), `cas.rs` (134, Studio's `libCASClient` loader), `console.rs` (hidden password prompts, has a `not(windows)` branch), `sink.rs:110` (`connect_pipe` accepts only `\\.\pipe\` names), `lib.rs:7-32` and `main.rs:14-19` (non-Windows prints "only runs on Windows (i686)"); built for `i686-pc-windows-msvc` (`camdeck-bridge-ezviz/Cargo.toml` `[package.metadata.camdeck]`) |

### 2.4 Packaging, CI and tests

- Installer and release: `installer/peeper.wxs` (132, per-user MSI, WiX 6), `scripts/installer.ps1`
  (134), `scripts/package.ps1` (119), `scripts/release.ps1` (109), `scripts/fetch-wix.ps1`,
  `scripts/installer-smoke.ps1`, `scripts/fetch-tools.ps1` (pins the BtbN LGPL shared FFmpeg
  win64 zip and `mediamtx_v1.21.4_windows_amd64.zip`), `.github/workflows/release.yml`
  (`windows-latest`). The MSI is not code-signed today (`docs/release.md`).
- Gate: `scripts/check.ps1`, `env.ps1`, `deny.ps1`, `check-deps.ps1`, `bridges.ps1` are
  PowerShell. `.github/workflows/ci.yml` gates on `windows-latest`; its advisory `portable`
  job (lines 188-235) already runs `cargo check` and `cargo test` for `camdeck-core`, `-lan`, `-bridge`
  (no host), `-bridge-sdk`, `-bridge-testkit`, `-config` on `ubuntu-latest` and `macos-latest`.
  The comment there says it plainly: building Peeper itself elsewhere "is a porting task".
- Integration tests that name `.exe` files or pipes: `tests/media_rtsp.rs`, `perf.rs`,
  `helper_decode.rs`, `bridge_provider.rs`, `bridge_supervisor.rs`, `bridge_media.rs`,
  `bridge_host.rs`, `sentinel.rs`, `check_script.rs`, `tests/support/mediamtx.rs`.
- `spikes/s1` (D3D11 spike) does not ship and can stay Windows-only.

Counts: 45 lines with `cfg(windows)`, `cfg(not(windows))` or `cfg_attr(not(windows), ...)`
across `src`, `helpers`, `tests`, `spikes`; no `cfg(target_os)` anywhere; 29 files under `src` and `helpers` import
`windows::` or `windows_sys::`; `winrt` as a crate is not used (WinRT is reached through the `windows` crate, only in
`notify_toast.rs`).

## 3. egui/eframe portability

- eframe supports Windows, macOS and Linux natively (its README). The workspace pins eframe
  0.37.0 with `default-features = false` and the `glow` renderer (`Cargo.toml`); 0.38.0 was
  released on 2026-12-01.
- **Linux needs two features that are currently off:** eframe's default features include
  `wayland` and `x11` (crates.io feature list for 0.38.0). With `default-features = false`
  winit has no Linux backend, so the build would fail. Add both, behind a Linux target section.
  Build dependencies from eframe's README: xcb, xkbcommon dev packages. Peeper's `glow` and
  `accesskit` choices stay.
- **macOS and OpenGL:** Apple deprecated OpenGL in 2018 (Wikipedia, "OpenGL"). It still exists,
  and eframe's glow path works through glutin, but this is a long-term risk. ADR-0005 rejected
  wgpu because its idle footprint was about 142 MB (DX12) and 90 MB (Vulkan) against 31 MB for
  eframe/glow, and `deny.toml` bans `wgpu`. Nothing is known about wgpu on Metal; if Apple removes
  GL, a Metal measurement is the first thing to do. Not needed now.
- Window chrome: use native decorations by default on both OSes (the setting exists). Peeper's
  title bar draws Windows-sized caption buttons and relies on Windows snapping; on macOS it would look
  wrong, and `snap_layouts.rs` is Windows 11 only. On Wayland, GNOME has no server-side
  decorations, so winit draws simple client-side ones; a frameless window is fine as long as
  dragging uses `ViewportCommand::StartDrag` (already the case).
- Popups "on top" (`ui/modal.rs`, window levels): I recall winit documenting window levels as
  unsupported on Wayland; I did not re-check. Treat always-on-top popups as best effort on Linux.
- HiDPI and fonts: egui handles retina scaling; tile sizes already use `pixels_per_point`
  (`ui/grid.rs:107`).

## 4. Tray, notifications, autostart, single instance

| Need | Windows today | Linux | macOS |
|---|---|---|---|
| Tray icon | hand-written Win32 (`tray.rs`) | `tray-icon` 0.28.0 with the `ksni` feature (StatusNotifierItem over D-Bus, own worker thread, no GTK). The default `libappindicator` backend needs GTK 3 and a GTK event loop on the thread, which clashes with winit. **GNOME has no tray by default** (needs an extension), so closing to tray must not be the default there. | `tray-icon`: "an event loop must be running on the main thread so you also need to create the tray icon on the main thread" (its README). winit's loop is that loop; create the icon inside eframe's app-creator closure. |
| Notifications | WinRT toasts with a picture and click-to-open-camera | `notify-rust` 4.19.0: XDG notifications over D-Bus, actions and `wait_for_response()` (call from a thread) for click-through; image by file path | `notify-rust` default is `NSUserNotificationCenter` through `mac-notification-sys`: works from a plain binary but is deprecated by Apple. Its `UNUserNotificationCenter` backend is "preview" and needs an app bundle. Better: a small wrapper over `objc2-user-notifications` 0.3.2, in a signed `.app`, with the notification permission prompt. |
| Autostart | Run key | `~/.config/autostart/peeper.desktop` | LaunchAgent plist or `SMAppService` (macOS 13+) |
| Single instance | named mutex + message window; second launch signals the first | `std::fs::File::try_lock` (stable since Rust 1.89; the workspace uses 1.100) on a lock file in the runtime dir, plus a Unix socket for "show window" | same |

Keep the Windows code. For non-Windows add the portable pieces behind the existing seams
(`RunKey`, the `show_toast` stub, `tray::start_hidden(.., tray.is_some())`). `toast_xml` and the
close and menu decision functions are pure and stay shared. For toasts, build on Linux with
`notify-rust` first; do the macOS `objc2` wrapper with the macOS milestone.

Gamepad (ADR-0022): `gilrs` 0.11.2 is a cross-platform crate. Its README table lists Linux/BSD (evdev),
Windows and macOS with input and hotplug on all three. Building on Linux needs `pkg-config` and
the libudev `.pc` file. Peeper's Xbox and PlayStation pad handling sits above `gilrs` (`gamepad/`),
so it should work unchanged. Check on hardware: udev permissions for PlayStation pads on some
distros, and whether macOS delivers pad input while Peeper is in the background.

Secrets: `keyring-core` is already used; add `apple-native-keyring-store` 1.0.3 (Keychain) and
`dbus-secret-service-keyring-store` 1.1.0 (GNOME Keyring / KWallet). A Linux desktop with no
Secret Service running cannot store camera passwords: map that to the existing
`SecretError::Unavailable` and show a clear message. Size: S.

Audio: replace WASAPI sink and capture with `cpal` 0.18.2 (CoreAudio; ALSA, PulseAudio,
PipeWire, JACK) behind the existing `AudioSink` trait; needs `libasound2-dev` to build on Linux. On macOS the
microphone needs an `NSMicrophoneUsageDescription` in `Info.plist` and a TCC prompt (talk).

Data folder: today the default is `<install dir>\data` (`camdeck-config/src/paths.rs`, `CAMDECK_HOME`
override). That cannot work inside a signed `.app`, an AppImage (read-only squashfs) or `/usr/bin`.
Use `~/Library/Application Support/Peeper` and `$XDG_DATA_HOME/peeper` by default. Size: S.

## 5. Media stack

- **RTSP (retina), WS-Discovery, ONVIF:** pure Rust or plain sockets (`socket2`, `if-addrs`).
  Already compiled for Android and iOS and checked on ubuntu and macos in CI. No work, except one
  macOS note: since macOS 15 apps that talk to LAN devices trigger a "Local Network" privacy
  prompt that needs `NSLocalNetworkUsageDescription` in `Info.plist` (from memory, not re-checked).
  Cameras are LAN devices, so a denied prompt looks like "no video".
- **MediaMTX:** Peeper does not ship it. Only tests (`tests/support/mediamtx.rs`) and the planned
  Web UI (ADR-0045) use it. The v1.21.4 release has `darwin_amd64`, `darwin_arm64`, `linux_amd64`,
  `linux_arm64`, `linux_armv6/7` and `windows_amd64` builds, so the web sidecar is not a blocker.
  `fetch-tools.ps1` pins only the Windows zip; tests need a per-OS fetch.
- **FFmpeg decode:** `ffmpeg-sys-next` 9.1.1 (no `build` feature, no GPL, `avcodec`, `avformat`,
  `swscale`) finds FFmpeg through `FFMPEG_DIR` and pkg-config, so it supports Linux and macOS. The CPU decode path
  (`decode_cpu.rs`) is already the one CI runs (`CAMDECK_DECODE=cpu`). Plan: un-gate `camdeck-media`,
  hide D3D behind `GpuProbe` and `DeviceManager`, make `ffmpeg_check.rs` Windows-only. Size: M.
- **Hardware decode** (through FFmpeg hwaccel; names from FFmpeg, not measured here):

  | OS | API | Notes |
  |---|---|---|
  | Windows (today) | D3D11VA, VideoProcessor scale to tile size, staging readback (ADR-0005) | measured 118-124 MB private WS for 2 x 2K, G1 gate 125 MB |
  | macOS | VideoToolbox | H.264 and HEVC on Apple Silicon. Frames come back as NV12; unified memory makes `av_hwframe_transfer_data` cheap. No GPU-side tile scaling, so use sub streams for small tiles (selection by tile size exists) or `swscale`. |
  | Linux | VAAPI (Intel, AMD Mesa), NVDEC (NVIDIA proprietary), Vulkan video (new) | VAAPI first. NVIDIA through VAAPI needs a third-party driver. The CPU path remains the fallback, as on Windows. |

  The CPU path measured **about 144 MB** against the 125 MB gate on Windows (`docs/spikes/v1-perf.md`).
  So on an OS without hardware decode, or when it fails, the RAM goal G1 is missed by design, and
  the owner may want a different G1 per OS. Zero-copy (GL interop) stays out of scope; Apple's
  `CGLTexImageIOSurface2D` path would be GL-only and deprecated.
- **Recording, snapshots:** the same `avformat` muxer code, no OS-specific part.
- **FFmpeg packaging and licence:** Windows ships the BtbN LGPL shared build. Homebrew's FFmpeg
  and Debian/Ubuntu's `libavcodec` are, as far as I know, built with GPL options (x264, x265). Linking
  to them from the user's own system is one thing; **bundling them in a `.dmg` or AppImage would
  make the bundle a GPL distribution.** For macOS, build FFmpeg from source with `--disable-gpl`
  `--enable-shared --enable-videotoolbox` (script in `scripts/`) and bundle the dylibs; for the
  `.deb`, depend on the system package; for AppImage, bundle a self-built LGPL set. Check the
  configure line of any prebuilt with `ffmpeg -version` before trusting it. This is a legal
  point, so it goes to the owner (section 10).
- **Named-pipe media source** (`pipe.rs`, 682 lines; `Source::Pipe`): move to a Unix domain socket
  (tokio `UnixListener` and `UnixStream`; `interprocess` 2.4.11 offers one local-socket API for both
  OSes). The record format and queue logic in `pipe_common.rs` stay. Size: S-M. (It was shared with the MCP pipe; MCP no longer has one, ADR-0047.)

## 6. Installers and auto-update

| Target | Build tool | Signing | Notes |
|---|---|---|---|
| macOS `.app` + `.dmg` | a script: `cargo build`, assemble the bundle, bundle FFmpeg dylibs and fix rpaths, `codesign` with the hardened runtime and a secure timestamp, `xcrun notarytool submit --wait`, `stapler`, `hdiutil` or `create-dmg`. Tools that could generate the bundle: `cargo-bundle` 0.12.0, `cargo-packager` 0.11.8 (last release 2025-11, so maintenance is unclear). | Developer ID certificate + notarization (Apple Developer Program, 99 USD per year, developer.apple.com) | The bridges go in `Contents/MacOS` or `Resources`, all signed. (`peeper-mcp` is gone, ADR-0047.) Apple silicon refuses unsigned arm64 binaries; the Rust linker ad-hoc signs, which is enough locally but not for other users. |
| Linux `.deb` | `cargo-deb` 3.8.0 | none required | `Depends:` on `libavcodec`, `libasound2`, tray libs. Cheapest first artifact. |
| Linux AppImage | `linuxdeploy` / `appimagetool` (`cargo-appimage` 2.4.0 is a thin wrapper) | optional GPG | bundles FFmpeg (LGPL build needed); GL and Wayland libs from the host. |
| Linux Flatpak | `flatpak-builder` with vendored crates | Flathub review | Sandbox: `--device=dri`, network, audio socket, `org.freedesktop.secrets`, the StatusNotifier D-Bus names, and `/dev/input` for pads. MCP now runs inside Peeper over loopback HTTP (ADR-0047), so there is no helper to spawn; the Flatpak needs network access, and an AI app on the host reaches the port on `127.0.0.1` (to check, not tested). Do last or not at all. |
| Existing MSI | WiX 6, per-user | unsigned | keep |

**Auto-update:** keep the existing design (check GitHub releases, download, verify SHA-256, hand
over to a helper) and swap the platform parts. Two problems:
1. **TLS.** ADR-0024 uses WinHTTP so `peeper.exe` links no TLS crate, and `deny.toml` bans
   `openssl` and `native-tls` and limits `rustls` to bridge crates and the mobile engine. There is
   no WinHTTP elsewhere. Options: (a) put update HTTP in a tiny rustls helper process, like a
   bridge; (b) call the system `curl`; (c) amend ADR-0012 for one updater crate. I would pick (a).
   Needs an ADR. Size: M.
2. **Replacing the program.** macOS: replace the whole signed `.app` from a notarized zip, then
   run `codesign --verify` and `spctl --assess` in the helper, because files fetched by our own HTTP
   client carry no quarantine flag and Gatekeeper does not check them. `self_update` 1.3.4 swaps a
   single binary and would break the bundle's signature. Linux: `.deb` and Flatpak are updated by the
   package manager (show "update available" only); AppImage replaces itself (or `AppImageUpdate`).
   Size: M per OS. **First release on a new OS: ship with the updater off and a link to the release page.**

## 7. CI, signing and cost

- GitHub-hosted standard runners are free and unlimited for public repositories (GitHub docs,
  read 2026-12-06), and the source is public (ADR-0044). Labels in the docs: `ubuntu-latest`
  (4 vCPU, 16 GB), `ubuntu-24.04-arm`, `macos-latest` / `macos-26` (M1, 3 vCPU, 7 GB, arm64),
  `macos-15-intel` and `macos-26-intel` (4 vCPU, 14 GB). `ios.yml` already uses `macos-26`.
- Apple Developer Program: **99 USD per membership year** (developer.apple.com, read
  2026-12-06). It covers Developer ID signing and notarization (I know of no per-submission fee).
  `docs/mobile.md` already prices the same program for iOS option B/C, so one membership would
  serve both iOS and a macOS release. Secrets (certificate, App Store Connect API key for
  `notarytool`) would live in a protected GitHub Environment, as `ios-release` does.
- Without notarization a downloaded `.dmg` is blocked by Gatekeeper; users must override it in System Settings (from memory:
  the Control-click bypass was removed in macOS 15). Not acceptable for "install and use" but fine
  for the owner's own Mac, where building locally needs no signing.
- Linux: no fee. The `.deb` and AppImage need no signing; an apt repo would want a GPG key (optional).
- New CI jobs: `ubuntu-latest` and `macos-latest` full build and test (needs FFmpeg dev packages:
  `apt install libavcodec-dev ...`; Homebrew's FFmpeg is fine to build and test against, only not
  to ship), plus per-OS release jobs. The PowerShell gate scripts run under `pwsh` on both runners,
  but the checks that parse `\\.\pipe` or `.exe` need per-OS branches.
- Windows is unsigned today too (SmartScreen), so "signing costs" are Apple-only in practice.

## 8. Bridges: what degrades

- The AGENTS.md summary ("32-bit EZVIZ helper loading vendor DLLs") is **out of date for video**.
  `docs/recon/ezviz-netstream-re.md` decides that the helper "speaks the protocol itself in Rust (port of
  pyEzvizApi)" for live view and SD playback, "removes the need to load Studio code for streaming at
  all", and says "the helper no longer loads any vendor DLL, so it does not have to stay i686"
  (it can build x64 or move into the bridge crate, which already has rustls). I read that doc and
  the helper's module layout; I did **not** run the helper, and the recon doc still lists an owner run on
  hardware as open.
- So on macOS and Linux the EZVIZ bridge can keep working for live and playback if the helper's
  Windows parts are replaced: `https.rs` (WinHTTP) by a `Transport` implementation over `reqwest` and
  `rustls` (the `Transport` trait at `helpers/ezviz-cas/src/cloud.rs:26` is already the seam), and
  `sink.rs::connect_pipe` by a Unix-socket client. Build it native, not i686. Size: M.
- What does degrade or disappear off Windows:
  - The `ezviz-cas` `selftest` command and the libCASClient loader (`cas.rs`, `win.rs`): they
    load Studio's DLLs in place and are Windows and i686 by nature. They are a cross-check, not
    a product feature.
  - The **EZVIZ Studio importer** (`camdeck-config/src/import/`): no Studio install exists there.
    Hide the import button when no Studio folder is found.
  - Any future bridge built on a vendor Windows DLL stays Windows-only. Suggest an `os = [...]`
    field in `bridge.toml` (ADR-0018 manifest) so the UI hides it elsewhere.
  - EZVIZ cloud talk is not implemented on any OS (`talk = false`, `docs/recon/ezviz-talk.md`);
    local ONVIF talk works wherever microphone capture works (`cpal`).
- The Imou bridge and the in-process mobile engine are pure Rust and need only the exec-name and
  pipe-name changes (`bridge.toml` `exec`, `stream.rs:65`).
- **Process supervision:** the Job Object (`job.rs`) kills a bridge tree when Peeper dies. Unix has no
  single equivalent. Use a new process group, `prctl(PR_SET_PDEATHSIG)` on Linux, and make every
  bridge exit when its stdin closes (they talk JSON-RPC over stdio, ADR-0003, so EOF on stdin means
  the parent is gone); this also covers macOS, which has no `PDEATHSIG`. Keep out-of-process
  bridges: running them in-process (the mobile model) would break the rule that a crashing
  bridge must never crash the app. Size: S-M.

## 9. Milestones, effort and recommendation

Sizes: S = 1-3 person-days, M = 4-10, L = 11-25. Estimates, not commitments.

| # | Milestone | Content | Size | Days |
|---|---|---|---|---|
| M0 | Portability seams and CI | Un-gate `camdeck-media`; move `windows` to target dependencies in `camdeck-app`; platform traits and stubs for tray, toast, autostart, single-instance, updater; per-OS exec and pipe names; Linux build job (and macOS) in CI | M | 8-12 |
| M1 | Linux runs (CPU decode) | FFmpeg link, `decode_cpu`, GL, `cpal` audio, keyring, data dir, single instance, Unix-socket IPC for bridge media, bridge supervision, EZVIZ helper port, `eframe` Linux features | L | 15-20 |
| M2 | Linux desktop integration | `tray-icon` (ksni), `notify-rust`, `.desktop` autostart, gamepad, theme and language, GNOME tray caveat | S-M | 4-6 |
| M3 | Linux hardware decode | VAAPI path and NV12 upload (or `swscale`), fallback and RAM measurements | M-L | 6-12 |
| M4 | Linux packaging | `.deb`, AppImage, LGPL FFmpeg decision, release job, updater off + link to releases | M | 5-8 |
| M5 | macOS port | arm64 build, native chrome, main-thread tray, VideoToolbox, CoreAudio, Keychain, `objc2` notifications, LaunchAgent, peer checks (`LOCAL_PEERPID`), Info.plist permissions (mic, Local Network, notifications) | L | 12-18 |
| M6 | macOS packaging and signing | LGPL FFmpeg build and bundling, `.app`, hardened runtime, notarization, `.dmg`, CI secrets, updater with bundle replacement and TLS decision | M-L | 8-12 |
| M7 | Cross-platform QA | RAM and CPU per OS, long soak, docs, per-OS strings, test harness without `.exe` assumptions | M | 5-8 |

Totals (my estimate): **Linux usable alpha (M0 + M1 + M2) about 27-38 days**; Linux release
(+ M4, without M3) about 32-46 days; macOS after Linux (M5 + M6 + part of M7) about 25-35 days.
Hardware decode (M3) is optional for a first Linux release if G1 is relaxed for the CPU path.

### Risks

1. **FFmpeg licence and bundling** (section 5): shipping a GPL-built FFmpeg would break the
   MIT/Apache story. Mitigation: own LGPL build, checked in CI by parsing `ffmpeg -version`.
2. **RAM goal G1 (125 MB)** is unproven off Windows, and the CPU path already measured 144 MB.
3. **macOS OpenGL deprecation**, with no measured alternative (wgpu banned by ADR-0005).
4. **No Mac, or only CI, for development** if the owner has none: GUI, tray and permission bugs
   are found late. macOS cannot be virtualised on Windows hardware under Apple's terms. Linux can
   be run in WSL2 (WSLg), but video and hardware decode there are not a real test.
5. **Tray and Wayland limits** on GNOME (no tray, no always-on-top popups). Default to no close-to-tray there.
6. **macOS privacy prompts** (Local Network, microphone, notifications) can look like silent failures.
7. **Update policy**: TLS in the updater needs an ADR and a deny-list change.
8. **Test and build gate is PowerShell and Windows-shaped**: ten integration tests and the check
   scripts need an OS-aware harness (a one-time cost, easy to underestimate).
9. **Ongoing cost**: every new Windows feature (for example WinML detection, Snap Layouts) now
   needs a cross-OS decision; without owner discipline the ports rot.
10. **IPC security** differs (peer credentials, directory modes); ADR-0047's loopback HTTP option
    is an alternative for the AI side, but the app needs a local link to its sidecars either way.

### Recommendation

1. **Linux (x86_64) first, then macOS (Apple Silicon only).** Linux needs no fee and no signing,
   runs on free CI, can be tried on the owner's PC in a VM, and forces every seam
   (single instance, IPC, tray, supervision, paths) that macOS reuses. macOS is the larger audience
   for consumer cameras but costs 99 USD per year, a Mac to test on, a custom FFmpeg bundle and
   notarization; do it when the owner wants it and has a Mac.
2. **Cut for the first release on each OS:** the custom title bar and Snap Layouts, WinML GPU
   detection (CPU `tract` only), the Eco working-set trim, the EZVIZ Studio importer, accent-colour
   following, in-app auto-update (link to releases), Flatpak, universal macOS binaries, Intel Macs,
   `--perf-report` outside Windows, and always-on-top popups on Wayland.
3. **Do M0 first on its own** (it keeps Windows green and turns the advisory `portable` CI job
   into a real build for both OSes) and stop there if the owner wants to see the cost before committing.

## 10. Decisions for the owner

- **Scope and money:** support Linux and/or macOS at all, and the 99 USD per year Apple Developer
  Program if macOS is wanted (the same membership covers iOS options B and C in `docs/mobile.md`).
- **Legal:** distribute an FFmpeg build (LGPL, self-built) inside macOS and AppImage bundles, and its
  notices (`THIRD_PARTY_NOTICES.md`). Per `AGENTS.md`, any release or push needs fresh approval.
- Technical decisions (updater TLS, data folder, Unix sockets, tray backend) are mine to record as ADRs when the work starts.

## Sources

Read 2026-12-06 unless noted. Repo paths above. Web: eframe README and crates.io feature list
(0.38.0); tray-icon README (0.28.0: platform notes, `ksni` and `libappindicator` backends);
notify-rust README (4.19.0: macOS and Windows backends); gilrs README (platform table);
cpal README (backends); keyring store crates and `interprocess` README on crates.io / GitHub;
`apple-native-keyring-store`, `dbus-secret-service-keyring-store`, `objc2-user-notifications`,
`cargo-deb`, `cargo-bundle`, `cargo-packager`, `cargo-appimage`, `auto-launch`, `self_update`
(versions and release dates from crates.io); MediaMTX v1.21.4 release assets (GitHub);
GitHub Docs "GitHub-hosted runners" (runner labels and public-repo pricing); Apple Developer
Program page (99 USD per membership year); Wikipedia "OpenGL" (Apple deprecation 2018).

Not verified, so marked above: Cursor and Flatpak-sandbox details; winit window-level support
on Wayland; the macOS 15 Local Network prompt and Gatekeeper override behaviour (from memory);
FFmpeg hwaccel behaviour per OS (from FFmpeg knowledge, not measured); whether Homebrew and
Debian FFmpeg builds are GPL (believed, check `ffmpeg -version`); the EZVIZ helper's live
path on real hardware (read, not run); `cargo-packager` maintenance status. The Flathub runtime's
FFmpeg extension was not checked (the page was unavailable).
