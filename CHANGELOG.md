# Changelog

All notable changes to Peeper will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Audio (preview builds only, Experimental): **Speech alerts** now analyse the compressed audio of an already-open camera stream when that camera's switch is on. The analyzer works while the tile is muted, sends local **Speech detected** alerts, and shows its state in Settings and on the tile. It saves no audio. TV or radio can cause false alerts, and detection quality has not been measured.
- Map: the camera card shows heading, field of view and reach with how sure each is. You can change the heading on the map (the camera does not move) and undo it. In Vietnamese the middle level now reads "Vừa" instead of "Tạm được".
- Sync: Settings > Peeper account lists each cloud account and camera with its sync status and the reason, such as which account to sign in to on this device, with a Sign in button. A cloud camera that cannot open for that reason says "Sign in to <account> to open this camera" instead of "Camera offline", and the log warns when three sync rounds in a row send nothing while an account is not synced.
- Sync: your EZVIZ and Imou cloud accounts and the account each cloud camera belongs to now sync, so every device lists every account by name. Passwords and tokens are never part of this record.
- Sync: a failed sign-in or sync now ends with a short code, such as "(code: browser_launch)", and each sign-in step writes a line to the log. The guides list the codes under "If sign-in fails". The log never holds web addresses, codes, tokens, e-mail addresses or account ids.
- Sync: camera passwords now sync between your devices (switch **Sync camera passwords and cloud sign-ins** in Settings > Accounts & bridges; on by default). On an Easy account the sync operator could read them; Strict keeps them end-to-end encrypted.
- Sync: EZVIZ and Imou cloud sign-ins now sync too. A new device signs in to them once by itself; when the vendor asks for a code, the Bridges dialog opens.
- Sync: Imou accounts signed in before this release now sync their sign-in by themselves; for an older EZVIZ account the app asks you to sign in once so your other devices can open its cameras.
- Sync: the verification code you typed for an encrypted EZVIZ camera now syncs with camera passwords, so your other devices open it without asking again. Vendor tokens and one-time codes never leave the device.
- Map: learned paths now survive a restart, saved as counts only in `sitemap/learned.json` while story tracking is on, and **Forget learned paths** on the Map toolbar deletes them.
- Map: while the Map is open, a PTZ camera that is online, has a saved position and has no scan yet now turns once to look around, one camera at a time. The Map names the camera that turns, **Stop** ends the scan and the camera returns to its first saved position. After **Stop**, no camera turns by itself until you leave the Map and open it again. For a camera reached through its maker's cloud, the Map says that the maker's app may send motion alerts.
- Map: the card of a camera that is not on the map yet now has **Take more photos** and **Place by hand**, which puts the camera where you click or where you move it with the arrow keys and Enter.
- Map: a PTZ camera with a measured turning range shows an amber wedge of it under its cone, with a "Turning range" row in its card, and a scan or re-scan now keeps the saved map on screen (view only) beside the progress card.
- Map: **Auto-turn to scan** in Settings > Local detection (on by default) decides whether the Map may start a scan with a PTZ camera by itself. Turning it off stops a scan the Map started and sends the camera back to its first saved position; scans you start yourself go on, and data already collected is kept.

### Changed
- MCP: newly selected HTTP ports now use 40000-49151. If Windows reserved a saved port and no
  program is listening, the connection panel explains the problem and offers another port.
- The toolbar, the rail and the camera list now share one colour, with one thin line along the edge of the video area.
- The 2D map now ships in every build. While story tracking is on, it keeps counts of how people walk between cameras on this PC, also if you turned tracking on before this update.
- Map: the 2D map screen has a new header ("2D map", "Relative coordinates") with **Re-scan**, a strip of area chips ("Yard · 2 cameras") over a built map, and new cards for the empty map, a running scan (count, progress bar, **Stop scan**) and a scan that stopped before any map was made (**Retry**). Screen readers hear the progress and the failure at once.
- Map: the built 2D map sits in a rounded frame with the Zoom in, Zoom out and Fit buttons stacked at its top right, a legend of what is drawn, and the scale at the bottom right ("5 m · ±20%"). Each camera is a chip with its name and, when its position is not sure, a Fair or Low pill; screen readers hear that confidence in the camera's name. A view cone stops at the edge of the map, its far part is dashed when the scale or the camera's height is rough, and blind spots you drew carry a "Drawn blind spot" pill. The Flat/3D switch is gone.
- Map: the side of the built 2D map is now a column of cards: a summary ("5/7 cameras placed", how many need a look, and how many places are Good, Fair or Low), the open camera (where it stands and whether it is inside, each with how sure, why, and **Confirm** or **Change**), a tray of cameras not on the map yet with the reason for each, and a "Low confidence" card when the whole map is a rough guess. The height, heading and scale fields, the **Build again** button and the paused 3D build section are gone.
- Map: the 2D map header is a 44 px row with a 16 px title, 32 px buttons and a thin line below it, and an empty, scanning or failed map shows the title only. The side panel has its own background and edge, and its cards have no outline. An empty map shows a map icon above its text, centred a little above the middle. A running scan shows the count and the percent above a thin bar and a **Stop scan** button with a stop icon.
- Map: on the built 2D map, **Change** in the camera card or the "Auto: outdoor" pill under the selected camera opens a small question at the camera ("Is the Kitchen cam indoors or outdoors?") with Indoors and Outdoors, **Skip, keep as is** and **Confirm**. Esc closes it and puts the focus back. After Confirm, a note ("Kitchen cam set to indoor. Source changed to Owner.") stays at least 10 seconds, waits while you point at it or focus it, and **Undo** or Ctrl+Z puts the old answer back. Screen readers also get the map as a list of its cameras, in the order Tab reaches them.
- Sync: the Peeper account page says how many cameras on this PC wait for their password ("3 cameras on this PC wait for their password."), since Peeper does not sync camera passwords, and "2 records could not be opened on this PC." with a hint (sign in again, approve this PC from the first PC, or update Peeper) when some records do not open. Items too long to sync get their own notice. The sync setup guide gained "Cameras do not play on a second PC": passwords stay on each PC, camera addresses are LAN addresses, and how to check from the second PC.
- Map: a camera whose place on the map clearly lies inside the house is no longer called outdoor just because its pictures show sky (a window can); the sky only makes it less sure. A camera you move on the map is read again where it now stands instead of keeping the inside or outside guess from its old place until the next build.
- Map: the built 2D map is easier to read. The box round the map and the grey area under the view cones are gone, camera and area names no longer cover each other or run off the edge, areas have a faint dotted outline, a camera inside is a green square, the selected camera has a ring, and only blind spots you named (or picked) carry a pill.
- Map: on the 2D map, the open camera's card has one row each for position, heading, field of view and reach, with how sure each is. **Confirm** also keeps a camera's heading as yours. The legend lists only what the map shows now, the scale bar has its length and error above it, area chips are outlined with a muted camera count, and the sidebar's map row says how many cameras are placed ("5/7 cameras placed").
- Map: the 2D map uses the field of view a panorama scan measured, and shows a camera's heading as unknown until its return after a scan is confirmed.
- Map: after a scan, Peeper now compares a live picture with the panorama to confirm the camera is back at its home position, instead of trusting the camera's reply; the scan dialog says when it could not be checked.
- Map: while the Map is open, Peeper now keeps showing where a PTZ camera looks when that camera does not report its position. To do so it briefly opens the camera's stream about once a minute; it never moves the camera for this, and it pauses in Eco mode.
- Map: on the 2D map, your own answers are marked "Owner" instead of "By you", a card says why indoors or outdoors matters and what your answer changed, the question opens where it covers no camera or area name when there is room, and the Undo note has two lines.
- Map: the 2D map now fills its frame and no longer shifts when a camera turns, and the empty Map shows its frame, a legend and what a scan reads.

### Removed
- Map: the 3D map is dropped. You can no longer build or open a 3D map from the Map screen; the 2D map stays and builds by itself.

### Fixed
- Security CI: refreshed `fuzz/Cargo.lock` after the version bumps, and `scripts/check.ps1` now stops when it is stale.
- Installer check: the list of checked files now shows full names when the build folder is given by its short Windows name.
- Map: Esc closes the Map again when a scan or a map build starts while the "Forget learned paths" question is open or while you are placing a camera by hand.
- Map: the empty Map now says that cameras that can turn may turn by themselves while it is open, the area chips are hidden while a failed re-scan shows its banner, and a scan that failed with no result says so.
- Map: on the 2D map, your answer to "Is this camera indoors or outdoors?" is now kept. It shows as yours right away, is still there after a restart or a new map build, can be undone, and does not change what the map says about your other cameras.
- EZVIZ cloud live view: G.711 sound sent over RTP is no longer dropped, and the log says once per stream which audio the camera sends and why it cannot be played, such as "audio dropped: unknown codec 0x7260".
- Sync: "Delete synced data" keeps a camera verification code you typed after one was pulled, and removes a pulled sign-in that failed to save and could not be undone.
- Sync: a cloud sign-in or camera verification code that fails to save no longer leaves a mix of old and new fields, and "Delete synced data" no longer removes a code typed on this device.
- Docs: the user guide no longer says camera passwords never sync, and it says that EZVIZ may ask a new device for one code and that LAN cameras on another network need Tailscale or a VPN.
- Sync: a cloud sign-in pulled from another device is stored whole or not at all, so a failed save can no longer send an incomplete sign-in back to your other devices.
- Sync: a cloud account pulled from another device now signs in even when the app was closed before it could, and every account does, not only the first four per bridge. A sign-in that failed because the network or the bridge was not ready is tried again later (up to three times); "enter the code" shows only when the vendor asked for one. "Delete synced data" now also removes camera verification codes pulled from other devices.
- Imou now refuses to talk to a host that is not an Imou server.
- Sync: cloud accounts synced from another device now sign in automatically, also on devices already updated to 0.5.55, so their cloud cameras open.
- Sync: a cloud account you add on this PC now syncs in the next round even before Peeper restarts, and signing in to it or out of it starts a round soon. When Peeper cannot keep a cloud sign-in for sync, it tries once more and then shows a warning.
- Windows: Peeper starts on a clean Windows 10 or 11 without the Visual C++ Redistributable; it no longer stops with "VCRUNTIME140.dll was not found". Peeper, its helpers and the bridges now carry their own C runtime.
- Sync: with more than 30 devices on an account, Peeper still tells you when a new device joins. Before, it forgot which devices you had seen. Signing out with "forget data" can no longer be undone by a device list saved just before it.

## [0.5.51] - 2026-12-14

### Changed
- Wording: the bell list and the on/off switch are now **Alerts** (VI "Cảnh báo"), a camera alarm is **Alarm** ("Báo động"), and **Notifications** ("Thông báo") means Windows notifications only, including the tray switch, in the desktop and mobile apps.
- Map: in the camera editor, the **Known distance to** picker now says "Choose a camera" until you pick one, and after you enter a distance a short "Saved: 12 m" line confirms it once the map holds that distance. A distance beyond 100 m is refused with "Not saved: the map holds cameras within 100 m of its centre." Stories and the distance picker skip cameras that wait in the tray.
- The Peeper sign-in form now asks you to choose Easy or Strict for a new account. Neither is pre-selected, each shows its cost in one line, and **Sign in with Google** stays disabled until you pick one. An existing account keeps the mode it has, and the form says so. If no choice was recorded, a new account is set up as Strict. The Strict hint now reads "Data you sync from now on can be read only by your devices." (VI "Dữ liệu bạn đồng bộ từ nay chỉ các máy của bạn đọc được.") Strict also says what it costs: a new device needs approval from a device you already use, or your recovery code; the signed-in mode row shows the same line. Screen readers hear each option's cost and, while nothing is picked, why the Google button is disabled.
- Popups and dialogs share one look: a raised surface with a thin outline (now `border` instead of `border_strong`), a footer strip, semibold titles and Tab moving from header actions to Close to the body. The AI agent approval prompt is now a regular popup with Deny first and focused, and it ignores Allow clicks for 0.4 s after a new request appears.
- Map: the Map screen is now one canvas. The area sketch is gone; the map builds by itself as soon as a camera is live, never asks you a question and never moves a camera. You can zoom, pan, read a scale bar, and labels keep a halo so they stay readable. Areas are still created in Settings.
- Map: each camera shows a **Good**, **Fair** or **Low** badge with the reason. Only your own edit shows Good; the map's own guess stops at Fair, with a scale of about 30%. One tap on **Confirm** or **Change** settles it, and your edit survives a rebuild. The old "Rough" level is now "Low" (VI "Thấp").
- Map: cameras the map cannot place yet wait in a tray with the reason, not on the canvas or in 3D. Each camera has a plain Inside, Outside or Unsure label; Unsure is neutral. Like the badge, the map's own inside/outside guess shows at most Fair; only your own edit shows Good.

### Added
- The Easy or Strict choice and the time you made it (UTC) are saved in `config.toml` (`[sync] first_mode`) on this PC and sent nowhere. Older settings files load as "no choice recorded".
- `PRIVACY.md` gained a draft "Who is responsible, and the legal basis" section (Vietnam Law 91/2025/QH15 and Decree 356/2025/ND-CP, GDPR): the operator, hosting in Tokyo, Japan, consent through the Easy or Strict choice, and the private privacy contact. The retention period is still a placeholder.
- Developers: `map_eval --gates` judges every 2D map accuracy gate of ADR-0078 on 120 held-out synthetic seeds, with a footprint-containment fixture and a rendered window-sky image fixture; a new CI workflow runs it on map code changes and nightly. No change to the app.

## [0.5.50] - 2026-12-13

### Added
- Sign-in on a new PC is now one step: sign in with your account and the PC joins your sync. Accounts in **Easy** mode keep a copy of the recovery code on the sync server, and the server can read it, so the new PC does not need a code or an approval from another device.
- **Settings > Sync** has an **Easy / Strict** switch. New accounts start in Easy. Existing accounts stay in Strict until you switch. Camera passwords sync only in Strict, where the server never holds a copy of the recovery code.
- When a new device signs in to your account, Peeper shows it in a row in **Settings > Sync**, including devices added while this PC was off.
- Map: you can now build the first 3D map from the Map screen. It first checks that this PC is up to it (4 processors, 8 GB memory, 3 GB free disk, not on battery), then builds in the background with progress for each step, a Cancel button and results in plain words. Your 2D map is never overwritten.
- The 3D map now works out by itself whether each camera is inside or outside, from where you drew it, where it stands and what it sees, and asks only when it cannot tell. Your own answer always wins.
- The 3D site map now finds walls and buildings, and how tall they are, from what the cameras see: where the ground view is cut off and where tops of walls show. Walls you corrected or cameras you placed on a wall keep their link after the map is rebuilt.

### Changed
- A Strict account, or an Easy account whose server copy is missing, still signs in on a new PC with approval from a device you already use or with the recovery code.

### Fixed
- After a PC sleep, a camera that reconnects late, even hours after waking, now gives one summary instead of one notification per missed event.
- The sleep and startup summaries read "500+ events" when more events arrived than the notification panel keeps, instead of a number that may not be exact.

## [0.5.49] - 2026-12-12

### Fixed
- Installing Peeper on a PC where you are not an administrator stopped with "The installer has insufficient privileges to access this directory: C:\Program Files\Peeper". A new install now goes to your own programs folder (`%LOCALAPPDATA%\Programs\Peeper`), which needs no administrator rights. An existing install keeps its folder on update, and you can still pick another folder in the installer.

## [0.5.48] - 2026-12-12

### Added
- Groundwork for the 3D site map's first build (not shown in the app yet). The build runs in the background helper with its own limits: at most 2 GB of memory, 4 processor cores, low priority and one hour. It saves its progress step by step, and your 2D map is only replaced when a build has finished completely; a failed or stopped build leaves it as it was. A PC with fewer than 4 cores, less than 8 GB of memory or less than 3 GB of free disk space is told why it cannot build the 3D map, a laptop on battery waits for mains power, and the 2D map always stays available.
- A **3D** view on the **Map**, next to the flat one. Buildings and walls stand up to the height Peeper is sure of, with a dashed outline where they could be taller. Each camera sits at its height with the ground it sees, and ground no camera sees is striped. When Peeper is unsure whether a camera is inside or outside, it asks one question you can skip or change later. Older maps without walls or heights stay flat.

### Changed
- On the **Map** area sketch, a camera can now sit outside its area, for example one mounted on the outside of the house wall. Before, every drag and arrow key kept a camera inside its area frame. Now you can drag it past the frame or press the arrow keys past the wall, and it keeps its area. Drop it near the wall and it snaps onto the wall. A thin dashed line shows which area an outdoor camera belongs to, and its tooltip and screen reader name say "outside" or "on the wall of" that area. Dropping a camera outside every area no longer takes it out of its area; use **Manage areas** for that.

### Fixed
- After the PC woke from sleep, Peeper showed one notification for every event from the sleep. Now those events give one summary such as "3 events while the PC was asleep", with the same settings as the startup summary: **At startup** set to **Nothing**, Do Not Disturb or notifications switched off show nothing. Every event is still in the notification panel, and new events after waking notify as before.

## [0.5.47] - 2026-12-11

### Fixed
- **Measure turning range** on the **Map** did nothing: the camera did not turn and nothing was shown. The Map hides the camera tiles, so after a few seconds a camera's picture was asleep, and a camera that cannot report its position then had nothing to measure by. Peeper now keeps that camera's picture awake while it measures, waits up to 20 seconds for it, and, when it still cannot measure, says so in red in the side panel and that the camera did not move. The measurement also writes what it does to the log.

## [0.5.46] - 2026-12-10

### Added
- The **Map** now shows which way each camera is looking: a short arrow from each camera, with the compass point and degrees in its tooltip and for screen readers. A guessed direction is dashed and says "guessed". When a camera that can pan turns, the arrow follows without building the map again, and after a move Peeper cannot follow the camera shows a "?" and "moved, direction unknown". Peeper never moves a camera to find out.
- **Measure turning range** for cameras that can pan, in the **Map** side panel. After you confirm, the camera turns left until it stops, then right until it stops, and comes back. Peeper keeps how far it turns on the map, so its arrow turns by the right amount. **Cancel** or any other move of that camera stops it.

### Fixed
- A camera's heading that you give on the Map (by answering the heading question, or in the edit panel and then **Build again**) now also moves the camera to where it really is, not only turns it. Before, a camera that walkers reach through ground no camera sees, such as one on a wall or in a corner around a bend, turned the right way but stayed many metres off. In tests it now lands about 2 to 3 m from its real place instead of about 15 m.

## [0.5.45] - 2026-12-10

### Added
- **Scan panorama** for cameras that can pan: open **Presets** on the tile and choose **Scan panorama…**. The camera visits the saved positions you tick, or turns step by step, takes a picture at each stop, goes back to where it started, and the pictures are joined into one wide picture. The first scan after you open Peeper asks you to allow it, and says what Peeper cannot stop (the camera maker's phone alerts and SD-card recording). A banner on the tile shows the progress and a **Stop scan** button, and moving the camera yourself stops the scan. A scan has fixed limits on moves and time, and people and vehicles are covered before any picture is saved on this computer. While a camera is scanned its alarms make no toast or sound and are marked **During scan**. Viewing the panorama comes in a later version.
- **Sweep PTZ cameras first** on the Map screen: an option under Build map that scans each camera that can pan before the map is built, with the same approval and limits as a scan. The side panel then shows how far each camera can pan, with a rough, fair or good label. If a scan cannot run or gives no usable range, the map is built from still pictures and says why.

## [0.5.44] - 2026-12-10

### Changed
- The area map and the site map are now one screen called **Map** ("Bản đồ" in Vietnamese). Before you build a map it shows your area sketch and a **Build map from cameras** button. Nothing leaves your computer and no camera moves. After a build it shows the real layout with your areas drawn on it as named zones. You can rename an area there by selecting its zone, add one, or move a camera to another area, and a zone follows its cameras when you move them. To delete an area, use **Settings > Areas**. Peeper also suggests areas for cameras that sit close together and are not in any area yet. You accept or ignore each suggestion, and your existing areas are never changed on their own.
- **Settings > Areas** keeps the list of areas. Its **Open 2D map** button is now **Open map**.

## [0.5.43] - 2026-12-10

### Changed
- **Build map** now skips cameras that Peeper already knows are offline. It does not ask them for a picture, so the build is not held up. A skipped camera that already has a place on the map keeps it, with your edits.
- The result line of **Build map** says how many cameras were offline and skipped, for example "Placed 2 of 5 cameras. 1 was offline and was skipped." If every camera is offline, the build stops and the map file is left as it is.

### Fixed
- Opening the map while a recording is playing now stops the clip you were saving, the same as closing playback does.
- Removing a camera stops a clip you were saving from it, and forgets its failed PTZ move and a preset delete you could still undo.
- Saving a camera you already have keeps it where it was in the list, and clears its old presets and stream choice, as editing it does.
- A failed clip save shows its message once, not once per failure.
- Taking the camera out of the full-screen tile now leaves full screen instead of showing an empty tile.

## [0.5.42] - 2026-12-10

### Changed
- Developer checks: `scripts\check.ps1` now runs a file-size ratchet. No `.rs` file may pass 800 lines, and the files already over that may not grow (`scripts\check-file-size.ps1`, baseline in `scripts\file-size-baseline.txt`).
- Code: the app state reducer (`state.rs`, about 10,400 lines with its tests) is now a `state/` module with one file per feature. The app behaves the same.

## [0.5.41] - 2026-12-10

### Changed
- When something fails, Peeper says what went wrong in plain words and gives one thing to try. The original error text is still there behind **Details**.
- Vietnamese uses one word for each idea everywhere, for example "Vị trí đặt sẵn", "Đám mây", "xóa" and "Bấm", in sentence case. A full grid reads "Đang xem 4/4".
- Sync tells apart "not available right now" and "signed out", so you know whether to wait or sign in again.
- Numbers and dates follow your language: Vietnamese uses a decimal comma, English uses its own date order, and times show in your local time. Labels are no longer forced into capitals.
- The **LAN**, **Cloud** and **REC** labels are translated with the rest of the app.
- **Add camera** opens with a clearer intro. Plain words come first, with RTSP and ONVIF as the detail in brackets.
- Screen readers are told which language the window is in.
- Text boxes have a visible edge and a focus ring, and choice rows (such as the theme picker) have a name and work with the arrow keys, Home and End.

### Fixed
- Switches that are on, and accent-coloured text on a tinted background, are now readable with every accent colour in light and dark themes.
- Red danger and error text always comes with an icon, so it does not rely on colour alone.

## [0.5.40] - 2026-12-10

### Fixed
- **Build map** puts every camera on the site map again, not just one. A camera you have not opened now gives its picture straight from the camera. A camera with only a night picture, no picture, or too little ground in view keeps its last place and your changes, or waits in a row for you to drag it. The map then says how it went, for example "Placed 2 of 6 cameras. 3 had night pictures, 1 gave no picture." When cameras had night pictures, **Try again in daylight** builds the map again at 10:00, and you can cancel it.

## [0.5.39] - 2026-12-10

### Added
- **Build map** asks which way a camera looks when it could only guess, starting with the camera it is least sure about, one question at a time. Turn the arrow on the map with the mouse, or with the arrow keys (5° a press, 15° with Shift), and press **Looks right**, or **Skip**. Your answer also straightens the cameras placed through that camera, and it is kept on every later Build map until you change it or the camera is moved.
- The camera panel has a heading box in degrees (0–359) with the compass direction beside it (N, NE, E, ...).

## [0.5.38] - 2026-12-09

### Changed
- **Build map** places cameras more carefully. With appearance matching on, it tells people apart by the colours of their clothes, so a crowd no longer confuses which person is which. It drops hand-offs that cannot be one person (someone who suddenly walked much faster, or arrived before they left), and keeps only the hand-offs that agree on where the next camera stands. Each link between cameras now counts by how far it is trusted, and links that disagree with the rest are ignored. Which way a camera faces across a stretch no camera sees is still a guess, so set the heading yourself if a camera looks turned.

## [0.5.37] - 2026-12-09

### Added
- **A Site map tab** next to **Areas** on the map. **Build map** looks at each camera's picture and places the cameras on a flat ground plan with a 0.25 m grid. It shows camera cones, named blind spots and live stories. Sizes show as **Rough**, **Fair** or **Good** with a range such as "~18 m, ±3 m". It asks at most one question at a time (Yes, "It's ___ m" or Skip). You can drag a camera, or select it and use the arrow keys, set its height and heading, set a known distance to another camera, and name a blind spot. A camera that was moved shows greyed with "moved, waiting to re-locate". The map never moves a camera. Build map now looks for upright lines and standing people in the stills (with the shipped person detector) and links cameras that saw the same person at the same time. A camera it cannot link sits in a row 6 m apart and says so. Sizes stay rough.
- **Tracking story** is part of the normal build now, with a **Tracking story** switch in **Settings > Detection** (off by default). Tracks stay in memory only and are wiped after 10 minutes; turning the switch off clears everything at once.

## [0.5.36] - 2026-12-09

### Changed
- The mic button on a tile toggles: click once to talk and click again to stop, or hold it as before. Its label says which ("Talking. Click to stop"), and screen readers can now start talk too. A talk started with a click stops when the window loses focus, when it fails, or when another camera takes the mic (UX-78).
- The help line under the area map is shorter and says the map is a sketch of where your cameras are. The keyboard shortcuts moved to its hover text (UX-78).
- The detection area editor asks **Discard changes?** before closing with unsaved edits (also for the X button and Esc), and a failed read has a **Retry** button (UX-41).
- The EZVIZ Studio import now ends with a summary ("8 added, 2 skipped") and says why each skipped camera was left out, instead of dropping it silently. Skip is remembered, so the offer does not come back on every start. A Studio photo folder on drive C: is kept and shown with a warning.
- The clip dialog has a **Browse…** button next to **Folder**, and each field (Start, End, Folder) now has a visible label that screen readers read too. A clip folder on drive C: is allowed, with a warning under the field (UX-40, UX-06).
- Playback lists only the sources the camera has: a camera with an SD card only no longer shows a dead **Cloud** chip (UX-39).
- Recordings now go to their own folder, `<data folder>\recordings`, until you pick another, instead of sharing the snapshot folder. Existing choices are kept (UX-45). The toast after a snapshot, a saved alarm picture or a recording now has an **Open folder** button that shows the file in Explorer, like the clip toast already did.
- The playback timeline zooms: scroll the mouse wheel (or pinch) over it to zoom around the pointer, Shift+scroll to pan, or press `+`, `-` and `0` while it has focus; **Whole day** puts it back. The date in the header opens a month calendar, so a day is one click away; a dot marks days you opened here that had recordings (UX-38).
- A PTZ move or preset command that fails now shows a toast with the reason and a **Retry** button, and the tile's pad shows **Not responding. Retry** with a warning icon until a command works again. A held move shows one toast, not one per try. Retry after a failed move sends a stop, so the camera never turns again on its own (UX-04).
- Add camera: **Delete** and **Clear password** now ask first, inline, with **Cancel** focused so Enter is the safe answer (a cleared password cannot be restored). Mistakes in the form show under the field (name, address, ports) as you try to continue. After **Test**, the result has an icon and words, the Finish step shows the real result and not always "Connected", and the brand shows as EZVIZ, Imou/Dahua or Generic instead of its internal key. An empty scan lists what to check (UX-42, UX-43).
- Editing an imported camera has **Also use this password for the other cameras that need one**, so a shared verification code is typed once (UX-37).
- Deleting a position that a preset schedule still uses now asks first, in a card on the tile that lists the schedule times that go there, with **Cancel** focused so Enter is the safe answer. After any delete, a toast offers **Undo**: the camera only gets the delete once the toast goes, so Undo brings the position back exactly as it was, name, detection area and picture included (UX-05).
- Settings > Storage accepts a snapshot or recording folder on the system drive (usually C:) and shows a warning under the field, like the clip dialog and the Studio import, instead of refusing it (UX-06).
- The preset schedule dialog buttons now say **Save schedule** and **Discard changes** instead of **Done** and **Cancel** (UX-46).

## [0.5.35] - 2026-12-09

### Added
- **A Reduce motion switch** in **Settings > Appearance**. It turns off fades and spinners, and Settings search finds it. Peeper still calms motion while Windows animations are off.

## [0.5.34] - 2026-12-09

### Added
- **Search in Settings.** A search box above the tab list finds a setting in any tab. Type a few letters and a **Search results** list appears. Click a result, or press Enter for the first one, and Settings jumps to that tab. Matching is plain text, so Vietnamese needs the accents.
- **A Video and sound tab** in Settings. It holds **Eco mode**, **Decoding**, **Decoding GPU** and **Sharper zoom** under **Performance**, and **Mute live audio while talking (reduces echo)** under **Sound**.
- **AI assistants block with one-click setup** (Settings > Advanced). **Copy setup for Claude Desktop** and **Copy setup for VS Code** put a ready-made setup on the clipboard. The copy includes your token and is marked as a secret for Windows, and Peeper never shows the token on screen. The Claude Desktop setup needs Node.js (`npx`).
- **Turning on Let AI agents control Peeper now asks first.** The dialog lists what an AI app can then do, and **Cancel** has the focus. Turning it off does not ask.
- **A Restart button for the AI server.** When the local AI server fails, Settings shows an icon, the word **Error** and **Restart**. Restart starts the server on another port.
- **A Cloud sync switch** in **Settings > Accounts & bridges > Peeper account**. It reads as a plain on and off switch instead of the old "turn off" wording.
- **Save the recovery code to a file.** **Save to file** sits next to **Copy**. The file is plain text, so keep it somewhere private.
- **A reason and a next step under Needs your attention.** The card now says whether you need to save a new recovery code, approve this PC on another device, or check for approval, and offers the button for it.
- **Install a bridge** in an empty bridge list opens the bridge install guide.
- **View update** card in **About Peeper** opens the one update dialog.

### Changed
- **Settings tabs.** **Eco mode**, **Decoding**, **Decoding GPU** and **Sharper zoom** moved from **Advanced** to **Video and sound**, and **Mute live audio while talking** moved there too. **Data folder** moved to **Storage**. **Advanced** keeps **Log level** and now holds the AI assistants section. The **MCP** tab is gone.
- **Settings controls are clearer.** **Apply** is the main button and works only after you change something. An error shows an icon and the word **Error**, not colour alone. The system theme reads **System** everywhere. Page and group titles are real headings for screen readers.
- **Quiet hours are two named rows**, **Quiet hours start** and **Quiet hours end**, each with hour and minute fields. When system notifications are off, the options below them say "Turn on notifications above to change these."
- **A folder on drive C: is allowed.** Peeper used to refuse it. It now shows a warning that recordings can fill the system drive.
- **One update dialog.** The main button says what it does: **Install and restart**, then **Downloading...**, then **Restarting...**. **Skip this version** and **Later** are real buttons. Release notes show as a plain list. **About Peeper** has one link style and proper heading levels.
- **Gamepad.** Each slider has a name for screen readers. **Reset to default** asks before it resets. When you give a button an action another button had, a note says the two buttons traded places.
- **Bridges.** **Sign out** of a bridge account asks first. The sign-in form has a label on each field and **Cancel** and **Submit** at the bottom. Hints that appeared only on hover are now visible text.
- **Cloud sync approval.** The device approval card has one main button, **Approve**. **Deny** asks first. **Remove** says that a removed device makes a new recovery code. The recovery code can no longer be printed, and the storage-usage line is gone.
- **Notifications centre.** An empty list now says what to do: **Open settings** when no alarm has arrived, **Show all** when the filters hide everything. The camera filter reads **All cameras**, and each filter has a name for screen readers.
- **Destructive confirmations** are solid red buttons. The note about reserved keys has an icon.
- **Screen readers can read popup windows** (ADR-0065). Each popup now has its own accessibility tree, so Narrator and NVDA can read and focus the controls inside it.

### Fixed
- The AI assistants section in Settings has one heading, not two.
- **Let AI agents control Peeper** stays off while **Allow AI agents (MCP)** is off, even when something asks to turn it on.
- A question you have not answered (agent control, sync Deny or Remove, gamepad reset, bridge sign-out) closes when you go to another Settings tab or reopen the dialog, so it never comes back by surprise. Approve or Check closes an open Deny question.
- **Confirmations.** Esc answers **Cancel**, Cancel wins if both buttons are pressed at once, and the focus goes back to the button that asked.
- **Export clip** warns when the folder is on drive C:, like the recordings folder does. Its text fields have names for screen readers.

## [0.5.33] - 2026-12-09

### Added
- **Shortcut sheet.** Press `?` to see every keyboard shortcut in one sheet (action **Show shortcuts**).
- **Single-key shortcuts switch** (Settings > Shortcuts, on by default). Shortcuts made of one letter never fire while a text field has the focus; turn the switch off to stop them everywhere.
- **Reduce motion.** Peeper follows the Windows **Show animations** setting, or `reduce_motion = true` under `[ui]` in `config.toml`: fades and the tile spinner stop and the waiting bar stands still.
- **Undo after removing a tile.** **Remove from grid** shows a **Camera removed** notice with **Undo** for 10 seconds. Notices with an action (Undo, Retry) now have a button for it and a close button.
- **Empty grid help.** An empty tile opens **Assign camera** on click (double-click no longer goes fullscreen). With no cameras yet, the grid shows **Add camera** and three tips.
- **Camera list.** A **Clear search** (x) button and `Esc` clear the search. Right-click or `Shift+F10` on a LAN camera offers **Rename**, **Edit camera…** and **Remove camera…**. A camera on no page says **Not in grid** in words, also to screen readers.
- **Fullscreen corner buttons.** **Exit full screen** and, for a PTZ camera, **PTZ controls** stay in the top-right corner for 5 seconds after any input.
- **Tray menu.** The tray now shows a status line, **Alerts: On/Off**, **Snapshot all** and **Open Settings**.
- **FFmpeg help.** A tile that cannot find FFmpeg shows **How to fix**.

### Changed
- The header **Defence** button is now **Alerts: On** / **Alerts: Off** at the foot of the camera list; its tooltip names the camera and mode it acts on.
- **Small windows.** Below 900 points wide the camera list folds away once; the header summary, then **Eco** and **Refresh**, then **Fullscreen** move into a **More actions** menu as room runs out. Narrow tiles move their last hover buttons into **More actions** too.
- **Keyboard and screen readers in the grid.** `Tab` reaches the grid and the arrow keys, `Home` and `End` move between tiles; each tile reads as "camera name, state".
- Buttons have a hit area of at least 32 points; icons keep their size.
- The tile resolution chip comes from the stream the tile plays, and a waiting tile shows a spinner.

## [0.5.32] - 2026-12-09

### Added
- **Tracking story (preview builds only, behind the `story-preview` build feature).** A **Tracking story** rail button opens a small window that follows a person, vehicle or animal from one camera to the next: "Person left Gate", "Expected at Yard in 8–15 s", "Not seen at Yard in the usual time", and the likely places as words ("likely", "possible"), never percentages. A schematic camera graph shows which camera pairs are linked or still learning. Stories, tracks and appearance data stay in memory only, are cleared after 10 minutes and are never saved, synced, logged, sent to notifications or to AI agents (ADR-0064). Tracking is off until `story_tracking = true` is set under `[detection]` in the config file; turning it off clears everything it learned. The normal build is unchanged.

### Changed
- Android: improved mobile camera controls and screen states, including full screen, camera rename/removal confirmation, accessible labels, language selection, and clearer loading/error states. CI runs mobile smoke tests and retains their reports; iOS CI also retains simulator screenshots.

## [0.5.31] - 2026-12-09

### Added
- **Cameras and settings now sync between your PCs** (ADR-0063, Windows only for now). When you sign in to the same Peeper account on two PCs, your cameras and your preferences follow you, end to end encrypted. Cameras sync with their name, provider, preset, group and address (host, ports, user name, stream paths). Preferences are language, theme, accent, list mode, preset view mode, notification settings with the Do-not-disturb schedule, and the detection frame rate, motion sensitivity, notify and highlight border. **Camera passwords never sync**: a camera that arrives on a new PC asks for its password there, and a camera whose host, ports or user name changed on another PC forgets its stored password and asks again. Bridge accounts, tokens, keys and this PC's own setup stay local too. A round runs every 5 minutes and about 10 seconds after an edit; the newest edit wins. **Settings > Accounts & bridges > Peeper account** shows **Syncing…**, **Up to date** with "Last synced", **Offline. Peeper will try again by itself.** and **Sync failed** with **Try again**. It also shows a hint when edits on two devices clashed and a red notice when synced items could not be used on this PC. The "keys only" state is gone. Android and iOS do not sync yet. See `docs/user-guide.md` and `docs/sync-setup.md`.

### Fixed
- A second Peeper profile on the same PC (a different `CAMDECK_HOME`) no longer opens signed in to the first profile's sync account. Each data folder now keeps its own sign-in and sync keys. After the upgrade, the default data folder keeps the existing sign-in; other profiles start signed out.

## [0.5.30] - 2026-12-09

### Added
- **Ask before AI actions** (Settings > MCP): an AI app now needs your answer before it acts. **Control** (the default) asks before it changes something (move a camera, record, layout, Eco, detection, open a camera); **All** also asks before it reads (snapshot, camera list, alarms, status); **Never** asks for nothing. The prompt names the AI app and the action in plain words and offers **Allow once**, **Allow for this session** and **Deny** (Deny has the focus first). A prompt you do not answer within 60 seconds is denied, and the AI app is told so. **Allow for this session** covers one AI app connection and one kind of call: allowing reads does not allow changes, and it is forgotten when the connection closes, the mode or a switch changes, or the token is replaced. AI apps that connect over the shared HTTP address cannot be told apart, so they are asked every time. The two switches and the panic latch always win (ADR-0062).

### Changed
- Copying the MCP token now excludes it from Windows clipboard history and cloud sync; Peeper clears it after 30 seconds only if it is still on the clipboard (also when you quit Peeper first, and with one retry), and fails closed if protected clipboard access is unavailable. The Settings hint says the 30 seconds.

## [0.5.29] - 2026-12-09

### Changed

- **Sign-in page in the browser.** After Google sign-in, the page you land on now looks like
  Peeper, follows your light or dark theme, and speaks Vietnamese or English like the app.
  When sign-in does not finish, it says why in plain words and what to do next. The page loads
  nothing from the internet and shows nothing from the address.

### Fixed

- **Windows opened from another window no longer hide behind Peeper.** **Settings > Accounts & bridges > Manage** opened the bridges manager behind the main window. It now opens in front of it, and closing it still brings the main window back. A window opened while another one is open now also opens in front of that one.
- **Detection area follows a preset move sooner.** After a camera reaches a preset, local detection uses that preset's area on the next frame instead of waiting 2 more seconds. A move made in the EZVIZ app is picked up within one position check (about 6 s). A scheduled move now waits until the camera is really there, and a quick series of moves keeps the last one. A move right after the camera reached a preset is picked up at once. With **Also set the camera's own area** on, the camera gets the preset's area as soon as it is seen on the preset, instead of after a wait of up to 30 s; only the same area is not sent again within 30 s, and a write the camera rejects is tried again a few times (ADR-0027).

## [0.5.28] - 2026-12-09

### Added
- **GPU decoding mode.** **Settings > Advanced > Decoding** is now **Auto**, **GPU** or **CPU** (ADR-0005 addendum). **GPU** always tries the graphics card. If the card cannot decode a stream, that camera plays on the CPU and the status line says why in a warning colour. With two or more graphics cards, **Decoding GPU** picks the card (**System default** is the default). If the chosen card is missing, Peeper uses the default card and says "Chosen GPU not found". The line under the setting shows what is in use now, for example "Now: GPU (NVIDIA GeForce RTX 3060) on all 4 cameras", and the `F3` overlay shows the decoder of each tile. Changing the setting restarts the live pictures at once; a camera that is recording or talking keeps its decoder until its picture next opens, so the recording is not cut. Older builds still read a `config.toml` saved with GPU mode.
- Android: **Settings > Video decoding** lets you choose **Auto**, **Hardware** or **Software**. If the decoder you chose cannot open, the other kind is used and the line under the choice says why. It also shows the decoder in use, and changing it restarts the picture.
- iOS: **Settings** shows the video decoder in a read-only row, because iOS picks it itself (VideoToolbox).

## [0.5.27] - 2026-12-09

### Added
- Explicit **Local mode** (no account, no sync). It is the default and has every feature; the client sends no request to the sync service. **Settings > Accounts & bridges > Peeper account** and the title-bar status now say "Local mode", and **Sign in with Google** is an optional action. A new switch, **Turn off cloud sync completely** (`sync.cloud_off`, off by default, offered only while signed out), hides sign-in, never calls the backend and skips the session restore at start.
- **Sign out** now asks for confirmation and has a box, **Also forget sync data on this device**, off by default, that deletes the saved device id, keys and pairing entries from this PC.

### Changed
- The "Sign-in is not available in this version" text in Settings is replaced by "Local mode" with a short hint (`docs/user-guide.md` has a new Local mode section).
- The sync backend (ADR-0051) now lives in its own `peeper` schema (private helpers in `peeper_private`) instead of `public`, so Peeper can share a Supabase project with another app. The sync client sends the PostgREST profile headers (`Accept-Profile: peeper` on reads, `Content-Profile: peeper` on writes and RPC calls); the sign-in calls carry none. `docs/sync-setup.md` now has a section for shared projects (exposed schemas, providers, redirect allow-list) and warns that Supabase can link a Google sign-in to an existing account with the same verified e-mail, which would make the Peeper token valid for the other app too.
- The sync backend now caps each account at 32 devices, 32 MiB of stored ciphertext (records, device wraps and the recovery wrap together), 1 MiB of record envelopes per call and 64 MiB per hour. `put_records` checks its input and the projected quota before it writes anything. Anonymous Supabase users are refused. `docs/sync-setup.md` warns that open Google sign-up makes any Google account a user of a shared project.

## [0.5.26] - 2026-12-08

### Fixed
- Closing the **Accounts & bridges > Manage** window (and any other pop-up window) no longer minimises Peeper: focus now goes straight back to the main window.
- Clicking a motion toast now opens that event (its recording at the event time, or its picture when the camera has no playback) instead of only switching to the camera. Toasts from before this version still just focus the camera.
- Opening playback from an event or a notification now starts a few seconds before the event, so the moment itself is not missed.
- The detection area follows a preset change made in the EZVIZ app within a few seconds (the camera is read every 5 s, and every second while it moves), and a camera that is still turning is not analysed against the old or half-turned view.

## [0.5.25] - 2026-12-08

### Added
- A zoomed tile now shows when Sharper zoom works: a **Sharp** chip sits under the zoom level. It says **Sharp: decode only** or **Sharp unavailable** when the sharpening shader could not start. Click the chip (or press Enter on it) to turn Sharper zoom off; the focus stays on the zoom level. Turn it on again in **Settings**, or right-click the zoom level for **Reset zoom** and a **Sharper zoom** check item (ADR-0053).
- Mobile: pinch to zoom the live picture (Android and iOS), drag to move and double-tap to reset. On Android there is a **Sharper zoom** setting (Auto or Off) and a **Sharp** chip while zoomed; Android 13 and later sharpen the zoomed picture. iOS scales the zoomed picture without sharpening, so it has no setting or chip.

### Docs
- Research note on AI super-resolution for zoom (`docs/research/zoom-upscale.md`). Small GPU models run fast, but they are not sharper than the current Lanczos and CAS path, so they are not shipped.

## [0.5.24] - 2026-12-08

### Added
- Peeper account sign-in with Google (ADR-0051, Supabase). **Settings > Accounts & bridges > Peeper account** now has a **Sign in with Google** button in builds that have a sync service. Peeper opens your browser, finishes the sign-in on a one-shot `127.0.0.1` page (PKCE, with a state check) and never sees your Google password. The refresh token is kept only in Windows Credential Manager, and **Sign out** deletes it. This version sets up your encryption keys; cameras and settings do not sync yet, and **Sync now** says so. The release build gets the service from the GitHub repository variables `PEEPER_SYNC_URL` and `PEEPER_SYNC_ANON_KEY`; a build without them shows "Sign-in is not available in this version". Setup is in `docs/sync-setup.md`.

## [0.5.23] - 2026-12-08

### Added
- **PTZ preset List and Table view modes:** Both the tile **Presets** picker and the **Preset schedule** picker now offer a three-way view toggle (**Preset cards**, **Preset list**, **Preset table**) in the picker header, saved in `config.toml` as `[ui] preset_view_mode = "cards" | "list" | "table"` (default `"cards"`, keeping existing thumbnail cards unchanged). **List** shows compact rows with position number, ellipsized name (full tooltip on hover), explicit **Go to position** / **Select position** button, and inline rename/delete. **Table** uses AccessKit grid semantics (`Grid` / `Row` / `ColumnHeader` / `GridCell`) with five columns (**#**, **Name**, **Source** showing Camera, Cloud for names read from a cloud account (EZVIZ), Peeper, or Default, **Schedule** showing active/paused run times, and **Actions**), scrolling horizontally in narrow popups. All modes strip invisible/control characters from untrusted preset names, support `Arrow` / `Home` / `End` navigation plus `Enter` to move, and block continuous keyboard panning while the picker is open.

### Changed
- **2D area sketch map always reachable:** The **Area map** button in the camera sidebar is now always visible even when no areas exist yet (alongside **Settings > Areas > Open 2D map**). Opening the map with zero areas shows a calm empty state explaining areas with **Create area** (and **Add camera** when no cameras exist) plus any local ADR-0060 suggested areas above to explicitly **Accept** or **Ignore** (never applied silently), and closing the map returns keyboard focus to the sidebar button.

## [0.5.22] - 2026-12-08

### Added
- EZVIZ preset names (ADR-0059 addendum): a LAN EZVIZ camera that is also in an added EZVIZ account shows the preset names set in the EZVIZ app, in the **Presets** panel, the preset schedule picker and the MCP preset list. Peeper only reads the cloud preset list, caches it for 10 minutes (also after an error) and does not ask when every position already has a name. A name the camera reports still wins, and a name saved in Peeper is used when the EZVIZ app has none. Renaming, moving to and removing presets through the EZVIZ cloud stay switched off.

## [0.5.21] - 2026-12-08

### Added
- **About Peeper** now includes a **Copy version info** button (copies app version, OS/architecture, and build profile with no personal data or file paths for bug reports) and standard open-source links (**Repository**, **Documentation**, **Release notes**, **Report a bug**, **Request a feature**, **Security policy**, **Privacy**, **Licence**, and **Third-party licences**), centralized in `links.rs` and opened through an HTTPS-only guard.
- Added GitHub issue templates (`.github/ISSUE_TEMPLATE/bug_report.yml`, `feature_request.yml`, and `config.yml` contact links for private security advisories, documentation, privacy policy, and releases).

### Changed
- Redesigned the **About Peeper** dialog with Hearth link cards, full keyboard navigation and AccessKit `Link` roles, dark/light/accent support, and removed personal email links from the About screen.

## [0.5.20] - 2026-12-08

### Security

- The release signing key is in place (key id `910C6AE224B78FD9`, ADR-0057). From this version on,
  Peeper installs an update only when its minisign signature verifies with that key. The public key
  is printed in `SECURITY.md` under "Verify a release".

## [0.5.19] - 2026-12-08

### Added
- Automatic end-to-end keys for the Peeper account (ADR-0051 update, owner decision Q-11 = A). There is no passphrase: each device keeps its key in the system secret store, a new PC is approved from a device you already use by comparing a short code, and a one-time recovery code (shown once, confirmed with **I saved it**) unlocks a PC when no other device is left. **Settings > Accounts & bridges > Peeper account** lists the devices that sync, with **Approve**, **Deny**, **Remove** and **New recovery code**; removing a device changes the key. Camera passwords, verification codes and cloud sign-ins are not synced and are entered again on each device. The new `camdeck-sync` crate holds the encryption (XChaCha20-Poly1305, X25519, Argon2id). Sync is still not connected: release builds keep sign-in switched off and send nothing until a backend is approved.

### Changed
- The title-bar sync status has a different icon shape per state, so it does not rely on colour, and screen readers hear a failed sign-in or key action at once.
- The in-memory sync service used by tests is no longer compiled into release builds.

## [0.5.18] - 2026-12-08

### Added

- 2D area sketch map (ADR-0060 addendum): reachable from the **Area map** button at the top of the sidebar areas section and from **Settings > Areas > Open 2D map**. Shows areas as labelled rounded regions with cameras auto-placed deterministically inside their area and unassigned cameras in a bottom strip. Drag cameras between areas or positions, drag or resize areas, rename areas inline (`Edit`, double-click, or `F2`), click or press `Enter` on a camera to open it, or click **Auto-arrange** to reset saved positions. Full keyboard path (`Arrow` keys to move, `Shift+Arrows` to resize areas, `Enter` to open, `F2` to rename, `Esc` to cancel/close), AccessKit labels and polite live announcements, dark/light/accent support, and zero idle repaints.
- Multi-signal local area suggestions (ADR-0060 addendum): extends area auto-grouping beyond camera names to also group unassigned cameras by saved legacy group, shared private local subnet (`Local network`, never exposing IP addresses), or shared cloud account (`<Provider> home` for single-account bridges, or separate `<Provider> account N` groups when a bridge has multiple accounts, never exposing emails or raw account IDs). Suggestions are computed locally with no cloud calls or image comparison, show why each group was suggested, and are never applied until you click **Accept**.
- Config schema version 2 (`config.toml` and `layout.toml`): migrates v1 files losslessly to v2 and persists 2D area regions (`areas[*].map_rect`) and camera positions (`map_cameras`) with lenient loading for malformed entries. Older Peeper builds opening a v2 file load known fields best-effort and open the file read-only without overwriting it.

### Fixed

- **Settings > Areas**: cleared unconsumed one-shot focus targets after each frame and pruned stale inline state before handling `Esc` so deleted or hidden controls can never steal focus later. Added kittest and AccessKit coverage for `Shift+F10` sidebar **Move to area** menus (List and Card views) and focus restoration when ignoring suggestions.

## [0.5.17] - 2026-12-08

### Security
- Updates are verified with a minisign signature before they are installed (SEC-04, ADR-0057). Peeper checks the installer against a public key built into the app, requires the signature to name that exact file, and refuses (and deletes) an installer whose signature is missing, malformed, from another key or for another file; the SHA-256 stays as a second check. The update dialog says why and links to the release page. Releases now ship a `<file>.minisig` next to every file, signed in CI with the owner's key, and `scripts/release.ps1` requires one. A build with no key set installs no updates. Check a download by hand with `minisign -Vm <file> -P <key>` (`SECURITY.md`, "Verify a release"). Live once the owner's key is in place.

## [0.5.16] - 2026-12-08

### Fixed

- Release build: the pinned FFmpeg download moved to a month-end BtbN build (2026-10-31, n9.0.2), because daily builds are deleted after about two weeks and the 0.5.15 MSI job failed with a 404.
- Security CI: refreshed `fuzz/Cargo.lock` so the fuzz build passes with `--locked` after the version bump.

## [0.5.15] - 2026-12-08

### Added
- Bridge account metadata tracks associated device verification-code refs for sign-out when the bridge or its device list is unavailable; refs whose secret deletion fails remain indexed for retry. The security workflow compile-checks every fuzz target.
- Providers in the rail, like the accounts in Beeper. The 64 px rail now has one button per camera source: **LAN / ONVIF** first (when you have LAN cameras), then every enabled bridge. Each button shows a status badge (a dot, ring, "!" or dash, so the status never relies on colour alone), an unread-alarm count, and a tooltip with the name, status and camera count. Click a provider to show only its cameras; click it again, or click the new **All cameras** rail button, to show everything. If the rail runs out of room, a **+N** button holds the rest.
- Right-click a rail provider (or press Shift+F10 or the context-menu key) for **Reconnect**, **Open settings** and **Sign out**. Sign out asks you to confirm first and shows only for a bridge with a signed-in account.
- Card view for the camera list. Two buttons in the list header switch between **List view** and **Card view**. A card shows a 16:9 preview, a source chip, a status dot, the name and the state. The preview is the newest frame of a camera that is already playing, else a still Peeper already has (the latest alarm thumbnail, then the latest preset thumbnail), else a camera icon. Card view never opens a stream. The choice is saved in `config.toml` as `[ui] list_mode = "list"` or `"cards"`.
- ADR-0058 records both changes.
- Camera areas (**Settings > Areas**, ADR-0060): group cameras by physical place (such as Garden or Front yard) with an ordered camera list per area. Each camera belongs to at most one area, and linked LAN and cloud twin cameras count as one canonical camera. Saved in `config.toml` under `[[areas]]` with backwards-compatible loading for existing configs.
- Sidebar area grouping (List view and Card view): once any area exists, the camera sidebar groups visible cameras by area (unassigned cameras first, then each area in saved order, respecting provider filters and search, with fold state keyed by area ID so renaming an area keeps it folded). Right-clicking a camera row or card (or pressing Shift+F10) opens **Move to area** and **Remove from area**. When no areas exist yet, legacy **Set group…** grouping stays active unchanged.
- Name-based area suggestions: **Settings > Areas** suggests areas when two or more unassigned cameras share leading name words (for example `Garden 1` and `Garden 2` → `Garden`, with full Vietnamese diacritic support and no network scan or image comparison). Each suggestion can be accepted in one click or ignored for the session.
- Sharper digital zoom (ADR-0053). Zooming into a tile past 1.25x now decodes only the zoomed part of the camera picture at tile size, so the camera's own detail shows instead of an enlarged small picture. The focused tile scales with Lanczos while the CPU keeps up, and zoomed tiles are drawn with a Lanczos plus CAS sharpening shader. **Settings > Advanced > Sharper zoom** (Auto by default, or Off) turns it off. Cameras with local detection keep decoding the whole picture and get only the sharpening shader. Unzoomed tiles, recordings and snapshots are unchanged.
- Sign-in and sync flow (screens only; no sync service is connected, so Settings says sign-in is not available in this version and nothing leaves the PC). **Settings > Accounts & bridges > Peeper account** takes an e-mail and a password; after sign-in the first sync starts by itself, lists what came down, and syncs again on every start. **Sync now** is a quiet secondary button, **Try again** replaces it after a failure with the reason shown, and **Sign out** forgets the account. A small status dot next to the app name shows the state while signed in. The page works from the keyboard and announces the status to screen readers. Encryption and the sync protocol are unchanged and still pending (ADR-0051, ADR-0061).

### Changed
- PTZ preset labels now prefer names returned by the camera or bridge; locally saved labels are fallbacks for unnamed presets. EZVIZ cloud preset list, rename, goto and remove are implemented behind the opt-in `CAMDECK_EZVIZ_CLOUD_PRESETS=1` switch, off by default and awaiting a live check; the H8c returns no preset names over ONVIF and no ISAPI preset list.
- The preset schedule picks presets by name: each row's **Preset** button shows `#N Name` and opens the same grid of preset cards and preview pictures as the tile's **Presets** panel, instead of a number field. The row still stores the preset number. Unnamed presets read **Position N**, and a linked camera lists the presets of the camera that moves. The picker works from the keyboard and with screen readers.
- The connected bridges no longer appear as rows below the cameras in the sidebar (added in 0.5.14). They live in the rail now. The sidebar footer still has **Accounts & bridges** and **Add camera**.
- While a provider filter is on, the camera list shows "Showing <name>" with a **Show all** link. The filter is not saved, and it clears by itself if its provider goes away.
- In Card view, the list checks for newer preview pictures every 3 seconds while the cards are on screen. This is the only timer in the sidebar. List view still repaints only when something changes. At most 64 preview pictures are kept in memory.

### Fixed
- A schedule row whose preset was deleted on the camera now reads **#N Missing preset** with a hint, and **Run now** is off for it, instead of showing only the bare number.
- A UI test could fail at random when tests ran in parallel, because two tests changed the shared language, theme and accent without holding the same lock.

### Security
- Cloud sign-out attempts to clear saved account credentials and camera verification codes even when remote logout fails; refs whose local deletion fails remain indexed for retry. Removing a camera clears its saved verification code.
- iOS wipes stale Keychain items on a fresh reinstall while preserving secrets during upgrades; fixed in code, awaiting live check.
- Bound EZVIZ record-search helper output; CI compile-checks every fuzz target.

## [0.5.14] - 2026-12-07

### Added
- PTZ preset preview thumbnails and inline rename: opening **Presets** on a camera tile now shows a two-column grid of preset cards with a 16:9 preview thumbnail and an editable name, like the EZVIZ app. Thumbnails are captured automatically from the live video when a preset is saved and refreshed after the camera settles on arrival, stored locally as bounded JPEGs under `<data folder>\preset-thumbs\` with no cloud calls, and deleted with the preset.
- Vendor preset name write-through: renaming, saving, or deleting presets now forwards through the optional bridge methods ptz.presets.set, ptz.presets.rename, and ptz.presets.remove (added inside protocol 1.2, no version bump). Imou uses setCollection, modifyCollection, and deleteCollection, and refuses a shared preset name instead of hitting the wrong preset. EZVIZ and ONVIF cameras do not take a name change (the EZVIZ cloud calls are unverified, so none are made): Peeper keeps the name on this PC and shows a message saying so. ONVIF still sends PresetName when you save a position.
- Preset pictures are safer: a picture that was being captured when you deleted its preset or camera no longer comes back, an empty or failed preset list no longer deletes saved pictures, and pictures kept in memory are capped at 8 MiB.
- Pin More-menu actions to a tile's hover bar. Each tile's **More** menu has a **Pin to the hover bar** section with a checkbox row for every pinnable action that camera offers (Sound, the quick controls, Preset schedule, Device info). A pinned action shows on every camera's tile and focus-view hover bar, between push-to-talk and **More**, in the order you pinned it, but only on cameras whose **More** menu offers it. Right-click a pinned button for **Unpin from the bar**. A small tile leaves out the pins that do not fit; they stay in **More**. Pins are saved in `config.toml` under `[shortcuts] pinned`, and Sound is pinned until you change it.
- Quick volume on the hover bar's speaker button. Click it to mute or unmute. Scroll over it to change the volume in 5% steps (up is louder). Right-click it for the **Volume NN%** slider and mute switch. The **More** menu's volume section shows the same heading, switch and slider.
- Project policies: `PRIVACY.md` (what Peeper stores and sends, and how to delete it), `DISCLAIMER.md`, `CODE_OF_CONDUCT.md` (Contributor Covenant 2.1), and a **Legal and policies** section in the README. `SECURITY.md` now names private vulnerability reporting on GitHub, response targets, scope and supported versions.
- Governance: `docs/vision.md` (goals and targets), `docs/security/threat-model.md`, the "Architecture, goals and security gates" section in `docs/process.md`, and ADR-0055.
- CI: secret scanning (gitleaks), Semgrep project rules and registry packs, CodeQL, OSV-Scanner on both lockfiles, and OpenSSF Scorecard. All actions are pinned by commit SHA and need no new secret.
- The sidebar lists your connected bridges below the cameras, like the accounts in Beeper: one row each for LAN / ONVIF and every enabled bridge (EZVIZ, Imou and others), with a brand mark, the name, the status in words (Connected, Connecting, Error, Disabled after repeated errors, Not installed, Signed out or Not playing) and the camera count. The rows scroll with the cameras, so Accounts & bridges and Add camera stay on screen in a short window. Click a row to open its card in **Settings > Accounts & bridges**; right-click it (or press Shift+F10) for **Reconnect** and **Open settings**. The folded sidebar shows each bridge as an icon with a status dot and a tooltip, and a **+N** button when there are more than fit. Reconnect on LAN / ONVIF never reopens cameras you closed.
- Fuzzing for the parsers of untrusted input: a `fuzz/` cargo-fuzz project with eleven targets and a deterministic corpus test per parser that runs on stable. It found and fixed a panic on a non-ASCII record time from the EZVIZ cloud.

### Fixed
- The tile hover bar showed two push-to-talk buttons, and the PTZ control covered one of them. It now shows one push-to-talk control that nothing covers.
- Scrolling over the hover bar's speaker button changes the volume and no longer also zooms the tile; scrolling over the rest of the bar still zooms, and so does a pinch anywhere on the tile.
- A pinned quick control reads the camera again while its state is unknown, so it no longer shows off while the control is on. Screen readers hear a pinned quick control as on or off, and a pinned **Siren** pressed from the keyboard puts the focus on **Cancel** in its confirm.
- A camera action shortcut does nothing on a camera whose **More** menu does not offer the action, rebinding a shortcut keeps your pins, and pins from a newer Peeper are kept when you change the pins.
- The focus view's hover bar no longer repeats the speaker and preset schedule its tool bar already has.
- The **Add camera** button at the foot of the camera list no longer floats above an empty gap: the list kept room for an Import row that moved into Add camera, so the button now sits on the panel's normal bottom padding.
- Talk is now two-way: while you hold talk, you hear the camera instead of having its sound muted. Other tiles are muted during the talk and their speaker buttons do nothing until it ends, and every tile gets its previous sound and volume back when the talk ends. A new setting, **Settings > Advanced > Mute live audio while talking (reduces echo)**, brings back the old behaviour (ADR-0054).
- The log now records which live stream Peeper picks for a camera (main or sub, with the quality and Eco setting) and when the stream actually switches, so an HD camera that looks low-resolution can be traced to the stream or to the camera's own video-quality setting.
- When CAMDECK_HOME is set, Peeper no longer looks for an EZVIZ Studio profile on its own, so a test or demo profile never offers the real cameras. To import then, set CAMDECK_STUDIO_DIR to the Studio folder; the import dialog says so when it finds nothing.
- The user guide now explains why **HD** can still look like 360p: **HD** plays the camera's main stream, but an EZVIZ camera encodes that stream at the video level set in the EZVIZ mobile app, which Peeper does not change.
- Preset schedule dialog: weekday toggle buttons now meet the 28 × 28 minimum hit target with a 4 px gap, toggle from the keyboard (Space/Enter), and expose AccessKit toggle state with full day names inside a labelled group.
- Preset schedule dialog: linked cameras (such as an ONVIF LAN camera paired with its EZVIZ cloud twin) now appear as one entry per physical camera in the Cameras list using unambiguous serial matching, load any schedule previously saved on a linked twin, keep the open camera stable while editing, bind presets and saving to the preset-capable provider, and never run duplicate schedules for one physical camera.
- Preset schedules on linked cameras now follow one canonical camera, chosen the same way by the dialog and the background scheduler (the camera with loaded presets, then a non-bridge camera, then one that already has a schedule). A schedule saved on a linked twin still runs on the canonical camera. If linked twins hold different schedules, the dialog shows them merged instead of dropping one (rows from a switched-off schedule stay off without switching off the others), and saving from either twin moves the merged schedule onto the canonical camera and removes the twin copies from `config.toml`.
- Linking cameras by serial (preset schedules and other twin matching) now ignores blank serials and refuses a short serial that matches more than one camera, so unrelated cameras are no longer treated as one.
- Preset schedule dialog: pressing Enter while a row is invalid now announces "Can't save yet." with the reason through an assertive alert, and announces it again on each further attempt.
- Preset schedule dialog accessibility and UI DNA polish: schedule row controls follow left-to-right keyboard Tab order, switched-off rows keep WCAG AA contrast in dark, light and all accent presets, Time and Preset inputs expose AccessKit labels, validation messages announce via polite live regions with icons and tooltips on disabled actions, Enter saves valid schedules, and adding or removing rows keeps keyboard focus in place.

### Security
- Security audit of the whole app, summarised in `docs/reviews/security-audit-2026-12.md`. No critical or high issue was found.
- Camera, preset and alarm names are cleaned before an AI agent sees them through MCP, so text set on a device cannot pose as instructions.
- A bridge can only use the credentials saved for its own account.
- Size limits on RTSP messages and frames, vendor cloud replies, bridge messages, EZVIZ stream data and alarm pictures.
- Logs and error text no longer carry bridge error details, parse errors or the camera address.
- EZVIZ stream redirects are only followed to the vendor's own hosts.
- Config files are written through an unpredictable temporary file.
- Proposed a signed update channel in ADR-0057; updates still rely on the release's own SHA-256 until the owner sets up a signing key.

## [0.5.13] - 2026-12-07

### Fixed
- Talk (push-to-talk) no longer fails at the start on EZVIZ cameras such as the H8c that send an empty header when talk starts. Failed talks now say whether the camera answered strangely or closed the connection.

## [0.5.12] - 2026-12-07

### Changed
- UI polish to match the design rules: sidebar group names are no longer in capitals, long camera and group names show in full on hover, the layout switch, PTZ zoom, speed and preset buttons and the detection chips are easier to hit and work with screen readers, detection overlays stay readable over video in light mode, gamepad notices appear as normal notifications, and fullscreen bars fade faster.
- Playback and fullscreen polish: the red REC badge and record button are easier to read, loading playback shows a steady icon instead of a spinning wheel, the playback bar and header follow left-to-right keyboard Tab order with easier-to-hit buttons and chips, cut-off camera names show in full on hover, screen readers now announce the timeline, speed options and events, and playback video follows the rounded frame corners.

### Fixed
- Device info shows an EZVIZ camera's SD card instead of "No card": the H8c lists its cards inside a `storageList` that Peeper did not read, so a card that was there looked missing. A storage reply Peeper cannot read now says "Couldn't read storage" instead of "No card", and Playback keeps the SD card source available. The bridge log gets a `storage cards` line with the card's numeric state codes.
- EZVIZ image flip: the cloud write now names the flip style (180 degrees by default, or the style the camera reports), which the cloud most likely rejected as an incorrect parameter without it. If the cloud still refuses it, Peeper tries the older flip call once, and skips it when the camera already has the requested state. A refused flip now logs the cloud's masked reason. Imou cameras that report the flip as unsupported now say so instead of showing a raw error.
- The camera tile **More** menu has proper padding around its items, and its headings, switches, sliders and quick controls now line up with the action rows, so **Edit detection area…** no longer looks out of place.
- In **Settings > MCP**, each Copy button now sits in the top-right corner of its snippet block, like a code block's copy button, and **Reveal**, **Copy token** and **Regenerate** no longer touch.
- Orca can now connect to Peeper's MCP. Orca refused a server added by URL alone ("This app isn't supported yet"): it probes without a token, gets 401 and finds no OAuth sign-in. **Settings > MCP > Connect an AI app** now has an **Orca** setup to paste into Orca's **Add a server**, with the `Authorization: Bearer <token>` header (replace `<token>` with **Copy token**). Orca keeps the token in its own credential store. See `docs/mcp.md`.
- Detection no longer keeps a preset-specific area after the camera is observed at another saved PTZ position or after an unexplained global scene jump. LAN ONVIF cameras that report position are observed without sending movement commands; unsupported positions remain unknown.

## [0.5.11] - 2026-12-07

### Fixed
- Playback no longer offers the **SD card** source for a camera that has no SD card: the source is greyed with "No SD card" and the empty view says so. Peeper learns this from the camera's storage status (EZVIZ and Imou); while it is unknown, nothing changes. EZVIZ storage replies that carry the list as text or as an object are now read too.
- A camera that Peeper last saw without an SD card is checked again when you open Playback (at most once every 30 seconds, read-only), so inserting a card no longer leaves the **SD card** source and clip export greyed out. The EZVIZ and Imou bridges also forget the card state of a camera that disappears from the account's device list.

## [0.5.10] - 2026-12-07

### Added
- Claude Desktop extension: **Settings > MCP > Connect an AI app** has an **Install in Claude Desktop** button that opens `peeper.mcpb`, which the installer puts next to `peeper.exe`. Claude Desktop asks for the port and the token and keeps the token as a sensitive setting. The extension only talks to `127.0.0.1` and never logs the token.
- **Connect an AI app** also shows setups for Codex (`codex mcp add peeper --url ... --bearer-token-env-var PEEPER_MCP_TOKEN`) and Gemini CLI.
- **New port** button in Settings > MCP: picks another local port when the saved one is busy.
- Settings > Storage: a **Browse…** button next to each folder field (**Snapshots** and **Recordings**) opens the Windows folder dialog. The window keeps running while the dialog is open. A folder you pick is applied at once, like **Apply**; **Cancel** changes nothing. You can still type or paste a path.
- Cameras that share a name are now told apart in Settings > Notifications > **Notify for cameras** and in the Preset schedule camera list. Peeper adds only what it needs to make the names differ: where the camera comes from (its bridge, or LAN), then the last four characters of its ID (for example `…1234`). A full serial, ID or IP address is never shown.
- Imou cameras that advertise `FrameReverse` now support image flip (read and toggle via Imou Open Platform `frameReverseStatus` and `modifyFrameReverseStatus`); cameras without `FrameReverse` keep the Flip control hidden.

### Changed
- MCP now runs inside Peeper over local HTTP, like Beeper Desktop. `peeper-mcp.exe`, the stdio connection and the named pipe are removed. AI apps connect to `http://127.0.0.1:<port>/mcp` with `Authorization: Bearer <token>`. The token is in Windows Credential Manager and **Copy token** shows it. Bind is loopback only and exclusive, with Host and Origin checks. The same 13 tools stay; read tools need **Allow AI agents (MCP)** and change tools need **Let AI agents control Peeper**.
- **Allow AI agents (MCP)** now opens the local port. There is no separate HTTP switch any more. The port is picked once from 49152-65535 and **New port** changes it.
- One-time upgrade step: if your old config had **Allow AI agents (MCP)** on and the HTTP switch off, Peeper starts with access off once and shows "AI agent access is off. Agents now connect over a local HTTP port, so turn it on again in Settings > MCP if you want that." Turn it on again to keep using agents. Configs that had both on keep working. An AI app that still runs `peeper-mcp.exe` needs a new setup from **Connect an AI app**.
- Settings has two new tabs, **Accounts & bridges** and **MCP**. The tabs are now Appearance, Accounts & bridges, Storage, Notifications, Gamepad, Shortcuts, Local detection, Start-up and updates, MCP and Advanced. **Accounts & bridges** has the **Manage** button that opens the accounts and bridges dialog. **MCP** holds the AI agent switches, the token and port, and **Connect an AI app**, which were in **Advanced**. **Advanced** keeps Eco mode, Decoding, Log level and Data folder.
- Every copy button now looks the same: a copy icon that turns into a check mark and "Copied" for about 2 seconds, then goes back by itself. It has a tooltip and a name for screen readers. If the copy fails, the button stays as it was. This covers the **Connect an AI app** blocks and **Copy token**. Peeper still clears a copied token from the clipboard after 60 seconds.
- **Regenerate** for the MCP token now asks first: "Make a new token? Connected AI apps will disconnect until you give them the new token." Only **Confirm** makes a new token. **Cancel** or `Esc` changes nothing and puts the focus back on **Regenerate**. Focus starts on **Cancel**, so pressing Enter is safe.
- **Add camera** is now the one way to add cameras. The separate **Import** buttons in the camera list and on the empty grid are gone; importing an EZVIZ Studio profile is the **Import from EZVIZ Studio** method inside **Add camera**. The first-start import offer is unchanged.
- The title bar no longer has a search box. It only opened the camera list; `Ctrl+K` still opens the list and puts the cursor in its search field.
- Popups no longer block the rest of Peeper. Settings, About, Add camera, the accounts and bridges dialog, the update dialog and the other panels leave the main window usable. The small confirmations (verification code, save or rename a preset and the camera group) now open inside the main window: `Tab` stays inside them, `Esc` closes them and the focus goes back to the button that opened them. The picture viewer is the only popup window that still blocks the main window (ADR-0048).

### Fixed
- Shortcuts you press once (such as `S` for a snapshot or `2` for the 4 camera layout) keep working while a tile's menu is open, and close that menu. Held keys (talk, pan and tilt) still wait until the menu is closed.
- The tile **More** menu follows the menu spacing: rows keep the same inset on both sides at every corner of the window, separators have even space above and below, and the menu no longer shows a scroll bar that narrowed its rows. The camera list's right-click menu uses the same full-width rows.
- You can always Alt+Tab away from Peeper while a popup is open. Popup windows now belong to the main window: Alt+Tab and the taskbar show one Peeper entry, a popup goes behind the app you switch to, comes back with Peeper, and hides while Peeper is minimized. Popups no longer jump above other apps when they open; **Keep popups on top of other windows** in Settings > Appearance still pins them if you want that.
- EZVIZ image flip now reads `FEATURE_INFO` video entries under `Video`, `Video_1` and custom `localIndex` keys and writes to the discovered IoT path, logs sanitised refusal details on cloud errors, stops falling back to the legacy toggle when a pagelist refresh fails on an IoT camera, and stops dropping legacy flip requests behind an uninitialised in-memory latch (marking read-back `unverified` on legacy-only devices).

### Fixed
- Settings > Notifications > **At startup** works again. Some EZVIZ cloud events carry their time as your PC's local clock marked as UTC, so in a zone ahead of UTC (for example UTC+7) Peeper thought events from while it was closed had just happened. It showed a toast for each of them, even with **Nothing**, and never showed the **Summary**. The EZVIZ bridge now reads each event time against the local time text sent with it and converts it to true UTC with your PC's time zone on that date (daylight saving time and zones behind UTC included); this assumes the time text is the camera's local clock. If Windows cannot report your time zone, times are read as UTC and the bridge log shows one warning. Old events go quietly to the notification centre at their real time, **Summary** counts them in one toast, and new events still show their own toast.

## [0.5.9] - 2026-12-06

### Added
- Optional MCP over HTTP for Claude Code, VS Code and Cursor: a loopback-only address with a secret token, off by default, served by `peeper-mcp --http` (ADR-0047).
- `N` opens or closes the notification panel. You can change the key in Settings > Shortcuts.

### Fixed
- Clicking the startup summary notification opens the notification panel.

## [0.5.8] - 2026-12-06

### Added
- Settings > Shortcuts lists every keyboard shortcut by group with its keys. Click **Change** and press a new key to rebind an action; a key that another action uses names that action and offers **Use … here** (the other action becomes "Not set") or **Cancel**. **Reset** restores one action and **Reset all shortcuts** restores them all after you confirm. New keys: `F` fullscreen, `.` and `,` to move between cameras, `1` to `4` for the layouts, `S` snapshot, `R` record and `M` sound for the focused camera, and `Ctrl+,` for Settings. Shortcuts pause while you type in a text field.
- Space (push to talk) can now be rebound in Settings > Shortcuts.

## [0.5.7] - 2026-12-06

### Added
- Windows notifications for camera events now show a small picture of the event: the cloud event picture, or for local detection (motion, people and other objects inside the detection area) the frame that was analysed. Pictures are small JPEG files kept on your PC in the `toast-cache` folder of the data folder; Peeper keeps at most 300 and deletes any older than 7 days. Without a picture you get the text notification as before.
- Settings > Notifications > **At startup**: **Summary** (default) shows one notification such as "3 events while Peeper was closed" when you start Peeper, and nothing when there were none. **Nothing** shows no startup notification.

### Changed
- Peeper no longer shows a notification for every old event when it starts. Events from before the start only fill the notification panel.
- Settings > Notifications is regrouped: a General card, the event kinds in four groups (People and movement, Sound and doors, Safety, Camera and system) with a one-line description and a switch on every row, then the camera switches with a note on how they work together with the event kinds. Screen readers read each switch with the event name.

## [0.5.6] - 2026-12-06

### Changed
- Releases now include the phone apps: each GitHub release has the Android APK (debug, plus a signed APK when the owner turns signing on) and the unsigned iOS IPA next to the Windows MSI, each with a .sha256 file. The release is published only when all three platforms build.

### Fixed
- The Android and iOS apps now show the same version as Peeper on Windows (they said 0.1.0). Their version comes from the workspace version, and their build number grows with every release, so a newer APK installs over an older one. CI fails if a built APK or IPA has another version.
- The Eco button in the toolbar is green while Eco mode is on, instead of the app colour, and its tint gets stronger under the pointer.
- The icon in a notice now lines up with the middle of its message, for one-line and two-line messages.
- The buttons that appear when you point at a camera tile now sit a little in from its corner, instead of touching the rounded edge.
- In a camera's More menu, Preset schedule and Device are now plain menu rows with an icon, instead of boxed buttons that looked like text fields. The whole row lights up when you point at it, and the groups have the same space around each divider. A row name that is too long to fit shows in full when you point at it, and a row you cannot use has its icon greyed out as well as its name.
- The layout picker in the title bar shows small grid pictures (one, four, nine or sixteen squares) instead of the numbers 1, 4, 9 and 16. The pictures stay sharp when Windows display scaling is on. Screen readers and the tooltip still say how many tiles each layout has.
- Camera pictures now follow the tile's rounded corners, even when the picture leaves thin bars at the sides or top.
- The dark strip across the top of every camera picture is gone. The camera name and the green live dot now have a thin dark outline so they stay readable on a bright picture, and the top of the picture only darkens slightly while the pointer is on the tile.
- Settings > Storage no longer shows folders with doubled backslashes (such as `E:\\Media\\photos`). Folders imported from EZVIZ Studio, pasted in, or already saved that way now show and save with single backslashes.

## [0.5.5] - 2026-12-06

### Fixed
- The detection area editor now fits the whole grid in its dialog. Before, the bottom rows could sit hidden under the buttons, so a preset area kept its last two rows selected after Clear or painting.

## [0.5.4] - 2026-12-06

### Added
- The detection area editor can also set the camera's own detection area to the preset's area each time the camera stops at that preset. It is off by default and turned on per camera; Peeper writes at most once every 30 seconds per camera and skips it while Tracking is on.

## [0.5.3] - 2026-12-06

### Fixed
- Choosing "Smooth" quality no longer falls back to the sharp stream on cameras (such as the EZVIZ H8c) whose first video packets arrive slightly out of step with what the camera announced.

## [0.5.2] - 2026-12-05

### Changed
- When a camera's chosen live quality cannot be played, the log now says why each try failed.

### Fixed
- The live picture no longer shakes in some tiles (a regression in 0.5.1).

## [0.5.1] - 2026-12-05

### Fixed
- Camera tiles now fill the window when it is resized; the picture keeps its shape inside the tile.

## [0.5.0] - 2026-12-05

### Added
- A tray icon: closing or starting minimised can keep Peeper running in the background,
  and the tray menu shows the window again or quits.
- A detection area per PTZ preset: local detection only checks the area you drew for the
  preset the camera is at, and the area editor lets you pick the preset and move to it.
- In-app notices (toasts) for errors, warnings and updates.

### Changed
- A preset schedule no longer moves a camera back 5 minutes after you moved it by hand (UI, gamepad or MCP): your choice now stays until that camera's next scheduled change, and a move that came due during that time is not run late.
- Buttons and field labels use Segoe UI Semibold (the 600 weight) when Windows has it. The font is read from your Windows fonts folder, not shipped with Peeper; without it the text looks as before.
- Fullscreen: the top and bottom bars float over the full-size picture on soft gradients,
  the tools sit in a centred round pill, REC turns red while recording, and the PTZ pad,
  presets and badges stay clear of the bars.
- Eco is one control (the grid header leaf), Ctrl K shows as a single keycap in the title
  bar, and the remaining blueprint 9.1 differences are closed; Settings and About open at
  940 x 680 and 440 x 580.
- Playback: recorded stretches and their legend use the solid accent colour, the chip strips
  fade at the edges that hide chips, and the header has no back arrow (Close or Esc go back to
  live).
- The design docs list the current colour, spacing, radius and type tokens.

### Fixed
- Selected cells in the detection area editor have an outline and a check mark, so the
  selection no longer relies on colour alone; the editor opens a little larger (560 px).
- About: "Third-party notices" (a local file) gets an info icon; "Licences" keeps the link
  icon.
- Detection in a hidden window with Eco off uses the camera's preset area and waits for the
  picture to settle after a move, instead of checking the whole picture at once.
- A preset you move to by hand is no longer shown as active when the move fails, and a
  scheduled preset that finishes after a manual move no longer marks itself active.
- The warning for a detection area that cannot be loaded names the preset (and never the
  camera serial).
- Closing or starting minimised no longer hides Peeper to the tray when the tray icon could
  not be created, so the window cannot disappear with no way back.
- Warning and update notices stay until you close them instead of fading after 5 seconds.
  A notice cut to two lines shows its full text on hover, and Esc on a notice's close
  button closes only that notice (it no longer also leaves fullscreen).
- A broken or empty Segoe UI font file no longer stops Peeper from starting; it falls back to
  the default fonts (or to the regular weight for a broken Semibold file).
- A notice raised from a pop-out window shows in the main window at once.
- `scripts\check.ps1 -E2E` fails when `web\` or pnpm is missing instead of skipping the
  browser tests.

## [0.4.1] - 2026-12-05

### Fixed
- EZVIZ detection area: Peeper now reads the area in the layout the EZVIZ app uses (one
  big-endian 32-bit word per row, left column in the lowest bit), so **Couldn't read the
  detection area: the area data is in a format Peeper doesn't understand** no longer appears
  and the editor shows the same cells as the EZVIZ app.

### Changed
- Controls follow the design blueprint (`docs/design/blueprint.md`): buttons 34 px, text
  fields 36 px, switches 40 x 22 px with a clear off state, outlined danger buttons.
- Camera grid: 6 px gaps, the camera name on a bar over the picture, one state cue per tile,
  and centred buttons on a failed tile.
- Accounts show only the actions that fit each account's state; the Import dialog is easier
  to read.
- Preset schedule rows fit on one 32 px line; notification chips stay on one line.
- The detection area editor works from the keyboard and has a name for screen readers.

## [0.4.0] - 2026-12-05

### Added
- Automatic retry for failed tiles (ADR-0035): a tile that cannot connect tries again after 2,
  5, 15 and 30 seconds, then every minute for as long as it is on screen, and its card shows
  **Retrying in N s** with a **Retry now** button. Hidden tiles (Playback, minimised window,
  Eco mode) pause and retry as soon as they are shown again; a network change or wake from
  sleep retries at once. A wrong password, a missing verification code or an account that must
  sign in again still waits for you instead of looping.
- A play bar under the Playback picture (ADR-0036): **Pause** / **Resume** (Space), **Back 10
  seconds** / **Forward 10 seconds** (Left / Right; holding an arrow jumps once) and the
  current time. The speed chips are shown greyed with a tooltip because SD card recordings play
  at normal speed only.
- Drag on the Playback timeline to select up to 10 minutes of one recording, then **Play from
  start of selection** or **Save clip** with those times; drag a grip to move an end, **Esc**
  clears the selection.
- The Playback timeline shows the day's alarms for the camera as markers (red for a person,
  amber for motion and other kinds) and lists them under **Jump to event**: click one to play
  the recording at that time. Markers combine the in-app notification history with the camera's
  own cloud alarm list for the day (ADR-0037), so alarms from before Peeper started appear too.
  The EZVIZ bridge reads up to 12 pages per day using the same sign-in and rate-limit handling
  as alarm notifications (an optional `after` on `events.list`, protocol still 1.x), caches the
  result per camera and day, skips fetches while Eco mode is on and the window is away, and
  falls back silently to the in-app history if the cloud list cannot be read.
- AI agents via MCP (ADR-0038): `peeper-mcp.exe`, installed next to `peeper.exe`, lets Claude
  Code, Claude Desktop, Cursor and other MCP apps use the running Peeper. Off by default:
  **Settings** -> **Advanced** -> **Allow AI agents (MCP)** turns on read-only tools (status,
  cameras, snapshot, recent alarms with pictures, Eco mode, update status) and **Let AI agents
  control Peeper** adds actions (open a camera, layout and page, recording, Eco mode, local
  detection, PTZ move and presets). Only your Windows user can connect, over a local named pipe
  verified to belong to the sibling `peeper.exe`, with no network port. Peeper shows when an
  agent is connected and logs only the tool name of each call. Setup is in `docs/mcp.md`.
- Seamless updates (ADR-0039): Peeper checks for updates at start and every 6 hours and
  downloads a new version in the background (paused in Eco mode or on a metered connection),
  with resume, retries, SHA-256 verification and installer checks. A notice, a dot on **About**
  and a Windows notification announce when a release is ready and open the update dialog with
  release notes, progress, version and installer size, **Install and restart**, **Later** and
  **Skip this version**. **Install and restart** closes Peeper cleanly, installs silently into
  the running install folder and restarts it; a failed install keeps the old version and
  reports the error on next start. A developer build links to the release page instead of
  downloading or installing.
- **Settings** -> **Start-up and updates** -> **Download updates in the background** (on by
  default), and **Skip this version** in the update dialog so automatic checks stay quiet until
  a newer release arrives. CI now builds the MSI and runs the installer smoke test (custom
  folder install, upgrade, uninstall) on every pull request.
- Grid header buttons and shortcuts (ADR-0041): an **Eco** leaf toggle (`Ctrl+E`), **Refresh**
  to reconnect cameras on the page that are not live, **Fullscreen** for the selected camera,
  and `Ctrl+K` to open the camera list focused on search. The camera list adds a **Your home**
  title, a `Ctrl K` key cap in search, and a full-width **Add camera** button at the bottom.
- Camera groups (ADR-0041): right-click a camera in the list (or `Shift+F10`) and choose **Set
  group…**. Ungrouped cameras appear first, followed by collapsible groups with camera counts
  (search expands all groups), saved per camera in `config.toml`.
- Fullscreen view (ADR-0041): hides the rail, camera list and page header so the camera fills
  the window, with an auto-hiding top bar (Back to grid, name, state, clock), toolbar and
  filmstrip of the page's other cameras that hide after 3 seconds without mouse movement and
  reappear on movement. Peeper remembers the open fullscreen camera.
- Mobile preview (ADR-0042, ADR-0043, ADR-0044): Android debug APK and iOS unsigned IPA built
  by CI (`.github/workflows/mobile.yml` and `.github/workflows/ios.yml`), sideload only. The
  mobile engine `src/camdeck-mobile` is a UniFFI library with in-process EZVIZ and Imou
  bridges, native MediaCodec (Android) and VideoToolbox (iOS) decoding, and no FFmpeg.

### Changed
- Playback opens under the Hearth header (ADR-0041): back, the camera name, the day picker
  with **Today**, **SD card** and **Cloud** source chips, and **Close (Esc)**. **Save picture**,
  **Save clip** and **Refresh** moved to the right end of the play bar. Playback still plays
  SD card recordings only, so the **Cloud** chip says cloud recordings can't play yet.
- The Playback timeline follows the new design: one taller strip with hour labels inside,
  recordings as a band, the playing range shaded with a playhead grip, and a legend for
  recordings, people, other alarms and cloud-only recordings.
- A crashed cloud bridge restarts on the same schedule as tiles (2, 5, 15, 30 s, then every
  minute) instead of doubling up to 5 minutes; five crashes within 10 minutes still disable it
  until you click **Connect**.
- **Check for updates once a day** is now **Check for updates automatically** and checks every
  6 hours (ADR-0039).
- Panels and dialogs match the "A. Hearth" redesign (ADR-0033, ADR-0040) across light and dark
  themes in Vietnamese and English:
  - **Notification Center**: 460 px panel with Bell header icon, right-aligned **Mark all
    read**, category filter chips (**All**, **People**, **Motion**, **System**) alongside
    camera and per-kind filters, day headers (**Today**, **Yesterday**, earlier dates), rounded
    16:9 picture cards with `HH:MM` pills, 54×54 icon tiles for pictureless events, unread dots
    and explicit **View picture** / **Playback** buttons.
  - **Picture Lightbox**: full-viewport dark scrim shown in a native overlay viewport above the
    Notification Center, large rounded 16:9 picture with `HH:MM` pill, floating close/previous/
    next controls, `Esc` and `Left`/`Right` navigation, and **Save picture** / **Play back**
    actions.
  - **Settings**: 880×640 footerless layout with warm-surface left sidebar, Hearth segmented
    controls (Theme, Language, Detection device, Detection speed, Decoding), labelled accent
    swatches with live preview, zero-padded Do Not Disturb times, Gamepad status and keycap
    summary, Local detection privacy subtitle, separated **Start-up** and **Updates** cards,
    and a **Bridges** shortcut in **Advanced** with **Eco mode** first.
  - **Add camera**: 3-step Hearth wizard (**Choose method** -> **Connect** -> **Finish**) with
    2×2 choice cards (Scan default, Manual, Vendor bridge, Import from file), radio-style
    discovery picker, 2-column form with password toggle, inline connection test and collapsible
    saved LAN camera management.
  - **About**: centred Hearth layout with 72 px mark, wordmark, version and live update status
    chip, tagline, update/notices/licence actions, **Built with** chips, local-privacy footer
    and author links.
- Main window shell polish (ADR-0041): house mark at the top of the rail, state circle on
  failed and offline tiles, moon with animated bar while a battery camera wakes up, rounded
  alarm borders with an inset selection ring when both are active, camera list source moved to
  tooltips, and group counts shown inline after group names.
- Mobile build split (ADR-0042): `camdeck-media` separates platform-neutral RTSP demux, record
  format and pull-style live seam (`live`) from Windows-only FFmpeg, D3D11, WASAPI and
  named-pipe code; the Job Object spawner in `camdeck-bridge` is Windows-only. Desktop
  behaviour is unchanged, and `scripts/check-mobile.ps1` verifies non-UI crates for Android and
  iOS.
- Public source and licence (ADR-0044): repository is public, first-party code stays `MIT OR
  Apache-2.0`, UniFFI is `MPL-2.0`, and `AGENTS.md` replaces the private-app clause with a
  public-source clause keeping reverse-engineering permission, enforcing sideload-only builds,
  and requiring owner approval after legal review before any store release with the
  reverse-engineered EZVIZ path.

### Fixed
- Tiles that failed before or during Playback now reconnect immediately when Playback closes
  instead of waiting for a slow retry, and closing Playback while hidden in Eco mode no longer
  leaves the detection camera stopped.
- EZVIZ detection area: unreadable camera replies now explain why (such as row width or row
  count mismatch) instead of showing a generic vendor error, the bridge logs a `motion area
  reply` line with grid and row counts only (never exposing the area), and a failed save
  restores the previous area in the format the camera accepts.
- Seamless update safety and upgrades: the MSI remembers a custom install folder across
  upgrades, the update helper invokes `msiexec` from the Windows system folder by full path,
  re-hashes the installer right before install, waits safely for sibling helper processes,
  distinguishes reboot-required exit code `3010`, records helper failures in the install
  report, preserves the helper and report across new downloads, matches installed state only
  for the running folder, and rechecks staged updates every 6 hours for newer releases.
- Alarm picture lightbox no longer opens behind the Notification Center, Previous/Next steps
  cleanly across picture-bearing alarms, `Esc` closes only the lightbox, keyboard PTZ ignores
  input while a lightbox or modal is open, and saving a snapshot allocates filenames atomically.
- Main shell idle and input fixes: Fullscreen and the sleeping-camera "Waking up" indicator no
  longer repaint every frame while idle, the Eco leaf outline is cached, `Ctrl+E` and `Ctrl+K`
  are ignored while typing in a text field, singular group labels read "1 camera", group names
  differing only by case merge on config load, and the camera list reflects the same live
  connecting state as tiles.
- Mobile LAN cameras: RTSP-only cameras without ONVIF no longer show **Offline** (live,
  snapshot and PTZ follow RTSP), passwordless LAN cameras connect without credentials
  (ADR-0007), truly offline cameras back off from 30 s up to 300 s instead of flapping, and
  refused logins stop retrying until the camera is edited or re-added.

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
