# UI/UX audit (2026-12)

Date: 2026-12-09
Base commit: `d514cfa` (version 0.5.28)
Reference specs: [docs/design/ui-dna.md](../design/ui-dna.md), [DESIGN.md](../../DESIGN.md),
[docs/design/popups.md](../design/popups.md), [docs/design/v3-dialog-copy.md](../design/v3-dialog-copy.md)

Goal from the owner: UX on par with big brands, so that every user can use the app easily.

All desktop paths below are under `src/camdeck-app/src/` unless noted. `A:` means
`mobile/android/app/src/main/kotlin/app/peeper/mobile/`. `I:` means `mobile/ios/Peeper/`.

---

## Method

- The desktop app ran as a debug build with a scratch profile on four fake RTSP cameras
  (`scripts/dev-mtx.ps1`). Cloud sync was compiled out, so the app showed "Local mode".
- No real camera was moved, no real account was used, and no cloud backend was called.
- We took screenshots at 1280x800, 1024x700 and 640x480, in dark and light, in English and Vietnamese.
- We read the Windows UI Automation (AccessKit) tree of the main window and of each popup.
- We read the code of every screen named in the task, and the Android and iOS apps.
- Scores run from 1 (poor) to 5 (big-brand level). There are three columns:
  - **Nielsen**: the 10 usability heuristics.
  - **WCAG**: WCAG 2.2 AA (contrast, names and roles, keyboard, target size, reflow).
  - **DNA**: consistency with ui-dna.md and DESIGN.md.

## Summary

Peeper's visual base is good: it uses calm tokens, has a clear light and dark theme, and its
Vietnamese is complete (1176 keys, in exact parity with English). Several flows are well built:
the Add camera wizard, About, the Playback empty state, toasts, and the tile states, which show
an icon and a word.

The gaps that stop it from feeling like a big-brand app fall into five groups:

1. **Screen readers stop at the main window.** Settings, Add camera, Bridges, Notifications,
   About and Update are separate OS windows, and their accessibility tree is empty. Grid tiles
   have no name. For a blind user, most of the app does not exist (UX-01, UX-02).
2. **Destructive actions do not ask and cannot be undone.** This applies to deleting a preset,
   removing a tile, Bridge sign-out, Clear password, and deleting a saved camera. Failed PTZ
   commands fail silently (UX-04..UX-08).
3. **Errors are raw.** Many error strings put an internal error text in front of the user, with
   no next step. Several states are shown only by colour (UX-09, UX-10).
4. **Small windows and large text are not handled.** At the 640 px minimum width, the header and
   grid are clipped. There is no text-size setting and no reduce-motion setting (UX-03, UX-13, UX-14).
5. **Expert words leak into everyday screens.** Examples are MCP, sync keys, RTSP, ONVIF, raw
   brand keys and the Defence button. Settings has 11 tabs and no search (UX-11, UX-12, UX-20).

Mobile is a solid viewer. It lacks things users expect from any camera app: fullscreen and
landscape view, alerts while the app is closed, and editing or removing a camera (UX-15..UX-17).

## Scores per area

| Area | Nielsen | WCAG | DNA | Note |
|---|---|---|---|---|
| First run and empty state | 3 | 3 | 4 | Clear empty card, but no tips; the Add camera intro promises "no account" while vendor bridges exist |
| Add camera / import | 3 | 3 | 3 | Good wizard; raw errors, raw brand keys, no inline validation, import drops cameras silently |
| Grid and tile | 3 | 2 | 4 | Tiles unnamed; tile remove has no undo; actions overflow narrow tiles |
| Fullscreen | 3 | 3 | 4 | No visible exit or PTZ control without hover |
| PTZ and presets | 2 | 3 | 3 | Silent failures, instant preset delete, misleading "PTZ unavailable" badge |
| Detection area | 3 | 4 | 4 | Discards edits without asking; no Retry when the read fails |
| Playback / clip export | 3 | 3 | 4 | No calendar, no timeline zoom, drag-only range, wrong source chips for LAN cameras |
| Notifications (centre) | 3 | 3 | 4 | Empty state gives no guidance; filter labelled "Camera" |
| Settings (all tabs) | 3 | 2 | 4 | 11 tabs, no search; Apply rows on an instant-apply page; reasons for disabled controls missing |
| Bridges | 3 | 3 | 3 | Sign out has no confirm; empty state is a dead end |
| Sync | 3 | 3 | 4 | KeysOnly status is a dead end; two primary buttons; quotas never shown |
| MCP | 2 | 3 | 3 | Jargon; needs a terminal and an env var; Control switch has no confirm |
| Update / About | 3 | 3 | 4 | "Install and restart" only downloads; updates live in 3 places |
| Popups (all) | 3 | 1 | 4 | Empty UIA tree in every popup window |
| Tray | 3 | 3 | 3 | Minimal menu; no status |
| Keyboard | 3 | 3 | 4 | No shortcut sheet; single-letter shortcuts; no arrow keys in the grid or segmented controls |
| Gamepad | 3 | 3 | 4 | Silent button swap; unnamed sliders |
| Theme and contrast | 4 | 3 | 4 | Dark inputs have no boundary; toggle tracks and some accents are below 3:1 / 4.5:1 |
| vi / en copy | 3 | 4 | 3 | Raw errors, three Vietnamese terms for "preset", forced UPPERCASE, hard-coded REC/LAN/Cloud |
| High DPI and small windows | 2 | 2 | 3 | 640 px header and grid clipped; no text-size setting; 150% untested |
| Android | 3 | 3.5 | 3 | No fullscreen; cameras can't be edited; accent drift from desktop |
| iOS | 3 | 3 | 3.5 | Portrait-locked; Local Network denial unexplained; light-mode badge contrast |

---

## Findings

Severity:
- **P0**: blocks a group of users completely.
- **P1**: causes data loss, a dead end, or a wrong belief.
- **P2**: friction that a big-brand app would not ship.
- **P3**: polish.

Effort: S under a day, M a few days, L a week or more.

### P0 and P1

| ID | Sev | User impact | Evidence | Proposed fix | Effort |
|---|---|---|---|---|---|
| UX-01 | P0 | A screen-reader user cannot use Settings, Add camera, Bridges, Notifications, About or Update: Narrator finds nothing in those windows. | Live UIA tree of each popup is empty; AccessKit runs for the root viewport only (`ui/modal.rs:184-188`, `popup_owner.rs`, `ui/settings.rs:392-417`). ui-dna §8 #15 | Give each deferred viewport its own AccessKit adapter, or render popups as overlays in the root viewport when a screen reader is detected. Add one AccessKit test per popup. | L |
| UX-02 | P1 | Grid tiles are read as an unnamed "custom control". The search box has no name. The refresh button's name is a status sentence. | Live UIA tree; `ui/grid.rs:503-507`; `ui/shell.rs:591-606` | Name each tile "<camera>, <state>" with role Button or Group. Give search a label. Split the refresh button's name from its status text. | S |
| UX-03 | P1 | At the promised 640 px minimum, the header overflows and the grid is clipped. The camera list and rail never collapse. | Shot at 640x480, vi; `ui/shell.rs:1261-1262`, `ui/mod.rs:237, 442-474`, `main.rs:246` | Collapse the list to icons below ~900 px. Move header actions into an overflow menu. Add a 640 px layout test. | M |
| UX-04 | P1 | A failed PTZ move or preset command does nothing visible. The user thinks the camera is stuck. | `composition/ptz_fallback.rs:41-65, 116-125` | Show a toast with the reason and a Retry button. Mark the PTZ pad as failing. | S |
| UX-05 | P1 | Deleting a preset is instant and permanent, even when a schedule uses it. | `ui/ptz.rs:1454-1458, 1892, 2450`; `state.rs:3548-3584` | Add an Undo toast, or confirm when a schedule uses the preset and name that schedule. | S |
| UX-06 | P1 | A storage folder on C: is hard-blocked with no way around it. Users with one drive cannot save snapshots, clips or imports. | `ui/settings.rs:56-67`, `clip.rs:267-279`, `import.rs:179-195` | Warn and allow (see owner decision D1). | S |
| UX-07 | P1 | Import drops cameras it can't map without telling the user. | `import.rs:140-177, 235-243`; `state.rs:2687-2706` | Show an end summary: "8 added, 2 skipped", with a reason per skipped camera. | M |
| UX-08 | P1 | Bridge Sign out acts at once with no confirm, and the user loses every camera from that bridge. | `ui/bridges.rs:560-577`; `state.rs:3649` | Use the existing `confirm()` danger pattern (`ui/sync_settings.rs:951-991`). | S |
| UX-09 | P1 | Error messages show raw internal text (for example `{error}`, an exit code, an IO error) and give no next step. This affects about a dozen keys, among them login, update, snapshot, record, test connection, scan, schedule, startup and tile connect. | `i18n/en.rs` keys `LoginFailed`, `UpdateErrIo`, `UpdateInstallFailed`, `SnapshotFailed`, `RecordingIoFailed`, `AddCamTestFailed`, `ScanFailed`, `PresetScheduleFailed`, `StartupFailed`, `TileCantConnect`; `composition/mod.rs:612-700`; `ui/add_camera.rs:428, 473, 1301` | Map errors to plain causes plus one action. Follow the good models already in the app: `SyncErrorNetwork`, `AuthFailedDetail`, `UpdateErrOffline`. Keep the raw text behind "Details". | M |
| UX-10 | P1 | "Install and restart" only downloads; nothing restarts. The user waits and nothing happens. | `ui/update_dialog.rs:209-219, 237-239`; `en.rs:922` | Make the button do what it says, or rename it to "Download". Show progress and then "Restart now". | S |
| UX-11 | P1 | Settings has 11 tabs and no search. Users can't find a switch they know exists. | `ui/settings.rs:82-146, 459-465` | Add a search field that filters rows and jumps to the tab, as in Windows 11 Settings. | M |
| UX-12 | P1 | The MCP page is jargon. "Connect an AI app" needs a terminal and an environment variable. The Control switch, which lets an AI move cameras, has no confirm. | `en.rs:555-561`; `ui/settings.rs:1275-1333`; `ui/mcp_connect.rs:122-166` | Rename to "AI assistants". Add one-click "Copy setup for Claude Desktop / VS Code". Confirm before turning Control on. Hide it behind developer options (D5). | M |
| UX-13 | P1 | MCP server errors are shown only in colour, with no Restart button. | `ui/mcp_connect.rs:617-630` | Add an icon and a word, plus a Restart button. | S |
| UX-14 | P1 | The sync "Keys only" status is a dead end: the user can't tell what to do next. | `en.rs:1366-1367, 1383`; `ui/sync_settings.rs:448-532` | Explain it in one sentence and add an action button, or hide it until sync ships (D2). | S |
| UX-15 | P1 | Mobile: there is no fullscreen and no landscape view, and iOS is locked to portrait. | `A:/ui/screens/SingleCameraScreen.kt:96-160`; `mobile/ios/project.yml:44-46` | Allow landscape, and add a tap-to-fullscreen view with an immersive mode. | M |
| UX-16 | P1 | Mobile alerts only arrive while the app is open, and Android never says so. | `A:/ui/screens/NotificationsScreen.kt:94`; `I:/Views/SettingsView.swift:50` | Say it now (S). Add push later (L, D7). | S / L |
| UX-17 | P1 | Mobile: cameras can't be edited or removed. | `I:/Engine/EngineStore.swift:93-99` (unused); `A:/ui/screens/SettingsScreen.kt:291-292` | Add Edit and Remove in the camera menu. | M |
| UX-18 | P1 | Mobile: features that are missing compared to desktop are not signposted, so users search for them. | `docs/mobile.md:42-49` | Add a "Not on mobile yet" cue where the feature would be. | S |
| UX-19 | P1 | iOS: when Local Network access is denied, the user gets a generic error. | `I:/Engine/Bridging.swift:93` | Detect the denial and link to iOS Settings with one sentence. | S |
| UX-20 | P1 | The cloud sync session is shared between profiles: a second profile (`CAMDECK_HOME`) on the same PC shows the first profile's signed-in account. | Seen live: a scratch profile on a release build opened signed in. The credential store is keyed globally, not per home. | Key the credential entry by home, or warn when two homes share it. Check this with the sync owner first; it is also a privacy issue. | S |

### P2

| ID | Sev | User impact | Evidence | Proposed fix | Effort |
|---|---|---|---|---|---|
| UX-21 | P2 | Removing a tile has no undo. | `ui/mod.rs:866-870`; `state.rs:2716-2733` | Show an Undo toast. | S |
| UX-22 | P2 | "Not in grid" is shown only by colour in the camera list. | `ui/shell.rs:782-794, 1010-1020, 1078` | Add an icon or a word. | M |
| UX-23 | P2 | The Defence button is cryptic and sits in the header. | `ui/shell.rs:483-498, 815-822` | Give it a clear label ("Alerts on/off") and a tooltip with its scope (D3). | M |
| UX-24 | P2 | Search has no clear button and Esc does nothing. | `ui/shell.rs:591-606, 800-806` | Add an x button and Esc to clear. | S |
| UX-25 | P2 | Camera list rows have no Rename, Edit or Remove. | `ui/shell.rs:728, 770, 1034` | Add a row context menu with these items. | M |
| UX-26 | P2 | Cameras that are configured but not on the grid show an "Assign camera" slot. The assign menu covers the next tile, and its items can't be invoked by assistive tech. | Shots 02 and 03; `ui/grid.rs:509, 878` | Auto-place new cameras. Anchor the menu inside the tile. Give the items the Invoke role. | M |
| UX-27 | P2 | An orange "PTZ unavailable" badge shows on cameras that never had PTZ. | Shots 05 and 46 | Show the badge only when PTZ was expected and failed. | S |
| UX-28 | P2 | The resolution badge shows the render height (121p, 304p), not the stream resolution. | Live; `ui/tile.rs:762` | Show the stream's height, or hide the badge. | S |
| UX-29 | P2 | Fullscreen has no visible exit; it appears only on hover. | Shot 06; `ui/fullscreen.rs:29` | Keep a small exit button visible for a few seconds after entering and on any input. Add a PTZ button. | M |
| UX-30 | P2 | The ffmpeg-missing tile is a dead end. | `ui/tile.rs:410-414` | Add a "How to fix" link or button. | S |
| UX-31 | P2 | Targets are 24–26 px: toast close, tile buttons, the eye toggle. | `ui/mod.rs:338`; `ui/theme.rs` `TOAST_CLOSE`; `ui/shell.rs:876` | Use a 32 px minimum hit area (keep the 24 px visual) (D4). | S |
| UX-32 | P2 | The tile action bar overflows narrow tiles. | `ui/pins.rs:54-58`; `ui/tile.rs:625-633` | Collapse it into a "..." menu below a set width. | M |
| UX-33 | P2 | There is no reduce-motion setting; fades, the waking bar and spinners always animate. | `ui/theme.rs:1097`; `ui/shell.rs:990`; `ui/fullscreen.rs:302`; `ui/tile.rs` ~1520-1581 | Follow the OS "Show animations" setting, plus an in-app switch. | S |
| UX-34 | P2 | There is no text-size or UI-scale setting, and 150% scale is untested. | `main.rs:245` | Add 100/125/150% steps (D6) and screenshot tests at 150%. | L |
| UX-35 | P2 | There is no keyboard shortcut sheet, and single-letter shortcuts fire by accident. | `actions/mod.rs:243-271` | Show the sheet on `?`, and require a modifier or focus for letter keys (D8). | M |
| UX-36 | P2 | The grid has no arrow-key navigation, and segmented controls ignore arrow keys. | `ui/grid.rs`; `ui/theme.rs:1713-1760`; `ui/settings.rs:609-624, 674-689` | Add roving focus with arrow keys and Home/End. Name the group. | M |
| UX-37 | P2 | Imports skipped once are asked about again on every start. Imports ask for the password once per camera. | `import.rs:412-418`; `app.rs:233-236` | Remember Skip. Offer "Use this password for all". | M |
| UX-38 | P2 | The playback day picker has no calendar and no marked days. The timeline can't zoom. The clip range is drag-only. | `ui/playback_header.rs:225-293`; `ui/playback.rs:29, 1199-1390` | Add a month calendar with dots on recorded days, wheel/pinch zoom, and typed start and end times. | L |
| UX-39 | P2 | Playback on a LAN camera shows "SD card" and "Cloud" chips that don't apply, and it pauses every live camera. | Shot 07; `ui/playback_header.rs:599-600` | Show only the sources that exist. Pause only that camera's live view. | M |
| UX-40 | P2 | The clip export dialog has no Browse button and its fields are unlabelled. | `ui/clip_export.rs:76-105` | Add Browse and labels. | S |
| UX-41 | P2 | Detection area: closing discards edits without asking. A read failure has no Retry. | `detection_area.rs:236-262, 327-338`; `ui/detection_area.rs:435-445` | Ask "Discard changes?" and add Retry. | S |
| UX-42 | P2 | Add camera: Delete has no Cancel. Clear password is instant. The test result is colour-only. Finish always says "Ready". | `ui/add_camera.rs:680-691, 1190-1204, 1779-1838, 1944-1983` | Add a confirm and an undo. Show an icon and words for the result. Make Finish reflect the real test result. | S |
| UX-43 | P2 | Add camera has no inline validation, shows raw brand keys (`ezviz-h8c`), and gives no network advice when a scan finds nothing. | Shot 41; `ui/add_camera.rs:187-218, 1306-1323, 1524-1539` | Validate fields as the user types. Show brand display names. Add tips (same Wi-Fi, camera powered on). | M |
| UX-44 | P2 | The Add camera intro says "needs no account and sends nothing outside your home network", while the same dialog offers vendor cloud bridges. | Shot 40; `en.rs:1202` | Reword: "LAN cameras need no account. Vendor bridges use the vendor's cloud." | S |
| UX-45 | P2 | After a snapshot or recording, the toast has no "Open folder". Recordings default to the snapshots folder. There is no "Open data folder" button. | `state.rs:155, 2935-2965`; Settings > Storage | Add "Open folder" on the toast, a separate recordings folder, and an "Open data folder" button. | M |
| UX-46 | P2 | The save-position dialog is unclear. Schedule Done and Cancel don't say what they save. | `ui/mod.rs:1365-1415`; `ui/preset_schedule.rs:1549-1585` | Rewrite the copy; name the buttons by their action. | S |
| UX-47 | P2 | The Bridges sign-in Submit button sits mid-card and its fields are unlabelled. Key facts are hover-only or show raw ids. The empty state "No bridges installed." is a dead end. | Shot 42; `ui/bridges.rs:437, 512-553, 713, 794-833` | Put the button at the bottom, add labels, show facts inline, and add "Install a bridge" to the empty state. | M |
| UX-48 | P2 | The sync approval card has two primary buttons. Deny has no confirm. Remove doesn't say it creates a new recovery code. The recovery code can only be copied. Quotas are never shown. | `ui/sync_settings.rs:681-903` | One primary button; confirm Deny; state the consequence; add Save/Print for the code; show usage (D2). | M |
| UX-49 | P2 | Settings: Apply rows sit on an instant-apply page. Storage Apply is primary even with no changes. The accent preview has fake Save/Cancel buttons. | `ui/settings.rs:258-298, 649-655, 747-760` | Apply instantly everywhere, or enable Apply only when something changed. Remove the fake buttons. | S |
| UX-50 | P2 | Settings: errors are colour-only. "Restart needed" is only in a tooltip. Disabled controls don't say why (for example the local detection rows). | `ui/settings.rs:300-308, 695-704, 1174-1185, 1306, 1409-1410` | Add an icon and a word, an inline "Restart to apply" note, and an inline reason. | S |
| UX-51 | P2 | Do-not-disturb times are four unnamed number fields. Notification sub-settings vanish when notifications are off. | `ui/settings.rs:777-797, 951-1089` | Use two labelled time pickers. Show the sub-settings disabled instead of hiding them. | M |
| UX-52 | P2 | Advanced is a catch-all tab. | `ui/settings.rs:1336-1427` | Move each item to the tab where users look for it (D9). | M |
| UX-53 | P2 | Updates live in three places, and About shows raw Markdown. The update dialog uses forced UPPERCASE, a link-styled Skip, and no progress. | `ui/about.rs:652-661, 742-752`; `ui/update_dialog.rs:96-239` | Use one update surface, render the notes, use sentence case, and show progress. | M |
| UX-54 | P2 | Gamepad sliders are unnamed, Reset has no confirm, and buttons swap silently. | `ui/pad_settings.rs:161-239`; `gamepad/mapping.rs:180-188` | Name the sliders, confirm Reset, and show a toast on a swap. | M |
| UX-55 | P2 | Fresh profile: autostart shows ON. Theme says "automatic" but the option is labelled "System". | Live, Settings > General | Default autostart to off, or ask on first run. Use one word for the theme option. | S |
| UX-56 | P2 | Vietnamese "preset" has three names, "Thu nhỏ" means three things, and the sync status words differ between en and vi. "Unavailable" and "Signed out" both read "Local mode". | `vi.rs:222, 244, 246, 1039, 1090, 1092, 1171, 1366-1383` | Pick one term each (D10) and split the two states. | S |
| UX-57 | P2 | Forced UPPERCASE, vi decimal separator, and UTC fallback for times. | `i18n/mod.rs:2103-2113, 2971-3011`; `ui/zoom.rs:157`; `ui/device_sheet.rs:61-63` | Use sentence case, a locale decimal comma, and local time. | S |
| UX-58 | P2 | REC, LAN and Cloud are hard-coded, and logic compares displayed labels. | `ui/tile.rs:21, 96-97, 771, 787-788, 916`; `ui/fullscreen.rs:451`; `ui/add_camera.rs:260, 279` | Use i18n keys, and compare enums, not strings. | S |
| UX-59 | P2 | Jargon on everyday screens: RTSP, ONVIF, sync keys, decoder names. | `en.rs` (many); `A:/ui/screens/SingleCameraScreen.kt:152-156` | Use plain words first, with the tech term in a subtitle. | M |
| UX-60 | P2 | Toasts cut off at 360 px (max 2 rows), and the map footer overflows. | `ui/toast.rs:327`; `ui/map2d.rs:555` | Let toasts wrap, and stack the footer. | M |
| UX-61 | P2 | Dark-theme text inputs have no visible boundary (1.23:1). The TextEdit focus is a 1 px line. | `ui/theme.rs:2398, 2412-2416` vs `paint_focus_ring` at `ui/theme.rs:988-997` | Use a 3:1 border and the standard focus ring. | S |
| UX-62 | P2 | Toggle on-tracks are below 3:1 (Blue dark 2.85, Violet 2.60, Amber light 2.15). Derived accents on accent_soft are 4.16–4.43. | `ui/theme.rs:476-535, 1060-1081, 3457-3459` | Darken or lighten the derived tones until the contrast test passes for every accent. | M |
| UX-63 | P2 | AccessKit tests are missing for update_dialog, toast, add_camera and fullscreen. | `tests/ui_accesskit.rs` | Add name, role and focus tests for each. | M |
| UX-64 | P2 | Mobile: the empty state flashes at launch. Refresh failures are silent and there is no pull-to-refresh. iOS start errors are a dead end. Android has no Retry when video ends. | `A:/ui/screens/CameraGridScreen.kt:67-68`; `A:/engine/EngineRepository.kt:50`; `I:/Views/CameraListView.swift:19`; `I:/Views/RootTabView.swift:8-16`; `A:/video/LiveVideo.kt:105-112` | Show a loading state, an error banner with Retry, and pull-to-refresh. | M |
| UX-65 | P2 | iOS PTZ may not stop when a touch is cancelled. The pad is hold-only. | `I:/Views/CameraDetailView.swift:239-247` | Send stop on cancel. Add tap-to-step. | S |
| UX-66 | P2 | Mobile: the grid is fixed at 2 columns, there is no Dynamic Type, the iOS badge has low contrast in light mode, and iOS unread state is hidden. | `I:/Views/StateBadge.swift:17`; `I:/Views/NotificationsView.swift:79-80` | Use an adaptive grid, scalable fonts, a darker badge, and an unread dot. | M |
| UX-67 | P2 | Mobile: notifications can't be opened, and the add-camera form fields are poorly typed. | `A:/ui/screens/AddCameraScreen.kt:368-369`; `I:/Views/AddCameraView.swift:150` | Open the camera at the event time. Set keyboard types and autofill hints. | M |
| UX-68 | P2 | Mobile: there are no UI or screenshot tests in CI. | `.github/workflows/mobile.yml`, `ios.yml` | Add Compose and XCUITest smoke tests with screenshots. | M |

### P3

| ID | Sev | User impact | Evidence | Proposed fix | Effort |
|---|---|---|---|---|---|
| UX-69 | P3 | Double-clicking an empty slot goes fullscreen. | `ui/grid.rs:481-483` | Ignore it on empty slots. | S |
| UX-70 | P3 | Tiles: the caption is legible only through a halo, there is no waiting spinner, and `retry_line` uses legacy tokens. | `ui/tile.rs:522-524, 1391, 1431, 1440-1448` | Use a scrim and a spinner, and move to tokens. | S |
| UX-71 | P3 | Idle repaints: fullscreen every 500 ms, cards mode every 3 s. Fade timings drift between shell and tile. | `ui/fullscreen.rs:314`; `ui/shell.rs:807, 985`; `ui/side_cards.rs:25`; `ui/tile.rs:813` | Repaint only on change; share one fade constant. | S |
| UX-72 | P3 | The empty-state card has a fixed height, and there are no first-run tips. | `ui/mod.rs:1169-1172` | Size it to content, and add a 3-step tip strip. | M |
| UX-73 | P3 | The tray menu is minimal and shows no status. | `tray.rs:117-134, 401` | Add a status line, Defence, Snapshot all and Open Settings. | M |
| UX-74 | P3 | The Notification centre empty state gives no guidance, and the filter is labelled "Camera". | Shot 43; `ui/notifications.rs:1179-1191, 1309-1319`; `en.rs:690` | Say what will appear and how to turn alerts on. Label the filter "All cameras". | S |
| UX-75 | P3 | Settings headings are not exposed as headings. About has two link styles and odd heading levels. | `ui/settings.rs:495-500`; `ui/about.rs:147, 586-646` | Set the heading role and use one link widget. | S |
| UX-76 | P3 | The shortcut reset confirm is Primary (should be Danger), and the reserved-key note has no icon. Regenerate token is the same. | `ui/shortcut_settings.rs:306, 323-326`; `ui/mcp_connect.rs:554-555` | Use DangerSolid and add an icon. | S |
| UX-77 | P3 | "Turn off cloud sync completely" is a negative switch. | `ui/sync_settings.rs:243-252` | Rename to "Cloud sync" (on/off). | S |
| UX-78 | P3 | Talk is hold-only. The map help line is unclear, and the map is a sketch only. | `ui/talk.rs:23-31`; `ui/map2d.rs` | Add a tap-to-toggle mode, and reword the help. | M |
| UX-79 | P3 | Danger, error and recording share one red. | `ui/theme.rs` | Keep it, but always pair the red with an icon. | S |
| UX-80 | P3 | Vietnamese "4 trên 4 đang xem" is awkward. Diacritic style mixes xoá and xóa, and "click" verbs are mixed. | Shot 21; `vi.rs` | Use "Đang xem 4/4", one diacritic style, and one click verb (D10). | S |
| UX-81 | P3 | English dates use DD/MM, and nodes carry no language hint. | `i18n/mod.rs` | Use the locale date format, and set the AccessKit language. | S |
| UX-82 | P3 | Mobile polish: cloud sign-in help, no in-app language or theme setting, small iOS Remove button, Remove doesn't name the account, iOS snapshot uses an alert, Android transitions are off, the licences screen, "1 cameras", and the missing-camera page. | `A:/ui/PeeperRoot.kt:132-135`; iOS `Localizable.strings:150` | Fix each one in the mobile lane. | M |
| UX-83 | P3 | The Android accent (#9AB8EF / #3570DE) differs from the desktop accent (#5B9BFF / #1A5FCC). iOS forms skip the Hearth style. | `A:/ui/theme/Theme.kt:58, 76-78` | Use one token source (D11). | S |

---

## What to keep

These parts already meet the bar. Fix lanes should copy them, not replace them.

- The Add camera wizard structure: steps, Back/Next, and a test before save.
- The `confirm()` danger pattern in `ui/sync_settings.rs:951-991`.
- Plain-language error models: `SyncErrorNetwork`, `SyncErrorBadRecoveryCode`, `AuthFailedDetail`, `UpdateErrOffline`.
- Tile states that pair an icon with a word.
- Toasts, the Playback empty state, the About page, and the Local mode copy.
- The Shortcuts page's live regions, MCP token masking, and the Google sign-in button.
- Full vi/en parity, and the light theme.

## Reference-app principles (not their look)

- **Ring / Nest**: every error says what happened and what to try next. Setup is guided, with a test at each step.
- **UniFi Protect**: the timeline zooms with the wheel or a pinch. The calendar marks the days that have recordings.
- **Synology Surveillance Station**: export has a Browse button and a clear range. Settings can be searched.
- **Blue Iris**: deleting a preset that something else uses asks first and names the user of it.
- **Apple Home**: common actions are one tap from the tile. Fullscreen is the default way to look at a camera on a phone.
- **Windows 11 Settings**: search across all pages; changes apply instantly; there are no Apply buttons.
- **Every mobile camera app**: fullscreen landscape view, and push alerts while the app is closed.

---

## Fix lanes

Each lane owns a disjoint set of files, so the lanes can run in parallel without merge conflicts.

**Shared i18n rule.** New keys go in a lane-marked block at the end of `i18n/mod.rs`, `en.rs`
and `vi.rs`, for example `// --- lane 2 ---`. Only lane 4 edits existing strings. Merge lane 4
last, and rebase the other lanes' blocks onto it if a key was renamed.

### Lane 1: shell, grid, tile and fullscreen (a11y and small windows)

UX-02, 03, 21 (UI side), 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 35, 36 (grid part), 60 (toast), 69, 70, 71, 72, 73.

Files: `ui/shell.rs`, `ui/mod.rs`, `ui/grid.rs`, `ui/tile.rs`, `ui/pins.rs`, `ui/fullscreen.rs`,
`ui/side_cards.rs`, `ui/titlebar.rs`, `ui/toast.rs`, `main.rs`, `tray.rs`, `actions/mod.rs`,
`gamepad/mapping.rs`.

The tile-remove undo needs one state hook. Lane 1 calls an API that lane 2 adds to `state.rs`.

### Lane 2: camera tasks and safe destructive actions

UX-04, 05, 06 (clip and import side), 07, 21 (state hook), 37, 38, 39, 40, 41, 42, 43, 45, 46, 78.

Files: `ui/ptz.rs`, `composition/ptz_fallback.rs`, `ui/add_camera.rs`, `ui/import.rs`, `import.rs`,
`clip.rs`, `ui/playback.rs`, `ui/playback_header.rs`, `ui/clip_export.rs`, `ui/detection_area.rs`,
`detection_area.rs`, `ui/preset_schedule.rs`, `ui/talk.rs`, `ui/map2d.rs`, `state.rs`.

### Lane 3: Settings, Bridges, Notifications, MCP, sync, update, and the popup screen-reader path

UX-01, 06 (settings helper), 08, 10, 11, 12, 13, 14, 20, 47, 48, 49, 50, 51, 52, 53, 54 (settings part), 55, 74, 75, 76, 77.

Files: `ui/settings.rs`, `ui/settings/`, `ui/sync_settings.rs`, `ui/bridges.rs`, `ui/side_bridges.rs`,
`ui/notifications.rs`, `ui/mcp_connect.rs`, `ui/update_dialog.rs`, `ui/about.rs`, `ui/pad_settings.rs`,
`ui/shortcut_settings.rs`, `ui/modal.rs`, `popup_owner.rs`.

UX-01 is the largest item. It can be split into its own sub-lane, which owns only `ui/modal.rs`
and `popup_owner.rs`. UX-20 touches the credential store; check it with the sync owner before
starting.

### Lane 4: copy, i18n and theme contrast

UX-09, 36 (segmented controls), 44, 56, 57, 58, 59, 61, 62, 63, 79, 80, 81.

Files: `i18n/mod.rs`, `i18n/en.rs`, `i18n/vi.rs`, `ui/theme.rs`, `composition/mod.rs` (error
mapping), `tests/ui_accesskit.rs`.

### Lane 5: mobile

UX-15, 16, 17, 18, 19, 64, 65, 66, 67, 68, 82, 83, and the mobile part of UX-59.

Files: `mobile/android/**`, `mobile/ios/**`, `.github/workflows/mobile.yml`, `.github/workflows/ios.yml`.

---

## Owner decisions

These need your answer before the matching fix starts. Each one is a plain question.

- **D1. Saving to C:.** Today Peeper refuses to save snapshots, clips or imports on drive C:.
  Many laptops have only C:. Should we warn and allow it, or keep the block? (UX-06)
- **D2. Cloud sync release.** Is sync released to users yet?
  - If not, we hide "Keys only" and "Sync now" for now.
  - If it is: should users see their storage quota? (UX-14, UX-48)
- **D3. Defence button.** Should "Defence" (turning alerts on and off for all cameras) stay in
  the header, and may we rename it to plain words such as "Alerts on/off"? (UX-23)
- **D4. Touch target size.** May we raise the minimum click area from 24–26 px to 32 px?
  Icons stay the same size; only the clickable area grows. (UX-31)
- **D5. AI assistants (MCP).** Should this page show only after "Developer options" is turned
  on, and should turning on "Let AI control cameras" always ask for confirmation? (UX-12)
- **D6. Text size.** Do you want a text-size setting (100 / 125 / 150%)? It is a larger job,
  because every screen must be checked at 150%. (UX-34)
- **D7. Mobile alerts.** Should mobile get real push alerts while the app is closed? This needs a
  push service and is a large job. Until then, we say clearly that alerts only arrive while the
  app is open. (UX-16)
- **D8. Single-letter shortcuts.** Keys like F or S act instantly and can fire by accident. Keep
  them, require Ctrl, or make them configurable and off by default? (UX-35)
- **D9. Advanced tab.** May we move items out of Advanced into the tabs where people expect them? (UX-52)
- **D10. Vietnamese wording.** Pick one of each:
  - The word for "preset" (today: "Vị trí đặt sẵn", "điểm đặt" and "preset").
  - "Cloud" or "Đám mây".
  - The xoá or xóa spelling style.
  - "Nhấn" or "Bấm".
  - Sentence case or capitals for buttons. (UX-56, UX-80)
- **D11. One accent colour.** May Android and iOS use the desktop accent colours? (UX-83)
- **D12. Mobile scope.** Which desktop features come to mobile next: fullscreen and landscape,
  editing cameras, playback, presets, or talk? Which should show a "Not on mobile yet" cue? (UX-15, UX-17, UX-18)
- **D13. Popups and screen readers.** Fixing UX-01 means either a separate accessibility layer
  per popup window (cleaner, larger) or showing popups inside the main window when a screen
  reader is on (faster, but two code paths). Which do you prefer? (UX-01)
- **D14. Tile-remove undo.** Is an Undo toast enough, or do you also want a confirm? (UX-21)

### Owner answers (2026-12-09)

The owner accepted the proposed answer to every decision:

- D1: warn about drive C:, but allow saving there.
- D2: sync has shipped (0.5.31), so show a simple "storage used" line.
- D3: keep the button in the header and rename it to "Alerts: On/Off".
- D4: minimum click area 32 px.
- D5: MCP moves to an "AI assistants" section under Advanced; turning on control always asks for confirmation.
- D6: text size 100/125/150% in a later lane.
- D7: no push alerts yet; say plainly that alerts arrive only while the app is open.
- D8: keep single-letter shortcuts, ignore them while typing, and add a switch in Settings to turn them off.
- D9: tidy the Advanced tab.
- D10: "Vị trí đặt sẵn", "Đám mây", "xóa", "Bấm", sentence case.
- D11: Android and iOS use the desktop accent colours.
- D12: on mobile, fullscreen and landscape come first, then camera editing; everything else shows "Chưa có trên điện thoại".
- D13: each popup window gets its own accessibility layer (one clean code path).
- D14: removing a tile only needs an Undo toast.
