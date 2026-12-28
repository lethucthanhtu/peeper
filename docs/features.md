# Feature status

This page says which Peeper features exist, and where: in the Windows app, in the new look
of that app, and in the phone apps. It was checked against the code on 2026-12-23;
the rows about map prediction, camera values and the tracking story were checked on 2026-12-27.
The latest release is `v0.5.50`; `main` is at 0.5.61, which has no release yet.
The page lists the main features; it is not exhaustive.

## How to read the table

**What each column asks**

| Column | A feature counts as ported when |
|--------|---------------------------------|
| Windows today | The Windows app has it, and a user can reach it. |
| New (Hearth) look | Its screen was restyled to the Hearth design ([ADR-0033](adr/0033-hearth-redesign.md), [ADR-0040](adr/0040-hearth-panels.md), [ADR-0041](adr/0041-ui-shell-hearth-parity.md)), and a decision record, a changelog entry or the code says so. |
| Android/iOS | Both phone apps have a screen that uses it. Support in the shared engine alone does not count. |
| GPUI | It runs on the GPUI toolkit. |

No feature is on GPUI: this repository has no GPUI code, and a move to it is not decided.
The column reads **Not yet** in every row for that reason only.

**What each status means**

| Status | Meaning |
|--------|---------|
| Released | In the latest release, `v0.5.50`. |
| On main (not released) | In the code on `main`, but not in `v0.5.50`. |
| Preview build only | Works only in a build made with the `preview` cargo feature. |
| Partly | Some of it is there; the cell says which part. |
| Not yet | Not there. This is not a promise that it will come. |
| Not planned | A project document rules it out. No row has this status today. |
| Not checked | No record was found either way. |
| – | The question does not apply, for example a feature without a screen of its own. |

"Released" means the code is in the release. It does not mean that the feature was tested
with every camera model. The phone apps are attached to the release as an Android debug
build and an unsigned iOS build, and neither has a recorded test on a real phone
([Mobile apps](mobile.md)).

## Features

### Live view

| Feature | Windows today | New (Hearth) look | Android/iOS | GPUI |
|---------|---------------|-------------------|-------------|------|
| Live grid ([ADR-0005](adr/0005-decode-render-path.md)) | Released | Released | Partly: a grid that fits the screen, no layout choice or pages | Not yet |
| Single camera, full screen | Released | Released | Released | Not yet |
| Reconnect and tile states ([ADR-0021](adr/0021-tile-failure-reasons-and-give-up.md), [ADR-0035](adr/0035-auto-retry.md)) | Released | Released | Partly: retries by itself; a retry button on the camera screen, none on grid tiles | Not yet |
| Quality and decoding choice ([ADR-0030](adr/0030-gpu-detection.md)) | Released; Auto, Smooth and HD on EZVIZ and Imou cameras only | Partly: the decoding control | Partly: a decoder choice on Android, read-only on iOS; no quality choice | Not yet |
| Sharper zoom ([ADR-0053](adr/0053-zoom-sharpening.md)) | Released | – | Partly: Android 13 and later, not on iOS | Not yet |
| Listen to a camera ([ADR-0015](adr/0015-audio-playback.md)) | Released | Partly: the full-screen tool bar | Not yet | Not yet |
| Push-to-talk ([ADR-0017](adr/0017-push-to-talk-onvif-backchannel.md), [ADR-0054](adr/0054-full-duplex-talk.md)) | Partly: LAN cameras with an ONVIF backchannel, no talk through a cloud | Partly: the full-screen tool bar | Not yet | Not yet |
| Pinned actions on a tile ([ADR-0052](adr/0052-pinned-bar-actions.md)) | Released | Partly: the bar on a tile | Not yet | Not yet |

### Cameras and accounts

| Feature | Windows today | New (Hearth) look | Android/iOS | GPUI |
|---------|---------------|-------------------|-------------|------|
| Find, add, edit and remove LAN cameras | Released | Released | Partly: find, add, rename and remove; the address and sign-in cannot be edited | Not yet |
| EZVIZ cloud ([ADR-0018](adr/0018-manifest-driven-bridges.md)) | Released | Not checked | Partly: camera list and alarms, no cloud video | Not yet |
| Imou, Dahua and Lechange cloud | Released | Not checked | Partly: camera list and alarms; video over the LAN only | Not yet |
| Verification code of an encrypted camera | Released | Not checked | Partly: the tile says that a code is needed, but no screen accepts it | Not yet |
| Import from EZVIZ Studio | Released | Not checked | – | Not yet |
| Areas ([ADR-0060](adr/0060-camera-areas.md)) | Released | Not checked | Not yet | Not yet |
| Groups and camera list card ([ADR-0058](adr/0058-rail-bridges-and-card-list.md)) | Released | Released | Not yet: only a filter by source | Not yet |
| Device sheet | Released | Not checked | Not yet | Not yet |

### PTZ and camera controls

| Feature | Windows today | New (Hearth) look | Android/iOS | GPUI |
|---------|---------------|-------------------|-------------|------|
| Pan, tilt and zoom | Released; tap-to-point only on EZVIZ cloud cameras, LAN cameras matched to one, and LAN cameras that report it themselves | Not checked | Partly: move and zoom, no tap-to-point | Not yet |
| Presets with pictures and names ([ADR-0056](adr/0056-preset-thumbnails-and-names.md)) | Released | Not checked | Not yet | Not yet |
| Preset schedule ([ADR-0029](adr/0029-preset-schedules.md)) | Released | Partly: restyled in code, but ADR-0040 leaves it out | Not yet | Not yet |
| Panorama scan ([ADR-0046](adr/0046-ptz-panorama-scan.md)) | Released | Not checked | Not yet | Not yet |
| Measure the turning range ([ADR-0074](adr/0074-pan-range-by-turning-to-the-ends.md)) | Released | Not checked | Not yet | Not yet |
| Quick controls (light, siren and similar) | Released | Not checked | Not yet | Not yet |
| Settings kept in the camera (detection, night vision) | Released | Not checked | Not yet | Not yet |
| Detection area ([ADR-0027](adr/0027-detection-area.md)) | Released; read-only on LAN cameras | Not checked | Not yet | Not yet |

### Recording and playback

| Feature | Windows today | New (Hearth) look | Android/iOS | GPUI |
|---------|---------------|-------------------|-------------|------|
| Snapshot | Released; "Snapshot all cameras" is in the tray menu | Partly: the button on a tile and in full screen | Partly: LAN cameras only, one at a time | Not yet |
| Recording to disk ([ADR-0013](adr/0013-local-recording-fmp4-remux.md)) | Released | Partly: the REC mark on a tile | Not yet | Not yet |
| Playback ([ADR-0036](adr/0036-playback-controls.md), [ADR-0037](adr/0037-cloud-events.md), [ADR-0049](adr/0049-playback-sd-card-capability.md)) | Partly: EZVIZ cloud recordings play, Imou recordings are listed but do not open, LAN cameras have none | Released | Not yet | Not yet |
| Clip export | Released, for EZVIZ cameras and for LAN cameras that play back from their SD card or are matched to an EZVIZ camera; not when the SD card is known to be missing, and not on Imou | Not checked | Not yet | Not yet |

### Alerts and detection

| Feature | Windows today | New (Hearth) look | Android/iOS | GPUI |
|---------|---------------|-------------------|-------------|------|
| Alert list and pictures ([ADR-0016](adr/0016-events-capability-and-trait.md), [ADR-0019](adr/0019-typed-alarm-kinds.md)) | Released | Released | Partly: only while the app is open | Not yet |
| Alert filters, mark all read | Released | Not checked | Released; filters by kind only | Not yet |
| Windows notifications, Do Not Disturb, summary after sleep ([ADR-0076](adr/0076-summary-after-sleep.md)) | Released | Partly: the controls in Settings | Not yet | Not yet |
| Summary of missed alerts at startup | Released | Not checked | Not yet | Not yet |
| Detection on this PC: people, vehicles, motion ([ADR-0025](adr/0025-local-object-detection.md)) | Released | Partly: the controls in Settings, not the boxes on the picture | Not yet | Not yet |
| Tracking story across cameras ([ADR-0064](adr/0064-spatial-map-and-blind-spot-tracking.md)) | Released | Not checked | Not yet | Not yet |
| Story: match by appearance | Partly: works, but has no switch in Settings. On `main` a first install turns it on; otherwise only a line in the config file does. Needs the tracking story on | – | Not yet | Not yet |
| Story: alerts | Not yet: the config field exists, nothing reads it | – | Not yet | Not yet |
| Learned paths, kept after a restart ([ADR-0078](adr/0078-2d-map-automatic-calibration.md)) | On main (not released) | – | Not yet | Not yet |
| Speech alert, captions, lowering other sound ([ADR-0079](adr/0079-audio-intelligence-talk-detection-captions-ducking.md)) | Preview only: experimental speech alert on an already-open stream; captions and ducking not yet | – | Not yet | Not yet |

### Map

| Feature | Windows today | New (Hearth) look | Android/iOS | GPUI |
|---------|---------------|-------------------|-------------|------|
| Map as released: area sketch and built map ([ADR-0069](adr/0069-every-camera-on-the-site-map.md), [ADR-0071](adr/0071-wall-and-corner-placement.md)) | Released; replaced on `main` by the next row | Not checked | Not yet | Not yet |
| 2D map on one canvas ([ADR-0070](adr/0070-one-map-screen.md), [ADR-0078](adr/0078-2d-map-automatic-calibration.md)) | On main (not released), in every build | Not checked | Not yet | Not yet |
| Automatic look-around of PTZ cameras while the Map is open ([ADR-0078](adr/0078-2d-map-automatic-calibration.md); can be switched off, [ADR-0088](adr/0088-map-auto-scan-setting.md)) | On main (not released); not tested on a real camera | Not checked | Not yet | Not yet |
| 3D build of the map ([ADR-0067](adr/0067-map-placement-cues-and-weighted-solve.md), [ADR-0073](adr/0073-3d-site-map.md)) | Released; dropped from the next release, see below | Not checked | Not yet | Not yet |
| Walls found automatically for the 2D map | Stopped (2026-12-24), not planned | – | Not planned | Not planned |
| Set a known distance between two cameras | Released | Not checked | Not yet | Not yet |
| Confirm or change a camera's position and direction ([ADR-0078](adr/0078-2d-map-automatic-calibration.md)) | On main (not released) | Not checked | Not yet | Not yet |
| Confirm or change a camera's field of view and reach; no way back to the automatic value ([ADR-0078](adr/0078-2d-map-automatic-calibration.md)) | On main (not released) | Not checked | Not yet | Not yet |
| Prediction on the 2D map: where a person may go next ([ADR-0078](adr/0078-2d-map-automatic-calibration.md)) | On main (not released); not tested on a real camera | Not checked | Not yet | Not yet |

**The 3D build is dropped from the next release** (owner, 2026-12-24). In `v0.5.50` any user can start it from the
Map, if the PC passes the hardware check and is not on battery, a 2D map is already built and
the map file can be written. On `main` a normal build drops the start command
([`preview.rs`](../src/camdeck-app/src/state/preview.rs)); only a `preview` build accepts it.
The screens that started and showed the 3D map are also gone from `main`, so even a `preview`
build has no button for it today. Users lose the 3D map when they update; the 2D map stays. The
release notes say so.

### Account and sync

| Feature | Windows today | New (Hearth) look | Android/iOS | GPUI |
|---------|---------------|-------------------|-------------|------|
| Peeper account with Google sign-in, devices, approval, recovery ([ADR-0051](adr/0051-account-and-e2e-sync.md), [ADR-0061](adr/0061-sign-in-sync-flow.md), [ADR-0077](adr/0077-easy-mode-server-escrowed-recovery-code.md)) | Released | Not checked | Not yet | Not yet |
| Easy or Strict sync mode, device list, sign-out, **Forget sync data on this device** | Released | Not checked | Not yet | Not yet |
| Sync of cameras and preferences ([ADR-0063](adr/0063-record-sync.md)) | Released | Not checked | Not yet | Not yet |
| Sync of camera passwords, verification codes and cloud sign-ins ([ADR-0083](adr/0083-sync-cloud-bridge-sign-ins.md)) | On main (not released) | Not checked | Not yet | Not yet |
| List of cloud accounts and cameras with their sync status ([ADR-0084](adr/0084-reconcile-sync-state-per-account-and-camera.md)) | On main (not released) | Not checked | Not yet | Not yet |
| Peeper account sign-in with an e-mail code | Not yet | – | Not yet | Not yet |
| Family share ([ADR-0066](adr/0066-family-share-and-credential-sync.md)) | Not yet | – | Not yet | Not yet |

### App

| Feature | Windows today | New (Hearth) look | Android/iOS | GPUI |
|---------|---------------|-------------------|-------------|------|
| Settings, with search | Released | Released | Partly: fewer settings, no search | Not yet |
| Settings pages for areas, gamepad and shortcuts | Released | Not checked | Not yet | Not yet |
| Light and dark theme, accent, language ([ADR-0014](adr/0014-i18n-typed-catalogue.md), [ADR-0031](adr/0031-accent-colour.md)) | Released | Released | Partly: a theme choice on iOS only, fixed accent, the phone's language | Not yet |
| Eco mode ([ADR-0034](adr/0034-eco-mode.md)) | Released | Released | Not yet | Not yet |
| Tray icon, close to tray, start minimised | Released | – | – | Not yet |
| Start with Windows | Released | Released | – | Not yet |
| Reduce motion; choice of recording and clip folders | Released | Not checked | Not checked | Not yet |
| Keyboard shortcuts | Released | Not checked | – | Not yet |
| Gamepad ([ADR-0022](adr/0022-gamepad-input.md)) | Released | Released | – | Not yet |
| AI agents over MCP ([ADR-0038](adr/0038-mcp.md), [ADR-0047](adr/0047-mcp-http-transport.md), [ADR-0062](adr/0062-mcp-confirmation-modes.md)) | Released | Partly: the approval prompt, on main (not released) | Not yet | Not yet |
| About and automatic updates ([ADR-0039](adr/0039-auto-update.md), [ADR-0057](adr/0057-pinned-release-signature.md)) | Released | Released | Partly: version and licences, no update check | Not yet |
| Web interface ([ADR-0045](adr/0045-web-ui.md)) | Not yet | – | – | Not yet |

## Can you turn it off?

This table describes `main`. "Stops the work" means that Peeper no longer does the thing;
"only silences" means that the work goes on and you no longer see or hear the result.

| Feature | Switch | Default | What off does |
|---------|--------|---------|---------------|
| Detection on this PC | Settings, and a mode per camera | Off | Stops the work and frees the model. |
| Tracking story | Settings | On for a first install; an update keeps your setting | Stops the work and clears what it held in memory. |
| Learned paths (on `main` only) | The tracking story switch | Same as the tracking story | Stops the work and deletes the saved file. |
| Map: auto-turn to scan (on `main` only) ([ADR-0088](adr/0088-map-auto-scan-setting.md)) | Settings | On | Stops the work: a scan the Map started ends and the camera goes back to its first saved position. Scan data is kept, and scans you start yourself still work. |
| Map: prediction (on `main` only) ([ADR-0078](adr/0078-2d-map-automatic-calibration.md)) | **Prediction** on the Map toolbar | On, but needs the tracking story on | Only silences: the predictions are hidden, and tracking and learning go on. |
| Story: match by appearance | Config file only; also needs the tracking story on | On for a first install; an update keeps your setting | Stops the work. |
| Cloud sync | Settings, only while you are signed out | On | Stops the work. Sign out first to turn it off. |
| Sync of passwords and cloud sign-ins (on `main` only) | Settings | On | Stops sending and receiving them. Copies already on the server stay, and the list of accounts still syncs. |
| Each cloud (EZVIZ, Imou) | Settings | Set per cloud | Stops the work: its cameras, alarms and helper process end. |
| MCP: allow AI agents | Settings | Off | Stops the work: the local port closes. |
| MCP: let agents control Peeper | Settings | Off | Refuses every tool that changes something. Reading tools still work. |
| Check for updates | Settings | On | Stops the automatic request. A manual check still works. |
| Download updates in the background | Settings | On | Stops the download only. Peeper still checks. |
| Notifications, Do Not Disturb | Settings | Notifications on, Do Not Disturb off | Only silences. Alarms still arrive and are kept in the alert list. |
| Preset schedule | Per camera and per entry | No entries; a new entry is on | Stops the work: no camera is moved. |
| Gamepad | Settings | On | Ignores every button and stick. Peeper still polls the device, whatever the separate setting **Work in the background** says. |
| Sharper zoom | Settings | Auto | Stops the work: the picture is scaled the plain way. |
| Start with Windows | Settings | Off | Stops the work: the entry in Windows is removed. |

**No switch.** Recording, playback, clip export, listening, push-to-talk, PTZ, presets, the
panorama scan you start yourself, the Map screen, areas, the import and the quick controls have
no setting that turns them off.

**The Map moves cameras by itself on `main`.** While the Map is open and the setting is on, it turns
each PTZ camera that is online, has a saved position and has no scan yet. Turn off **Auto-turn to
scan** in **Settings > Local detection** to prevent this. **Stop** ends the scan that runs, and Peeper
does not start one for that camera by itself again. Eco mode holds the scans back while it is on.
Even with the setting off, a camera that a crash left turned away is sent back once when you open
the Map, but not while Eco mode is on. With the setting off, the end of Eco mode alone does not send
it back; opening the Map again does.

**Eco mode is not an off switch for one feature.** It reduces work in several places: it slows
detection, holds back the automatic look-around and stops the background update download.
