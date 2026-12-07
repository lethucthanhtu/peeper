# Peeper

> One light Windows app for the cameras in your home, whatever the brand.

Peeper shows and controls EZVIZ, Imou/Dahua and ONVIF/RTSP cameras in a single grid. It
replaces EZVIZ Studio (a 32-bit Qt4/CEF app of about 750 MB) with a small native app that
aims for low RAM use, fast start and smooth live video.

The app was called CamDeck. The crates, the `CAMDECK_HOME` variable, the credential keys
and this repository keep that name.

> **Status: under construction.** Peeper is a pre-1.0 project and is not ready for general
> use. Version 0.1.0 is the first build that can replace EZVIZ Studio for the owner's
> cameras.

![Peeper showing four demo camera feeds in a 2x2 grid](docs/images/grid.png)

## Why this exists

Every camera brand ships its own heavy app, and none of them show the others' cameras.
Peeper keeps one grid for all of them. Standard protocols (RTSP, ONVIF) run inside the
app. Proprietary or cloud-only brands run as separate helper programs called bridges, so a
crashing bridge never takes the app down.

## Features

- **Live grid** of 1, 4, 9 or 16 tiles with pages, fullscreen, per-tile status and
  automatic reconnect.
- **LAN cameras** over RTSP and ONVIF, added by network scan (WS-Discovery) or by hand,
  with presets for EZVIZ, Dahua/Imou and generic cameras.
- **Cloud accounts** through bridges: EZVIZ (SMS code sign-in) and Imou/Dahua/Lechange
  (appKey sign-in). A camera that is on both the LAN and the cloud uses LAN video and
  falls back to cloud PTZ when ONVIF PTZ is missing.
- **PTZ** with arrow-key and on-screen pad control, three speeds, zoom, tap-to-point and
  named presets.
- **Snapshots and recording** to local folders you choose.
- **Playback** of SD card recordings on a 24-hour timeline, with picture capture and clip
  export of up to 10 minutes.
- **Notifications**: a notification centre with event pictures, filters, and optional
  Windows notifications with Do Not Disturb hours.
- **Quick controls and device sheet** on cameras that support them: privacy, tracking,
  alarm light, flip, siren, status LED, detection and night-vision settings, storage,
  firmware and restart.
- **Detection areas**: edit the camera's own area, or draw one per PTZ preset for local
  detection and, if you want, for the camera's own alerts.
- **Tray icon**: Peeper can keep running in the background when you close the window.
- **Push-to-talk** two-way audio on cameras that support it.
- **Gamepad** control of the grid and PTZ (Xbox, PlayStation and generic controllers).
- **One-time import** of cameras from an existing EZVIZ Studio profile.
- **Vietnamese and English** UI, light, dark or system theme.
- **Phone apps (preview)** for Android and iOS, sideload only. See [docs/mobile.md](docs/mobile.md).
- **Secrets stay in Windows Credential Manager.** Passwords and verification codes are
  never written to config files or logs. See [SECURITY.md](SECURITY.md).

What a given camera offers depends on its brand and bridge. The UI shows a control only
when the camera advertises the matching capability (live, ptz, snapshot, audio, playback,
discovery, events).

## Screenshots

| Focus on one camera | Add a camera |
|---------------------|--------------|
| ![One camera shown large, with its toolbar](docs/images/focus.png) | ![The add camera dialog, filled in with fake values](docs/images/add-camera.png) |

| Settings | Light theme |
|----------|-------------|
| ![The settings window](docs/images/settings.png) | ![The same 2x2 grid in the light theme](docs/images/grid-light.png) |

The feeds in these pictures are demo video, not real cameras: Big Buck Bunny, Sintel and
Tears of Steel (c) Blender Foundation, CC BY 3.0 (peach.blender.org, durian.blender.org,
mango.blender.org). See [docs/images/CREDITS.md](docs/images/CREDITS.md).

## Quick start

### Install the MSI (Windows 10/11, x64)

1. Build or obtain `Peeper-<version>-x64.msi`. See [docs/release.md](docs/release.md) for
   how to build it and for install, upgrade and uninstall details.
2. Double-click the MSI. It installs for the current user only and needs no
   administrator rights. The default folder is `%LOCALAPPDATA%\Programs\Peeper`.
3. Start **Peeper** from the Start menu.
4. Click **Add camera**, then follow the [user guide](docs/user-guide.md).

Peeper keeps its data in `<install dir>\data`. Upgrades and uninstall leave it in place.

### Build from source

You need the Rust toolchain, MSVC Build Tools with the Windows SDK, and LLVM, all on the
`E:` drive. Full steps are in [docs/development.md](docs/development.md). In short:

```powershell
scripts\fetch-tools.ps1      # one time: downloads the pinned FFmpeg into tools\
. scripts\env.ps1            # sets the toolchain and CARGO_TARGET_DIR (note the leading dot)
scripts\package.ps1          # release build of peeper.exe plus the bridges
```

The result is in `<CARGO_TARGET_DIR>\release`:

```text
peeper.exe
bridges\ezviz\...
bridges\imou\...
```

Run `scripts\check.ps1` before you merge anything. It runs formatting, lints, tests,
dependency policy and licence checks.

## Repository map

| Path | What is there |
|------|---------------|
| `src/camdeck-app` | The `peeper.exe` binary: egui UI, state, i18n, gamepad. |
| `src/camdeck-core` | Domain types, provider traits and the `SecretStore` trait. |
| `src/camdeck-media` | RTSP and FFmpeg decode, render path, recording. |
| `src/camdeck-lan` | In-process `lan` provider: RTSP, ONVIF, WS-Discovery, camera presets. |
| `src/camdeck-bridge` | Bridge host: manifest, supervisor, protocol client. |
| `src/camdeck-config` | `config.toml` and `layout.toml` models, data folder, Credential Manager store. |
| `src/camdeck-bridge-sdk` | Shared helpers for writing bridges. |
| `src/camdeck-bridge-ezviz` | EZVIZ bridge. |
| `src/camdeck-bridge-imou` | Imou, Dahua and Lechange bridge. |
| `src/camdeck-bridge-testkit` | Fake bridge and protocol conformance runner for tests. |
| `helpers/` | Helper executables used by bridges, for example the 32-bit `ezviz-cas`. |
| `tests/` | Cross-crate integration tests (`camdeck-tests`). |
| `scripts/` | PowerShell build, check, package, installer and tool-fetch scripts. |
| `installer/` | WiX source and brand bitmaps for the MSI. |
| `assets/` | Icons and brand assets. |
| `tools/` | Git-ignored. Pinned FFmpeg and MediaMTX fetched by `fetch-tools.ps1`. |
| `docs/` | Documentation, design records and research notes. |

## Documentation

| Read this | To |
|-----------|----|
| [docs/user-guide.md](docs/user-guide.md) | Use Peeper day to day. |
| [docs/development.md](docs/development.md) | Set up, build, test and extend the code. |
| [docs/release.md](docs/release.md) | Build and ship the MSI installer. |
| [docs/architecture.md](docs/architecture.md) | Understand how the parts fit together. |
| [docs/bridge-protocol.md](docs/bridge-protocol.md) | Read the bridge wire protocol. |
| [docs/bridges/new-bridge.md](docs/bridges/new-bridge.md) | Add a camera brand. |
| [docs/adr/](docs/adr/) | See why a decision was made. |
| [docs/README.md](docs/README.md) | Browse everything. |
| [CONTRIBUTING.md](CONTRIBUTING.md), [SECURITY.md](SECURITY.md), [CHANGELOG.md](CHANGELOG.md) | Project policy and history. |

Rules for every human and AI agent working in this repo are in [AGENTS.md](AGENTS.md).

## Legal and policies

| Read this | For |
|-----------|-----|
| [PRIVACY.md](PRIVACY.md) | What Peeper stores on your device, what it sends and to whom, and how to delete it. |
| [DISCLAIMER.md](DISCLAIMER.md) | Peeper is unofficial; trademarks; no warranty; your duties when you record people. |
| [SECURITY.md](SECURITY.md) | How secrets are kept, and how to report a security problem privately. |
| [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) | How we treat each other in this project. |
| [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) | Licences of third-party software and content. |

## License

`MIT OR Apache-2.0`: use either one. The texts are in [LICENSE-MIT](LICENSE-MIT) and
[LICENSE-APACHE](LICENSE-APACHE). The shipped build also loads FFmpeg (LGPL-2.1-or-later,
dynamically linked). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Credits

Made by Le Thuc Thanh Tu.

- Email: [lethucthanhtu@gmail.com](mailto:lethucthanhtu@gmail.com)
- Website: <https://lttt.dev>
- GitHub: <https://github.com/lethucthanhtu>

The same credit is in **Settings > About Peeper**.

---

Peeper is an unofficial project, not affiliated with or endorsed by any camera maker. See
[DISCLAIMER.md](DISCLAIMER.md).
