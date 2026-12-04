# Changelog

All notable changes to Peeper will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Grid header buttons (ADR-0041): an **Eco** leaf that turns Eco mode on or off in one click
  (outlined when off, filled when on, announced as a check box), **Refresh** to reconnect the
  cameras on the page that are not live, and **Fullscreen** for the selected camera.
- Shortcuts: `Ctrl+E` turns Eco mode on or off and `Ctrl+K` opens the camera list with the focus
  in its search.
- The camera list has a **Your home** title, a `Ctrl K` key cap in the search box and a
  full-width cream **Add camera** button at the bottom.
- Camera groups: right-click a camera in the list (or `Shift+F10`) and choose **Set group…**.
  The list shows cameras without a group first, then each group under a foldable header with
  its count; a search opens every group. The group is saved per camera in `config.toml`.
- Fullscreen view: a top bar (Back to grid, name, state, clock), a tool bar and a filmstrip of
  the page's other cameras (last picture, click to switch). Fullscreen hides the rail, the
  camera list and the page header so the camera fills the window. The bars hide after 3 seconds
  without mouse movement and come back with it. Peeper remembers the open fullscreen camera.
- Playback header (ADR-0041), ready for the playback screen: back, **Playback · camera name**,
  previous day, the date, next day and **Today** (both stop at today), **SD card** / **Cloud**
  source chips (a source with no recordings is disabled) and **Close (Esc)**, on one 52-point
  row in English and Vietnamese. It is not on screen yet; the playback screen adopts it when
  the playback work lands.
- The Playback timeline also shows the camera's own alarm list for the day (ADR-0037),
  so alarms from before Peeper started appear as markers and under **Jump to event**. The EZVIZ
  bridge reads it with the same sign-in and rate-limit handling as alarm notifications (an
  optional `after` on `events.list`, protocol still 1.x), at most 12 pages per day. It is read
  once when you open a day, cached per camera and day, and skipped while Eco mode is on and the
  window is away. If it can't be read, the markers come from the in-app history, with no error.
- Automatic retry for failed tiles (ADR-0035): a tile that cannot connect tries again after 2,
  5, 15 and 30 seconds, then every minute for as long as it is on screen, and its card shows
  **Retrying in N s** with a **Retry now** button. Hidden tiles (Playback, minimised window,
  Eco mode) pause and retry as soon as they are shown again; a network change or wake from
  sleep retries at once. A wrong password, a missing verification code or an account that must
  sign in again still waits for you instead of looping.
- The Playback timeline shows the day's alarms for the camera as markers (red for a person,
  amber for motion and other kinds) and lists them under **Jump to event**: click one to play
  the recording at that time. Markers come from the in-app notification history and the
  camera's own alarm list (see above).
- A play bar under the Playback picture (ADR-0036): **Pause** / **Resume** (Space), **Back 10
  seconds** / **Forward 10 seconds** (Left / Right; holding an arrow jumps once) and the
  current time. The speed chips are shown greyed with a tooltip because SD card recordings play
  at normal speed only.
- Drag on the Playback timeline to select up to 10 minutes of one recording, then **Play from
  start of selection** or **Save clip** with those times; drag a grip to move an end, **Esc**
  clears the selection.
- AI agents (MCP, ADR-0038): `peeper-mcp.exe`, installed next to `peeper.exe`, lets Claude Code,
  Claude Desktop, Cursor and other MCP apps use the running Peeper. Off by default: **Settings** ->
  **Advanced** -> **Allow AI agents (MCP)** turns on read-only tools (status, cameras, snapshot,
  recent alarms with pictures, Eco mode, update status) and **Let AI agents control Peeper** adds
  actions (open a camera, layout and page, recording, Eco mode, local detection, PTZ move and
  presets). Only your Windows user can connect, over a local named pipe; there is no network
  port. Peeper shows when an agent is connected and logs the tool name of every call, nothing
  else. Setup for each app is in `docs/mcp.md`.
- Mobile preview (ADR-0042, ADR-0043, ADR-0044): Android debug APK and iOS unsigned IPA built by
  CI (`.github/workflows/mobile.yml` and `.github/workflows/ios.yml`), sideload only. The mobile
  engine `src/camdeck-mobile` is a UniFFI library with in-process EZVIZ and Imou bridges. Native
  decoding via MediaCodec (Android) and VideoToolbox (iOS); no FFmpeg on mobile.
- Seamless updates (ADR-0039). Peeper checks for updates at start and every 6 hours and
  downloads a new version in the background (not in Eco mode or on a metered connection). The
  download resumes after an interruption, retries, and must match the release's SHA-256 and be a
  Peeper installer. A notice, a dot on **About** and a Windows notification say "Peeper X.Y.Z is
  ready to install" and open the new update dialog: what's new, progress, **Install and
  restart**, **Later** and **Skip this version**, with the current version and the installer
  size. Install and restart closes Peeper cleanly, installs silently into the
  folder Peeper runs from and starts it again; a failed install keeps the old version and shows
  the error at the next start.
- **Settings** -> **Start-up and updates** -> **Download updates in the background**, on by
  default.
- **Skip this version** in the update dialog: automatic checks stay quiet until a newer version
  is released. A developer build never downloads or installs an update; its dialog links to the
  release page instead.
- CI builds the MSI and runs the installer smoke test (install into a custom folder, upgrade,
  uninstall) on every pull request, not only on a release tag.

### Changed
- The main window follows the Hearth mockup more closely: a house mark at the top of the rail,
  a state circle on failed and offline tiles, and a moon with a moving bar while a battery
  camera wakes up. The alarm border follows the tile's rounded corners. When a selected tile
  also shows an alarm border, the selection ring moves inside it so both stay visible.
- Playback opens under the Hearth header: back, the camera name, the day picker with Today,
  SD card and Cloud source chips, and Close. Save picture, Save clip and Refresh moved to the
  right end of the play bar. Cloud recordings still can't play, so the Cloud chip says so.
- Camera list rows no longer show a LAN/Cloud chip (the source is in the tooltip), and a group
  header shows its count right after the name.
- The Playback timeline follows the new design: one taller strip with the hour labels inside,
  recordings as a band, the playing range shaded with a playhead grip, and a legend for
  recordings, people, other alarms and cloud-only recordings.
- A crashed cloud bridge restarts on the same schedule (2, 5, 15, 30 s, then every minute)
  instead of doubling up to 5 minutes. Five crashes within 10 minutes still disable it until
  you click **Connect**.
- Mobile builds (ADR-0042): `camdeck-media` splits its platform-neutral RTSP demux, record format
  and a pull-style live seam (`live`) from the Windows-only FFmpeg, D3D11, WASAPI and named-pipe
  code, and the Job Object spawner in `camdeck-bridge` is Windows-only. Desktop behaviour is
  unchanged. `scripts/check-mobile.ps1` checks every non-UI crate for Android and iOS.
- Public source and licence (ADR-0044): repository is public, first-party code stays `MIT OR
  Apache-2.0`, UniFFI is MPL-2.0.
- Panels and dialogs now match the "A. Hearth" redesign (ADR-0033, ADR-0040) across light and dark
  themes in Vietnamese and English:
  - **Notification Center**: 460 px panel with Bell header icon, right-aligned **Mark all read**,
    quick category filter chips (**All**, **People**, **Motion**, **System**) alongside the camera
    filter, day-grouped headers (**Today**, **Yesterday**, earlier dates), rounded 16:9 picture
    cards with `HH:MM` timestamp pills, 54×54 icon tiles for pictureless events, unread accent
    dots, and explicit **View picture** / **Playback** buttons for keyboard and gamepad users.
  - **Picture Lightbox**: full-viewport dark scrim painted above the Notification Center, large
    rounded 16:9 picture with `HH:MM` pill, floating circular close/previous/next controls,
    `Esc` and `Left`/`Right` keyboard navigation, caption bar with **Save picture** (writes to
    the snapshot folder) and **Play back** actions.
  - **Settings**: 880×640 footerless layout with a 216 px warm-surface left sidebar, active
    `accent_soft` pill, Hearth segmented controls (Theme with Sun/Moon icons, Language, Detection
    device, Detection speed, Decoding), labelled accent swatches with a live preview box,
    zero-padded Do Not Disturb time range, Gamepad status dot and 2-column keycap summary, Local
    detection privacy subtitle, separated **Start-up** and **Updates** cards, and a **Bridges**
    shortcut in **Advanced** while keeping **Eco mode** first.
  - **Add camera**: 3-step Hearth wizard (**Choose method** → **Connect** → **Finish**) with 2×2
    choice cards (Scan recommended default, Manual, Vendor bridge, Import from file), radio-style
    discovery picker, 2-column form with password show/hide toggle, inline connection test, and
    collapsible saved LAN camera management.
  - **About**: centred Hearth layout with the 72 px mark, bold wordmark, version and live update
    status chip, tagline, centred update/notices/licence actions, **Built with** technology chips,
    local-privacy footer, and author links.
- **Check for updates once a day** is now **Check for updates automatically** and checks every
  6 hours.

### Fixed
- Fullscreen no longer repaints every frame while idle: it asks for one repaint when the bars
  are due to hide, and none while the pointer or focus holds them (the clock still ticks).
- The "Waking up" bar on a sleeping camera repaints ten times a second instead of every frame.
- Ctrl+E and Ctrl+K do nothing while a text field has the keyboard, so typing "e" or "k" with
  Ctrl in the camera search no longer flips Eco or moves the focus.
- A group of one camera reads "1 camera" instead of "1 cameras".
- Group names that differ only in case now join into one group when the config loads, spelled
  the way they first appear.
- The Eco leaf outline is worked out once and reused instead of on every frame.
- A camera in the list showed "Offline" while its tile said "Connecting"; the list now reads the
  same live state as the tile.
- A tile that failed while Playback was open (or failed before it) showed "Can't connect" after
  Playback closed until its slow retry came due; it now reconnects at once. Closing Playback
  while the window was hidden in Eco mode no longer leaves the detection camera stopped.
- Mobile LAN cameras: a camera that answers RTSP but not ONVIF no longer shows **Offline** when
  it has an RTSP path; the live stream decides, as on the desktop. A LAN camera saved without a
  password connects without credentials (ADR-0007) instead of failing with an auth error.
- Mobile LAN cameras: a camera that is really off no longer flaps between **Connecting** and
  **Offline** every probe. After a failed stream it stays offline for 30 s, doubling to at most
  300 s, and a refused login is not retried (it can lock the camera out) until the camera is
  renamed or added again. Snapshot and PTZ now treat an RTSP-only camera the same way as live.
- Alarm picture viewer no longer opens behind the Notification Center panel, and Previous/Next
  navigation now steps cleanly across picture-bearing alarms in list order.
- The installer remembers a custom install folder, so an upgrade without `INSTALLFOLDER` no
  longer installs a second copy in the default folder.
- Seamless updates are safer: the update helper runs `msiexec` from the Windows system folder by
  its full path, hashes the installer again just before installing, waits for Peeper's own
  helper programs in the install folder to close (it never closes them, nor anything outside
  that folder), and treats an unclear wait as "Peeper still running". An install that needs a
  Windows restart (code 3010) now says so instead of "Updated", and every helper failure is
  written to the install report.
- A new download no longer deletes the update helper or the install report.
- A build run from a source folder counts as installed only when Windows Installer registered
  that same folder, not when Peeper is installed anywhere else on the machine.
- A staged update is checked again every 6 hours, and a newer release replaces it.
- EZVIZ detection area: when Peeper cannot read a camera's area, it now says why ("an area
  row is wider than the grid", "the number of area rows doesn't match the grid height", ...)
  instead of "vendor error". The bridge log gets a `motion area reply` line with counts only
  (grid size, number and width of the rows), so the cause can be confirmed without exposing
  the area. A failed save now restores the old area in the form the camera accepts.

## [0.3.0] - 2026-12-04

### Added
- Eco mode (ADR-0034): **Settings** -> **Advanced** -> **Eco mode**, off by default, with an
  **Eco** badge in the title bar that turns it off with a click. It applies at once and uses as
  little CPU and power as possible while alarms keep arriving: Auto quality plays the sub stream,
  video redraws at most about 10 times a second, local detection runs at the Saver speed (the
  saved speed is kept) and, while the window is minimised, covered or not in focus, cameras
  without local detection stop their stream after the usual 10 s. Cameras with local detection
  keep a stream decoding in the background and feed the detector without drawing, so alerts keep
  flowing. Cloud alarms from EZVIZ and Imou are not affected. With Eco mode off nothing changes.
- Accent colour (ADR-0031): **Settings** -> **Appearance** -> **Accent colour** offers Blue
  (default), Teal, Green, Amber, Rose, Violet, Graphite and **Follow Windows accent** (blue when
  Windows reports none). The choice is saved, applies at once without a restart and tints focus
  rings, selected tiles, primary buttons, toggles and links in both light and dark themes. Every
  preset keeps text on the accent at WCAG AA (4.5:1) and the accent itself at 3:1 against the
  surfaces. Error, warning, success and info colours stay fixed. The swatches have names for
  screen readers and are reachable by keyboard.
- Local object detection can run on the GPU (ADR-0030) through Windows ML and DirectML, with
  no extra DLLs. The new **Detection device** setting (Auto / GPU / CPU, default Auto) replaces
  the disabled **Use the GPU** switch. Auto uses the GPU only when it loads, is not a software
  adapter, matches the CPU on a self-check and is clearly faster than the CPU; if the GPU
  fails while detecting, Peeper falls back to the CPU once, logs the error kind and keeps
  detecting. If the last run crashed while loading the GPU, the CPU is used until the setting
  is changed. The detection status line shows the device in use. On the test machine a frame
  takes about 5 ms instead of 34 ms, at the cost of roughly 175 to 220 MiB more memory.
- Scheduled PTZ presets per camera (ADR-0029): configure timed preset moves (24-hour local
  `HH:MM`, days of the week, preset number, per-row and per-camera enable switches) from the
  tile **More** menu -> **Preset schedule** for cameras with PTZ preset support. Runs while
  Peeper is open with no retroactive moves at start-up, handles DST transitions and clock
  jumps without double-firing or post-sleep bursts, resolves same-minute collisions in favour
  of the last-defined row, and reports failed moves in the Notification Center (one entry per
  camera and row, not one per day). A manual PTZ move pauses that camera's schedule for
  5 minutes; a move that was held fires once afterwards if it is still its slot. Preset numbers
  are checked against the camera's real preset list and never guessed.

### Changed
- The main screen has the "A. Hearth" look (ADR-0033, first slice), in light and dark. A narrow
  icon rail at the left holds the back-to-grid, notifications, preset schedule, add camera,
  settings and about buttons; next to it a camera list with search and the Import, Bridges and
  defence-mode actions; above the grid a header with the title, the page buttons and the
  1/4/9/16 layout switch (these moved from the title bar). Tiles are rounded, show chips for
  recording time, resolution, source and state (dot, icon and word, never colour only), mark
  the selected tile with an accent ring, and show their action buttons on hover or keyboard
  focus. Tab follows the order on screen. Dialogs and Settings are unchanged for now.
- Detection boxes follow moving objects smoothly and stale boxes clear faster (ADR-0025).
  **Settings** -> **Local detection** has a new **Detection speed** row: Saver (2 fps per
  camera, 8 in total), Balanced (5 and 15, the default for new installs) and Real-time (10 and
  30). Higher speed uses more CPU or GPU. Existing settings are kept, so a saved 2 and 8 shows
  as Saver until you pick another. A box now glides to its new place over one sample interval,
  is held for about three intervals (0.4 to 1.5 s) and fades in 0.3 s, and a fast mover keeps
  one box instead of starting a new one. The limits are now 1 to 15 fps per camera and 1 to 40
  in total.

### Fixed
- Popups (Settings, Notification Centre and the other dialogs) are no longer always on top. A
  popup now appears in front of other windows when it opens and then behaves like any window, so
  it no longer covers the application you switch to or stays over the main window. A new
  **Settings** -> **Appearance** -> **Keep popups on top of other windows** switch, off by
  default, restores the strict always-on-top behaviour (ADR-0026).
- Settings text no longer runs under its controls. A row's label and subtitle now wrap in the
  space the control leaves, so the **Detection device** and **Detection speed** notes and the
  **Detection speed** title no longer sit on top of their radio buttons, in Vietnamese and
  English at the narrowest dialog width. The radios drop under the label when they do not fit
  beside it, the **Data folder** path wraps under its label, and a rail label that is wider than
  its pill (Vietnamese "Khởi động và cập nhật") ends in an ellipsis with a tooltip instead of
  spilling out of it.
- `scripts\package.ps1` now copies the FFmpeg DLLs next to `peeper.exe`, so a packaged build
  starts instead of failing with "avcodec-63.dll was not found". A missing DLL stops the script.
- EZVIZ detection area and sensitivity reads. The bridge answered `unreadable motion area
  response` and `unreadable sensitivity response`, so the area overlay and the quick controls
  could not read the camera. The parsers now accept the reply shapes seen in the wild (body or
  wrapper such as `data` or `result`, alternative key names, numbers sent as strings, the area
  as a string or a list of masks). They still refuse an area that does not fit its grid. This
  is best-effort: the real reply shape could not be proven offline. When a read still fails,
  the bridge log has a warn line with the HTTP status, the vendor code and the key names and
  JSON types of the reply (never a value), so the next fix needs no guessing.
- EZVIZ notification pictures that always failed with "vendor error". The picture fetch now
  follows redirects (plain, over https, never with the session header), upgrades an `http` picture
  URL to `https`, opens a framed multi-image envelope, ignores bytes after the image and no
  longer blames the wrong key for a damaged picture. Best-effort: the real cause could not be
  proven offline. A failed picture now logs a warn `alarm picture failed` with the stage, HTTP
  status, content type, size and body kind (never the URL, the key or the bytes).
- The EZVIZ bridge log stayed empty after an in-place upgrade. The cause could not be proven
  from code (the writer is unchanged since 0.2.1). The most likely one is the daily 10 MB cap
  of the log file, which the per-request debug lines used up while the writer went silent, or
  one write error that stopped the writer for good. Fixed on every side: bridges now honour the
  `logLevel` the app sends (default info), so the per-request lines no longer fill the cap; the
  app writes a warn line in `camdeck.<date>.log` when a bridge log reaches its daily limit or
  cannot be written; the writer tries again every 30 s after a write error instead of giving
  up; and each bridge writes one `bridge started` line per start.
- The bridge log (`logs\bridge-<id>.log`) no longer goes silent once it grows past the 10 MB
  daily limit. The file used to be appended across days, so after one line on a new day the
  next start counted the whole file as today's and wrote nothing more until midnight. The file
  now holds one UTC day: on the first write of a day, a file from an earlier day (or an
  oversized one left by an older release) is renamed to `bridge-<id>.log.1`, replacing the
  previous one, and a fresh file starts. Only one old file is kept, so read `.log.1` for
  yesterday's lines. If the rename fails (for example the file is locked), logging continues
  in the same file and says so with one line.

## [0.2.1] - 2026-12-04

### Added
- Notification Centre: clicking the picture in an alarm card opens it larger in the picture viewer (also by keyboard); clicking elsewhere on the card still opens playback. The viewer closes on `Esc` or a click outside it.
- GitHub Actions CI (`.github/workflows/ci.yml`): every pull request and push to `main` runs `scripts\check.ps1` on `windows-latest`, plus an advisory build of the platform-neutral crates on Ubuntu and macOS. Actions are pinned to commit SHAs and Dependabot keeps them and the cargo dependencies current (weekly, grouped).
- GitHub Actions release (`.github/workflows/release.yml`): pushing a tag `v<version>` that is on `main` builds the MSI with WiX 6 from the official NuGet packages, runs the installer smoke test and publishes the release with the `.sha256` using the built-in token. `scripts\fetch-wix.ps1` downloads WiX with a pinned SHA-256 per package.
- `CAMDECK_CI=1` mode for `env.ps1`, `fetch-tools.ps1` and `installer-smoke.ps1`, so the E:-based scripts run on a CI runner. Local behaviour is unchanged.
- `LICENSE-MIT` and `LICENSE-APACHE`, the texts of the `MIT OR Apache-2.0` licence.
- `docs/process.md` (workflow, test pyramid, review loop, CI gates, Definition of Done) and `docs/tooling.md` (tool inventory).

### Fixed
- A camera that is waking up at launch connects without manual retries: a tile that never
  showed a frame and gets "camera offline or asleep" (VTM 5404) shows "Waking the camera" and
  retries every few seconds for up to 45 s before it says "Can't connect" (ADR-0028).
- Local detection showed nothing and said nothing when the master switch was on but no
  camera had a mode. Settings now has a status line (no camera set, no picture analysed,
  model missing or failed, worker not started) with a one-click **Turn on Objects for all
  cameras**, an Objects tile shows a badge when the model is unavailable, and each stuck
  state is logged once at warning level.
- That button saves once for all cameras instead of once per camera, keeps each camera's
  Person, Vehicle and Animal choices, and is hidden while no camera has been added (the
  status then says to add one).
- Cameras that the **Cameras at once** cap turns away now say so: a "Not analysed: limit of N
  reached" badge on the tile and a note in Settings.
- The model messages are translated, say that Motion still works, and no longer show the
  raw English error and file path; the cause stays in the log.
- Detection badges stack under the recording and siren badges instead of overlapping them.
- The "no picture analysed" state clears when pictures flow again instead of staying stuck.
- The real-model test says `SKIPPED` when the model file is absent; set
  `CAMDECK_REQUIRE_MODEL=1` to make that a failure.
- Settings: the Decoding and Do Not Disturb controls now sit at the right edge like every other row.
- Notification Centre: a preview that could not load now shows a warning marker instead of an empty box, and the failure is logged (kind only) at warn level.
- `scripts\release.ps1` no longer fails with exit code 128 on `git push` when Git for Windows' `usr\bin` is missing from `PATH`; it restores `usr\bin` for the push only.

## [0.2.0] - 2026-12-04

### Added
- Floating OS-window popups (`eframe` multi-viewport) for all dialogs and the Notification
  Center, allowing popups to be dragged outside the main window and onto other monitors while
  remembering position and size per dialog kind in `layout.toml` (ADR-0026).
- Beeper-inspired popup design language (`docs/design/popups.md`), pill toggle switches, grouped
  settings cards, ghost buttons, and two-column sectioned Settings layout in both light and dark
  themes.
- Project documentation: README, user guide, development and release guides, docs index,
  CONTRIBUTING, SECURITY and this changelog.
- Settings: **Start Peeper when I sign in to Windows** (off by default). It writes or removes the per-user `Run` value `Peeper`, no administrator rights. The dialog reads the real registry state, Peeper repairs the value when the install folder moved, and uninstall removes it.
- About Peeper dialog: logo, version, "Made by Le Thuc Thanh Tu" with email, website and GitHub links, the licence (MIT OR Apache-2.0) and the third-party notices.
- Check for updates (About, plus once a day after start, setting on by default). It reads the latest GitHub release of `lethucthanhtu/peeper`, shows its notes, and **Download and install** downloads the MSI, verifies size and SHA-256 and starts `msiexec /i`. Uses WinHTTP, so `peeper.exe` still has no TLS library (ADR-0024).
- `scripts\release.ps1` publishes a built MSI and its `.sha256` as a GitHub release; see docs/release.md.
- Local detection (ADR-0025), off by default: per camera Off, Motion or Objects. Objects
  marks people, vehicles and animals with the YOLOX-nano model run on the CPU (tract), with a
  colour per class, label, confidence and fade-out on the tile and in fullscreen. Motion
  draws changed regions with an adjustable sensitivity. A worker drops frames instead of
  waiting and keeps to a per-camera and global frame budget. Optional, throttled
  notification centre entries.
- Camera alarm events highlight the tile with a border and a kind badge for a few seconds
  when local detection is off for that camera.
- Settings has **Local detection** and **Start-up and updates** sections in its sidebar. The
  run-on-startup and daily update check switches, the detection settings and the per-camera
  person, vehicle and animal choices use the new toggle switches, and **About Peeper...** opens
  as a floating popup in the new design.
- Detection area: show the cells a camera watches for motion over the tile, and edit them for
  EZVIZ and Imou cameras (More menu). LAN/ONVIF cameras show their area read-only. Bridge
  protocol 1.3 adds the `detectionArea` setting (ADR-0027).

### Fixed
- Cloud cameras connect on the first attempt at launch: a tile shows "Connecting" until its
  bridge has signed in the saved accounts and listed the cameras, instead of failing and
  showing "Reconnecting" or "Can't connect" (ADR-0023).
- Detection boxes draw below a tile's name bar, badges and hover bar instead of over them.
- The update installer is checked again (size and SHA-256) right before it starts; a file
  that changed since the download is deleted and the update reports the mismatch.
- Saving a detection area that an EZVIZ or Imou camera did not keep now reports when putting
  the old area back failed too, instead of always saying the old area was restored.

## [0.1.0] - not yet tagged

First build that can replace EZVIZ Studio for the owner's cameras.

### UI and grid
- 1/4/9/16 tile grid with pages, fullscreen (double-click), per-tile status badges and automatic reconnect (90bdf33).
- Camera list sidebar, drag-and-drop to assign cameras to tiles (7481c8f).
- Frameless window with optional system title bar (b96a802).
- Live quality selector per camera: Auto, Smooth, HD in the tile More menu (9f9247b).
- Settings dialog: Appearance (Language, Theme, system title bar), Storage (Snapshots, Recordings folders), Advanced (Decoding Auto/CPU, Log level, Data folder), Gamepad, Notifications (2026-12-03).

### LAN and ONVIF cameras
- Add camera dialog: network scan (WS-Discovery), manual entry, test connection (76963ed, 33a3cec).
- Brand presets for EZVIZ, Imou/Dahua and generic cameras (RTSP paths, default user `admin`).
- Password stored in Windows Credential Manager, never in config files (f83ad8b).
- ONVIF device/media/PTZ/snapshot client (9601005).
- Camera import from EZVIZ Studio (one-time) with IP check (0b4fbe4).

### EZVIZ bridge
- Bridge with `captcha_sms` login (email/phone, password, region, SMS/email code, picture captcha) (b96a802, f9a0bc0).
- TLS via rustls + ring, 32-bit `ezviz-cas.exe` helper for stream key decryption (38f191e, 5ba1cf2).
- Live streams, PTZ (presets, continuous, tap-to-point), snapshots, audio listen (8e5e090, cbac7ac).
- SD card playback and cloud recordings listed on timeline (eea3dff, 526dca7).
- Clip export up to 10 minutes (8840155, ce7408f).
- Quick controls via `settings.get/set`: Privacy, Tracking, Light, Flip, Siren, LED, Detection (Sensitivity, Human, Vehicle), Night vision (Smart, Colour, IR, Off), Defence mode (Home, Away, Sleep, Off) (b891c0e, b357b2b, 5e336a4, 7282f3d).
- Device sheet: model, firmware, masked serial, Wi-Fi %, storage cards, restart with confirm (6c92d03, cbac7ac).
- Alarm pictures decrypted with verification code (087ee5d, 17845c9).
- Defence mode, detection and night vision read-back (06374ff, 5e336a4).

### Imou bridge
- Bridge with `app_key` login (App ID, App Secret) for Imou, Dahua and Lechange (f9a0bc0).
- Protocol 1.2 (manifest v2, capability v2 flags, settings.get/set) (ddcab0c).
- Live, PTZ, snapshot, playback, cloud listing, events (f9a0bc0, c02b306).
- Quick controls: Detection (Human, Vehicle), Night vision (Smart, Colour, IR, Off), Siren with expiry (c02b306).

### Playback and clips
- 24-hour timeline with day navigation, segment selection, play latest (8840155, 348082e).
- SD card badge, cloud badge (526dca7).
- Snapshot save from playback (8840155).
- Clip export dialog with progress, 10-minute max, folder picker (8840155, ce7408f).
- LAN cameras do not support playback yet; cloud recordings cannot play in Peeper yet (8840155).

### Notifications
- Notification centre with event pictures, filters by camera and kind (268aa42, 632d5b0).
- Event kinds: Motion, Person, Vehicle, Pet, Face, Line crossing, Area intrusion, PIR, Sound, Baby crying, Doorbell, Lens blocked, Scene changed, Video lost, Door sensor, Emergency, Smoke, Gas leak, Water leak, Low battery, Storage error, Offline, Online, Privacy changed, Defence changed, Alert (a4366e8).
- System toasts with Do Not Disturb hours and camera/kind filters (343df62).

### Gamepad
- Xbox, PlayStation and generic controllers supported (8e5e090).
- Default mapping: A fullscreen, B back, X snapshot, Y mute, Start more menu, Select cycle grid, bumpers prev/next, D-pad pan/tilt, sticks zoom, triggers zoom.
- Hold button + D-pad for presets 1-4 (8e5e090).
- Configurable deadzone, PTZ speed, invert Y, background mode, remappable buttons, test panel, reset to default (8e5e090).

### Internationalization
- Typed catalogue in `src/camdeck-app/src/i18n/` with `Lang {Vi=0, En=1}` and `LanguagePref {Vi, En, System}` (9f9247b).
- English and Vietnamese strings generated by `define_keys!` macro, compiler-enforced exhaustiveness.

### Installer
- Per-user WiX MSI (no admin), default `%LOCALAPPDATA%\Programs\Peeper` (4f33f23).
- Desktop shortcut off unless `INSTALLDESKTOPSHORTCUT=1` (4f33f23).
- Requires 64-bit Windows 10+ (4f33f23).
- Data folder never packaged; upgrade and uninstall keep it (4f33f23).
- Credentials stay in Credential Manager (4f33f23).
- Brand: v3-F ping mark as interim logo (10a14d4).
- App renamed from CamDeck to Peeper (377c78b).
- Previous Inno Setup installer removed (4f33f23, 66f1144).

### Architecture and infrastructure
- Approach C: standard protocols (RTSP/ONVIF) in-process as `lan` provider; proprietary brands as out-of-process bridges speaking `camdeck-bridge/1` (JSON-RPC 2.0 over stdio, Content-Length framing) (76963ed, 2ad7530).
- Bridge supervisor: Job Object, backoff, disabled after 5 crashes in 10 min (1d53d4f).
- Bridge protocol v1.2 with capability v2 flags, settings.get/set (ddcab0c).
- Bridge manifest v2 drives name, sign-in flow and cloud hint (e5f5d49).
- 11-crate workspace (camdeck-app, camdeck-core, camdeck-media, camdeck-lan, camdeck-bridge, camdeck-config, camdeck-bridge-sdk, camdeck-bridge-ezviz, camdeck-bridge-imou, camdeck-bridge-testkit, tests) (377c78b).
- Data folder: `CAMDECK_HOME` if set, else `<exe dir>\data`; `.write-test` on start, exit code 2 on failure, no fallback (d7af729, fa4935d).
- Presets embedded from `src/camdeck-lan/presets.toml`; bridges loaded from `<exe dir>\bridges\<id>\` (377c78b).
- Windows Credential Manager via keyring-core, target names `camdeck/lan/<uuid>` and `camdeck/bridge/<bridgeId>/<accountId>/<name>`, 2560-byte cap, SecretString redaction (f83ad8b, f32f8fa).
- FFmpeg pinned to n9.0.2 (BtbN LGPL shared) with SHA-256 checks; MediaMTX v1.21.4 (38f191e, 5ba1cf2).
- Scripts: `fetch-tools.ps1`, `env.ps1`, `package.ps1`, `check.ps1` (15 steps), `bridges.ps1`, `deny.ps1`, `check-deps.ps1`, `installer.ps1`, `installer-smoke.ps1` (5ba1cf2, fdd01ea).
- CI checks: fmt, clippy -D warnings, typos, machete, bridge without host, test binaries, helpers, package layout, conformance, nextest (REQUIRE_HELPER, REQUIRE_CONFORMANCE), deny, audit, check-deps, third-party notices (fdd01ea).
- deny.toml bans: rusqlite, rustls (except in bridges), native-tls, openssl, aws-lc-rs, wgpu, etc. (38f191e).
- THIRD_PARTY_NOTICES.md covers FFmpeg LGPL-2.1-or-later, pyezvizapi Apache-2.0, rustls/ring (EZVIZ bridge only), MediaMTX (38f191e).
- Rust 2024, toolchain 1.100.0, license MIT OR Apache-2.0.

### Security
- No secrets in logs, config or repo. Tests use fake credentials only (AGENTS.md).
- Bridge stderr capped at 8 KiB/line; bridge crashes are isolated (Job Object) (1d53d4f).
- TLS only in bridges, not in `peeper.exe` (ADR-0012).
