# Peeper user guide

After reading this guide you can add your cameras to Peeper, watch them in a grid, control
them, review recordings and tune the app.

> **Status:** Peeper is under construction (version 0.4.0). What a camera offers depends on
> its brand and bridge. Peeper shows a control only when the camera reports the matching
> capability, so a button you read about here may be missing for your camera.

Labels in this guide are the English UI strings. Peeper starts in Vietnamese by default;
switch to English under [Settings](#settings).

## Contents

- [Getting started](#getting-started)
- [Add a LAN camera](#add-a-lan-camera)
- [Sign in to a cloud account](#sign-in-to-a-cloud-account)
- [Peeper account and sync](#peeper-account-and-sync)
  - [Local mode (no account)](#local-mode-no-account)
  - [Sign in and sync](#sign-in-and-sync)
  - [What syncs](#what-syncs)
  - [How syncing runs](#how-syncing-runs)
  - [Status and notices](#status-and-notices)
  - [If a sync fails](#if-a-sync-fails)
  - [Keys and devices](#keys-and-devices)
- [Import from EZVIZ Studio](#import-from-ezviz-studio)
- [The grid](#the-grid)
- [Pan, tilt, zoom and presets](#pan-tilt-zoom-and-presets)
- [Snapshots and recording](#snapshots-and-recording)
- [Playback and clips](#playback-and-clips)
- [Audio and push-to-talk](#audio-and-push-to-talk)
- [Quick controls](#quick-controls)
- [Pin actions to the hover bar](#pin-actions-to-the-hover-bar)
- [Detection area](#detection-area)
- [Device sheet](#device-sheet)
- [Notifications](#notifications)
- [Gamepad](#gamepad)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Local detection](#local-detection)
  - [Tracking story](#tracking-story)
- [Eco mode](#eco-mode)
- [Tray icon](#tray-icon)
- [AI agents (MCP)](#ai-agents-mcp)
- [Phone apps (preview)](#phone-apps-preview)
- [Settings](#settings)
  - [Search settings](#search-settings)
  - [Screen readers](#screen-readers)
  - [Map](#map)
- [About and updates](#about-and-updates)
- [Where Peeper keeps your data](#where-peeper-keeps-your-data)
- [Troubleshooting](#troubleshooting)

## Getting started

1. Install and start Peeper. See the [README](../README.md#quick-start) and
   [release.md](release.md).
2. The first window is empty and says **No cameras yet**: "Add a LAN camera, import from
   EZVIZ Studio, or sign in to view cloud cameras."
3. Pick one of the ways to add cameras:
   - **Add camera** for a camera on your network (RTSP/ONVIF). See
     [Add a LAN camera](#add-a-lan-camera). To bring over cameras from an existing EZVIZ
     Studio profile, choose **Import from EZVIZ Studio** inside **Add camera**.
   - **Accounts & bridges** to sign in to EZVIZ or Imou and list the cameras of your account.
     See [Sign in to a cloud account](#sign-in-to-a-cloud-account).

The toolbar also holds **Cameras** (toggle the camera list), **Settings** and the
notification bell.

## Add a LAN camera

Use this for any camera that serves RTSP video on your network, including EZVIZ, Imou and
Dahua cameras with LAN RTSP enabled.

1. Click **Add camera**. The 3-step wizard opens on **Choose method**:
   - **Scan my network** (recommended default) discovers ONVIF/WS-Discovery cameras on your Wi-Fi/LAN.
   - **Enter manually** lets you type an IP address or RTSP details directly.
   - **Through a vendor bridge** opens **Accounts & bridges** for cloud-only cameras.
   - **Import from EZVIZ Studio** opens the EZVIZ Studio profile importer.
2. Click **Continue** to move to **Connect**:
   - With **Scan my network**, Peeper scans automatically (**Rescan** runs it again) and lists
     discovered cameras as selectable rows. Pick one to pre-fill the host, ONVIF port, brand and
     name.
   - Check or enter **IP address**, **Brand** (**EZVIZ**, **Imou/Dahua** or **Generic**),
     **Username**, and **Password** (optional; use the eye button to show or hide what you type).
   - Click **Test** to check the connection (**Testing connection…**, then **Connected.** with a
     short summary or **Connection failed:** with the reason).
3. Click **Continue** to move to **Finish**, review the summary, enter a clear **Name** for the
   tile (for example "Front door"), and click **Add camera**.

### Which password does the camera need?

| Brand | Password |
|-------|----------|
| EZVIZ | The 6-character verification code printed on the camera label, or the custom code you set in the EZVIZ app. Turn on RTSP for the camera in the EZVIZ app first (LAN live view). |
| Imou / Dahua | The Safety Code on the camera label, or your custom device password. |
| Generic | The camera's RTSP password, if it has one. Enter the RTSP path from your camera manual under **Advanced**. |

The password is optional when you add the camera. If a stream needs one, the tile asks for
it later. Peeper stores it in Windows Credential Manager, never in a file. See
[SECURITY.md](../SECURITY.md).

### Advanced fields

Open **Advanced** to change **Username**, **RTSP port**, **ONVIF port**, **Main path** and
**Sub path**. The brand presets fill these in for you:

| Preset | Main path | Sub path | User name |
|--------|-----------|----------|-----------|
| EZVIZ | `/Streaming/Channels/101` | `/Streaming/Channels/102` | `admin` |
| Imou/Dahua | `/cam/realmonitor?channel=1&subtype=0` | `/cam/realmonitor?channel=1&subtype=1` | `admin` |
| Generic | you enter it | you enter it | you enter it |

The main stream is used in fullscreen and 1-tile layouts. The sub stream is used for the
smaller tiles of larger grids. A camera's **Live quality** (**Smooth** or **HD**) overrides this.

### Edit or remove a camera

Open **Manage saved LAN cameras** at the bottom of Step 1 in the Add camera wizard to edit or
delete an existing LAN camera. **Delete** asks "Delete (camera name)?" right under the button; **Cancel** is
selected first, so Enter keeps the camera. Use **Clear password** inside **Edit camera** to delete its
saved password; it asks first too, because the password cannot be restored. To take a camera off the
grid without deleting it, use **Remove from grid** on its tile.

After an import, every camera waits for a password. While you edit one of them, tick **Also use this
password for the other cameras that need one** to save the same password for all of them at once.

When a scan finds nothing, the list shows what to check: same network, camera powered on, ONVIF
turned on, no VPN. After **Test**, the result shows a check or warning icon with words, and the Finish
step shows the same result.

### Form errors

| Message | Fix |
|---------|-----|
| Enter a camera name. | Fill in **Name**. |
| Enter an IP address or host. | Fill in **IP address**. |
| Invalid address. Enter only an IP or hostname. | Remove `rtsp://`, paths and ports. |
| Port must be 1-65535. | Fix **RTSP port** or **ONVIF port**. |
| Could not save password. Check Windows Credential Manager. | See [Troubleshooting](#troubleshooting). |

## Sign in to a cloud account

Cloud cameras come through bridges. A bridge is a small helper program that talks to one
brand's cloud. Peeper ships two: **EZVIZ**, and **Imou** (which also serves Dahua and
Lechange accounts).

1. Click **Accounts & bridges**. The helper text reads "Enable a bridge and sign in for
   cloud cameras."
2. Find the bridge. Its state reads **Running** once started. Click **Connect** if it is
   **Stopped**.
3. Click **Sign in** (or **Sign in to {brand}** from the empty state) and complete the form.

If no bridge is installed, the list says "No bridges installed." Click **Install a bridge** to
open the documentation, which explains how to add one.

The sign-in form is supplied by the bridge. Each field has a visible label, and **Cancel** and
**Submit** sit at the bottom. Press Enter in a field to submit. At the time of writing the field
labels are Vietnamese, because the bridges ship fixed text.

### EZVIZ

1. Enter your EZVIZ **email or phone number** (`Email hoặc số điện thoại`), your password
   (`Mật khẩu`) and, if you know it, your region (`Khu vực`). Leave the region empty if you
   are not sure.
2. If EZVIZ asks for a picture code, a **Verification image** appears with a field for the
   characters (`Nhập mã trong ảnh`). Type them and submit. Click **New code** to get another
   picture, or submit the field empty. If the image cannot be shown you see **Could not
   display image. Click New code.**
3. If EZVIZ asks for a second factor, enter the code it sends by SMS or email
   (`Mã xác minh (SMS/email)`).
4. A toast says **Signed in to ezviz.**

Peeper stores the session tokens in Windows Credential Manager. With **Sync camera passwords**
on, it also keeps the EZVIZ account, password and region there, so your other devices sign in
by themselves (ADR-0083); EZVIZ may ask that device for one code. If the session expires you see
**Sign-in session expired. Please start again.** Sign in again.

### Imou, Dahua and Lechange

The Imou bridge signs in with the **App ID** and **App Secret** of an app you created in the
Imou open platform. Enter both and submit. The App Secret is held in Windows Credential
Manager. With **Sync camera passwords** on, the App ID and App Secret also sync to your other
devices.

### Cloud camera list

After sign-in, the dialog lists the account's cameras:

- **Online** or **Offline** shows reachability.
- **PTZ** marks cameras that can pan and tilt through the cloud.
- **Add** (tooltip **Add to grid**) puts the camera on the grid. **In grid** means it is
  already there.
- `Linked: "<name>"` means the cloud camera is the same device as a LAN camera you already
  added. Peeper then uses the LAN video and the cloud only for PTZ when needed ("Uses LAN
  video; cloud PTZ when needed."). Peeper matches the two by serial number.

Use **Sign out** to forget the account and delete its stored credentials. It asks first: "Sign
out of this account? You will need to sign in again to use its cameras." **Disconnect** stops
the bridge but keeps the credentials.

### Bridge states

| State | Meaning |
|-------|---------|
| **Stopped** | The bridge is not running. Click **Connect**. |
| **Starting** | The bridge is starting. |
| **Running** | The bridge is running. Its cloud tiles open once the saved accounts have signed in (up to 20 s). |
| **Incompatible** | The bridge speaks a protocol version Peeper does not support. Reinstall a matching build. |
| **Crashed** | The bridge exited unexpectedly. |
| **Retry in {s} s** | Peeper restarts the bridge after a delay: 2, 5, 15 and 30 seconds, then every minute. |
| **Disabled** | "Disabled after repeated errors." After 5 crashes in 10 minutes Peeper stops restarting the bridge. The card shows the log path as text. Fix the cause, then click **Connect**. |

A crashing bridge never takes the app down. Other cameras keep playing.

### Providers in the rail

The left rail shows one button for each place your cameras come from: **LAN / ONVIF** (when
you have LAN cameras) and every enabled bridge, such as EZVIZ or Imou. The buttons sit under
**All cameras**. Each button shows the brand mark (a video icon for LAN, the first letter for a
bridge) with a small status badge at its bottom-right corner. A number badge at the top-right
counts the unread alarms from that provider's cameras. Hover a button for its name, status and
camera count.

The badge pairs a colour with a shape, so you can read it without colour:

| Status | Badge | Meaning |
|--------|-------|---------|
| **Connected** | Dot | The bridge is running, or at least one LAN camera is playing. |
| **Connecting** | Ring | The bridge is starting or waiting to retry, or LAN cameras are connecting. |
| **Error** | Alert mark | The bridge crashed or is incompatible, or no LAN camera can play. |
| **Disabled after repeated errors** | Dash | The bridge kept failing, so Peeper stopped it. Turn it back on in **Accounts & bridges**. |
| **Not installed** | Alert mark | The bridge is turned on but its files are missing. Install it from **Accounts & bridges**. |
| **Signed out** | Dash | The bridge needs an account and none is saved. |
| **Not playing** | Dash | Every LAN camera is closed or paused. |

- **Filter the camera list.** Click a provider (or focus it with Tab and press Enter) to show
  only its cameras in the list. A bar on the button's left edge marks the active provider, and
  the list says **Showing {name}** with a **Show all** link. If the sidebar is folded, the
  click opens it. Click the provider again, click **Show all**, or click **All cameras** in the
  rail to see every camera. The filter changes the list only: it does not change the grid.
  Peeper does not save the filter, and it clears itself if the provider goes away.
- **Right-click menu.** Right-click a provider, or press Shift+F10 (or the context-menu key)
  while it has the focus, for:
  - **Reconnect** restarts a bridge. On LAN / ONVIF it retries only the cameras that failed
    or went offline, not the ones you closed or paused.
  - **Open settings** opens **Settings > Accounts & bridges** on that bridge's card. For
    LAN / ONVIF it opens the page.
  - **Sign out** appears for a bridge with a signed-in account. It asks first: the menu turns
    into **Yes, sign out of {name}** and **Cancel**, so one stray click does not drop your
    account.
- **Many providers.** If there are more providers than fit in the rail, the last button reads
  **+N**. Click it to pick a hidden provider from a list with each status in words.

The camera list no longer shows bridge rows under the cameras.

## Peeper account and sync

> **Local mode is the default.** You do not need an account to use Peeper. Without one, Peeper
> runs in **Local mode**: every feature works, and everything stays on this PC. Sign-in works only
> in a build that was set up with a sync service; in other builds, **Settings > Accounts &
> bridges > Peeper account** shows "Local mode" and no sign-in button. When you do sign in, your
> cameras and some settings sync between your PCs, end to end encrypted. Camera passwords and
> cloud sign-ins sync only with **Sync camera passwords** on (see [What syncs](#what-syncs)).

An account is optional. If you want one, signing in is the only step you must take. There is no
password to make and no passphrase: you sign in with Google, and Peeper makes the encryption keys
and keeps them in the Windows secret store.

### Local mode (no account)

Local mode is how Peeper works until you sign in, and how it works again after you sign out. It is
the default and it has every feature: cameras, grid, PTZ, recording, alarms, areas and settings.
Nothing is lost by staying in it.

- **No traffic.** In Local mode Peeper sends nothing to the sync service. With no saved session it
  does not even contact it at start.
- **See it.** **Settings > Accounts & bridges > Peeper account** says "Local mode", and the title-bar
  status reads "Local mode". **Sign in with Google** is a quiet option below it, in builds that
  have a sync service.
- **The Cloud sync switch.** While you are signed out, **Cloud sync** is a plain on and off
  switch. It is on by default. Turn it off to make Local mode permanent on this PC: the sign-in
  button disappears, Peeper never calls the sync service, and at start it does not try to
  restore an old session. The hint reads "Turn off to hide sign-in and never contact the sync
  service. Everything stays on this PC." Turn the switch on again to bring sign-in back; a
  session saved before is restored then. The switch is not offered while you are signed in: sign
  out first.
- **Sign out.** **Sign out** asks you to confirm. Your cameras and settings stay as they are. The
  box **Also forget sync data on this device** is not ticked by default; tick it to also delete the
  device id and the sync keys that Peeper saved on this PC. Choose **Cancel** and nothing changes.
  Signing out without the box keeps the keys, so signing in again on this PC needs no new approval.
- **Forget sync data while signed out.** In Local mode, **Forget sync data on this device**
  deletes the sync keys, the device id and the sync record that Peeper saved on this PC, for example
  after a sign-out without the box. It asks you to confirm, works with cloud sync turned off, and
  sends nothing.
- **Phones.** The Android and iOS apps have no account and no sync yet. They are always in Local
  mode.

### Sign in and sync

After this section you are signed in, your keys are ready, and your cameras and settings follow
your account to every PC where you sign in.

1. Open **Settings > Accounts & bridges**. In **Peeper account**, click **Sign in with Google**.
   The hint under the button says "Opens your browser. Peeper never sees your Google password."
2. Your browser opens on a Google page. Choose your Google account and allow access to your name
   and e-mail address. Peeper asks for nothing else.
3. The browser shows a page that says you can close the tab. Close it and come back to Peeper.
   While you wait, Peeper says "Finish signing in in your browser, then come back here." Click
   **Cancel sign-in** to stop. Peeper also stops waiting by itself after 3 minutes.
4. Peeper shows **Signed in as** your e-mail address, and gets the keys ready (see
   [Keys and devices](#keys-and-devices)). On your first device this shows a recovery code once; on
   a new PC it asks you to approve it from a device you already use.
5. Under **Stored in your account**, Peeper shows how many cameras, cloud accounts and settings
   your account already holds.
6. Once the keys are ready, Peeper syncs by itself (see [How syncing runs](#how-syncing-runs)).
   From then on Peeper also signs you in again when it starts, with no click.

Click **Sign out** to return to [Local mode](#local-mode-no-account). Peeper asks you to confirm.
Your cameras and settings stay as they are. Signing out stops syncing and also ends the session at
the sync service, if there is a connection. Peeper keeps what it needs to resume, so signing in
again does not duplicate your cameras. Tick **Also forget sync data on this device** to delete the
saved sync keys, the device id and the sync record of this PC as well.

Your account has a storage limit. When it is full, a new PC cannot join it: approving the new PC
is refused until you make room, by removing a device you no longer use.

If something goes wrong:

- **There is no sign-in button; Peeper says "Local mode".** Either this build has no sync service
  (install a build from the project releases that has one), or **Cloud sync**
  is off (turn it on in the same group).
- **The browser page says the sign-in failed, or nothing happens.** Click **Cancel sign-in** and try
  again. Check that your PC can open the sign-in page in the browser.
- **Peeper signed you out after a while.** The sync service refused to renew your session, for
  example because you removed Peeper's access in your Google account. Sign in again.
- **Peeper says there is no connection.** The service is unreachable or paused. Your cameras and
  settings keep working from this PC.

The whole page works from the keyboard: Tab moves between the buttons, and a screen reader reads
the state when it changes and reads errors at once.

### What syncs

Peeper syncs two kinds of data between the PCs that are signed in to your account.

- **Cameras.** The id, name, provider, preset and group. The address syncs too, inside the
  encrypted package: host, RTSP port, ONVIF port, user name, and the main and sub stream paths.
- **Preferences.** Language, theme, accent colour, list mode and preset view mode. Notification
  kinds, the kinds you turned off and the Do-not-disturb schedule. Detection frame rate, motion
  sensitivity, notify and highlight border.

This is the first version, so some things stay on each PC:

- **Camera passwords sync only with Sync camera passwords on** (Settings > Accounts & bridges,
  on by default, per PC). A password reaches a camera only if its host, ports and user name match.
  On an Easy account the sync operator could read synced passwords; Strict keeps them end to end
  encrypted. With the switch off, a camera that arrives on a new PC asks for its password there.
  If another PC changes a camera's host, ports or user name, this
  PC deletes the password it stored for that camera and asks for it again, so the old password is
  never sent to the new address.
- **Cloud accounts sync only with Sync camera passwords on.** The EZVIZ account, password and
  region and the Imou App ID and App Secret sync end to end encrypted, and a new device signs in
  to each cloud account once by itself. If the vendor asks for a code there, the bridges dialog
  opens. Session tokens, SMS codes and CAPTCHA answers never sync: each device keeps
  its own session. On an Easy account the sync operator could read these passwords too.
- **LAN cameras on another network** need Tailscale or a VPN to that network. Peeper has no
  relay.
- **Account keys.** The sign-in session, device keys, the keyring and the recovery code stay on
  the PC.
- **This PC's own setup.** Local paths, window state and layout, the decoder and GPU choices,
  detection hardware settings, per-device switches, per-camera extras and the MCP settings.

When you sign in on a second PC for the first time, Peeper matches your cameras by id, or by
provider, host and port, so nothing is added twice.

When the same item is edited on two PCs, the newest edit wins for that item. Two edits to
different fields of one camera keep only the newer one.

Peeper logs only how many items moved, never their content.

### How syncing runs

A round of syncing runs by itself every 5 minutes, and about 10 seconds after you change something
that syncs. In a round, Peeper checks your session, fetches what is new and applies it, then
sends your own changes. Changes from another PC show up as if you had made them here: tiles,
layout and the saved settings update at once.

To sync right away, click **Sync now**. Local mode and a **Cloud sync** switch that is off never
run a round.

If this PC is offline, Peeper tries again by itself after 30 seconds, then waits longer each time,
up to 15 minutes. Your edits wait in a queue and are not lost. Any other error stops the automatic
rounds until you click **Try again**.

### Status and notices

The state shows as an icon and a word on **Settings > Accounts & bridges > Peeper account**:

| State | What it means |
|-------|---------------|
| **Signing in…** | Peeper is signing you in. |
| **Syncing…** | A round is running. |
| **Up to date** | The last round worked. A line under it reads "Last synced" and a time, for example "Last synced 3 hours ago". |
| **Offline. Peeper will try again by itself.** | This PC cannot reach the sync service. Your cameras and settings keep working. |
| **Needs your attention** | Peeper needs a key step first (see [Keys and devices](#keys-and-devices)). A line under it says why and what ends it (see below). |
| **Sync failed** | A round failed. The notice says why. Click **Try again**, which takes the place of **Sync now**. |

Under **Needs your attention**, one sentence says why nothing syncs yet:

- After a new recovery code: "Nothing syncs yet. Save your new recovery code below, then press I
  saved it."
- While this PC waits for approval: "Nothing syncs yet because this PC is not approved. Approve it
  on a device that is already signed in, or use your recovery code below." A **Check for
  approval** button asks the other device's answer again.

A small icon next to the app name in the title bar shows the same while you are signed in, with a
different shape for each state. **Offline** shows in a warning colour. Hover the icon to read the
state.

These notices can appear under the status:

- A plain hint: "{n} edits were made on two devices at once; Peeper kept the newest." Nothing to
  do. It tells you that some edits were replaced by newer ones from another PC.
- A plain hint: "{n} cameras on this PC wait for their password. Peeper does not sync camera
  passwords, so each PC asks once." The count is the cameras on this PC that have no password yet.
  It goes down as you type each password, and the hint goes away at zero.
- A red notice: "{n} records could not be opened on this PC." with the hint "This PC may be
  missing an older key: sign in again, or approve this PC from the first PC. Records from a newer
  Peeper open after an update."
- A red notice: "{n} items on this PC hold a text too long to sync. Shorten it; Peeper syncs the
  rest." Peeper skips these items and syncs the rest.

If synced cameras still show no picture on this PC, see
[Cameras do not play on a second PC](sync-setup.md#cameras-do-not-play-on-a-second-pc).

### If a sync fails

Click **Try again** after you have done what the notice says.

| What you see | What to do |
|--------------|------------|
| Your sync storage is full. Remove cameras you no longer use, then try again. | Your account has a storage limit. Remove cameras you do not need, then click **Try again**. |
| The sync service refused this change. Update Peeper, then try again. | Install the latest Peeper on this PC, then click **Try again**. |
| This PC's clock looks wrong. Set the date and time, then try again. | Peeper met an edit stamped more than a day in the future. Check the date, time and time zone on this PC and on your other PCs, then click **Try again**. |
| Peeper could not save its sync state on this PC. Check free disk space, then try again. | Free some space on the drive that holds Peeper's data, then click **Try again**. |
| Peeper could not reach the sync service. Check your connection and try again. | Check your connection. Peeper also retries by itself. |
| The synced data could not be unlocked on this PC. | Finish the key step in [Keys and devices](#keys-and-devices). |

### If sign-in fails

When sign-in fails, or a sync round cannot reach the service, the error under
**Settings > Accounts & bridges** ends with a short code, for example "Peeper could not reach
the sync service. Check your connection and try again. (code: browser_launch)". The same code
is in the log.

The log is in `<install dir>\data\logs\`. For a default install that is
`%LOCALAPPDATA%\Programs\Peeper\data\logs\`. There is one file per day, named
`camdeck.YYYY-MM-DD.log`, and Peeper keeps the last 7 days. Each sign-in step writes one line
with the target `sync`. Peeper never writes web addresses, sign-in codes, tokens, e-mail
addresses, account ids, recovery codes or camera data to these lines.

| Code | Meaning |
|------|---------|
| `random_source` | Windows could not give Peeper random bytes for the sign-in. Restart the PC. |
| `listener_bind` | Peeper could not open a local port for the browser to answer on. A firewall or security tool may block it. |
| `browser_launch` | Windows could not open the default browser. Set a default browser and try again. The log line has the number Windows returned (for example 31: no browser is set for web links). |
| `timeout` | The browser did not come back within the time limit. Sign in again and finish in the browser. |
| `cancelled` | You clicked **Cancel** while Peeper waited for the browser. |
| `denied` | The sign-in page refused or you declined access. |
| `callback_io` | The browser answer could not be read. Try again. |
| `exchange_http_<status>` | The sync service answered the sign-in with this HTTP status, for example `exchange_http_400` (the sign-in code was refused) or `exchange_http_503` (the service is busy or down). |
| `exchange_answer` | The sync service answered, but the answer could not be used. Update Peeper. |
| `tls` | The secure connection failed. Check the PC's date and time, and any proxy or antivirus that inspects HTTPS. |
| `offline` | Peeper could not reach the sync service. A name that cannot be looked up (DNS) also shows as `offline`. Check your connection. |
| `network` | Another network error. Try again later. |
| `clock_skew` | This PC's clock is far from the service's clock. Set the date, time and time zone. |
| `store_write` | Windows Credential Manager would not save the sign-in. Sign in to Windows with your own account and try again. |
| `awaiting_approval` | Written to the log only: the account is Strict and this PC waits for approval from another device. |

For more detail, set the `CAMDECK_LOG` environment variable before you start Peeper:
`CAMDECK_LOG=debug` for everything, or `CAMDECK_LOG=sync=debug` for sync only.

### Keys and devices

Everything that syncs is encrypted on your device. Only your own devices hold the key.

- **First device: the recovery code.** When you sign in for the first time, Peeper shows
  **Your recovery code** once. Write it down or keep it in a password manager (**Copy** puts it
  on the clipboard, and **Save to file** writes it to a text file in a folder you choose), then
  click **I saved it**. The file is plain text, so keep it somewhere private, such as a password
  manager or a USB stick. There is no print button. If the file cannot be saved, Peeper says
  "Could not save the file. Copy the code or write it down instead." The first sync waits for this click. If you
  close Peeper before it, the code is gone; make a new one later with **New recovery code**.
- **A new PC: approve it.** Sign in on the new PC. It shows **Approve this PC on another
  device** and a code such as `ABCD-EFGH`. On a device that is already signed in, open
  **Settings > Accounts & bridges**: the request says "<name> wants to sync" with a code. Click
  **Approve** only if the codes match. **Approve** is the main button on that card. **Deny**
  asks first: "Deny this device? It cannot sync your data unless it asks again and you approve
  it." Then click **Check again** on the new PC.
- **No other device left: use the recovery code.** On the new PC, type it under **No other
  device? Use your recovery code** and click **Unlock**.
- **Remove a device.** In **Devices that sync**, click **Remove** next to it and confirm. A note above the list says
  that removing a device makes a new recovery code and the old one stops working. The device
  stops syncing and has to be approved again to come back. Peeper changes the key at the same
  time. The device you are on, if it is the only one, cannot be removed; sign out instead.
- **New recovery code.** Lost the code? Click **New recovery code** and confirm. Peeper shows the
  new code once, and the old one stops working.
- **Sign out** removes this PC's copy of the key. If the PC is still in the device list, signing
  in again brings it back without a new approval. To shut a PC out for good, remove it from
  another device.

If you lose every device and the recovery code, the synced copy cannot be opened by anyone,
including us. The cameras and settings on each PC stay as they are.

Phones do not sync yet. Peeper for Android and iOS does not take part in account sync.

## Import from EZVIZ Studio

On first start, if Peeper finds an EZVIZ Studio profile it offers a one-time import. Later,
click **Add camera** and choose **Import from EZVIZ Studio**. When `CAMDECK_HOME` is set, Peeper
does not look for a Studio profile by itself. To import from a Studio folder then, set
`CAMDECK_STUDIO_DIR` to that folder and restart Peeper; the dialog shows this hint when it
finds no Studio data. The dialog has no folder picker.

1. The dialog is titled **Import from EZVIZ Studio**. Its helper text reads "Check IPs, then
   click Import. Passwords come later."
2. The list has **Name**, **Serial** and **IP** columns. Peeper scans the network and fills
   in an IP for each camera it finds (tooltip **Found on network**). Fix or fill in the rest
   by hand. An invalid address shows **Invalid IP**.
3. Click **Import ({count})**. You need at least one IP address. The dialog then shows a summary such as
   "2 added, 1 skipped", and for each skipped camera the reason in plain words (no serial number,
   no address, or the same serial number as another camera). Click **Close** when you have read it.
   **Skip** closes the dialog and Peeper does not offer the import again on the next start.

Imported cameras become LAN cameras with the EZVIZ preset. They have no password yet. Each
tile asks for the verification code the first time it needs it. Peeper reads the Studio
folder and never writes to it. If you import again, the dialog warns that "Importing again
adds new cameras."

The import also adopts the Studio snapshot folder unless it is not a full path. A folder on
drive C: is allowed; the dialog shows a warning that the system drive can fill up.

## The grid

The main window shows your cameras as tiles.

- **Layout.** Choose a 1, 4, 9 or 16 tile grid (**{n}-tile grid**). Larger layouts use
  pages: **Page {n}/{total}**, **Previous page**, **Next page**.
- **Camera list.** Click **Cameras** to show or hide the list (**Toggle camera list**).
  Drag a camera onto a tile, or use **Add** from the cloud list. The list is titled **Your
  home**; press `Ctrl+K` to open it and jump to its search. **Add camera** sits at the bottom
  of the list as well as in the rail. To list only one brand, click its button in the rail
  (see [Providers in the rail](#providers-in-the-rail)).
- **List or cards.** Two buttons in the list header, **List view** and **Card view**, switch
  how the list shows each camera. See [List and card view](#list-and-card-view).
- **Camera areas.** Once you create areas in **Settings > Areas**, the camera list (in both **List view** and **Card view**) groups cameras by area:
  unassigned cameras appear first, then each area in your chosen order with its camera count after
  the name. Click an area header (or press `Enter` or `Space` on it) to fold or open it; renaming
  an area keeps its folded state, and searching opens every matching area. Right-click a camera row
  or card (or press `Shift+F10`) for **Move to area** (pick any area, or **Remove from area**).
  When you have not created any areas yet, the older **Set group…** menu and per-camera groups keep
  working as before. Point at a camera to see whether it is a LAN or cloud camera.
- **Search.** While the search box holds text, a **Clear search** (x) button sits at its right;
  `Esc` in the box clears it too.
- **Camera row menu.** For a camera you added by hand (LAN), the right-click or `Shift+F10` menu
  also has **Rename**, **Edit camera…** and **Remove camera…**. Rename asks for the new name in a
  small strip under the search box; Remove asks you to confirm there first. Cloud cameras keep
  their names from the cloud account.
- **Not in grid.** A camera that is on no page of the grid has a grey name and the words
  **Not in grid** on its row, which screen readers read as well.
- **Alerts.** The **Alerts: On** / **Alerts: Off** button at the foot of the list switches the
  defence mode of the first camera that has one (Off, Home, Away, Sleep). Point at it to see which
  camera and mode it acts on.
- **Narrow windows.** Below 900 points wide, the camera list folds away once so the grid keeps
  the room; the **Cameras** button still opens it, and widening the window brings it back if it
  was open. In a narrow window the header summary hides first, then **Eco** and **Refresh** move
  into a **More actions** (…) menu, and last **Fullscreen**. The page buttons and the layout switch
  always stay.
- **Header buttons.** Right of the layout switch are three buttons:
  - the **Eco** leaf turns [Eco mode](#eco-mode) on or off (outlined when off, filled when on;
    `Ctrl+E` does the same);
  - **Refresh** reconnects the cameras on this page that are not live. It is greyed out when
    every camera on the page is live (**Every camera on this page is live**);
  - **Fullscreen** shows the selected camera full screen (or the first one if none is
    selected); click it again to leave.
- **Fullscreen.** Double-click a tile (**Fullscreen (double-click)**). Press `Esc` to leave
  (**Exit fullscreen (Esc)**), or click **Back to grid**. The camera fills the window: the
  rail, the camera list and the page header are hidden until you leave. The fullscreen view has a top bar with
  the camera's name, state and a clock, and a bottom strip with snapshot, record, talk, speaker,
  playback and preset schedule buttons (those the camera supports) and a filmstrip of the
  page's other cameras. Click a thumbnail to switch camera. The thumbnails show each camera's
  last picture, not live video. The bars hide after 3 seconds without mouse movement or a key
  press and come back when you move the mouse. Two buttons in the top-right corner, **Exit full
  screen** and, for a camera that can pan and tilt, **PTZ controls**, stay for 5 seconds after
  any input, longer than the bars, so the way out is always easy to find.
- **Remove a camera from a tile:** **Remove from grid**. A **Camera removed** notice with an
  **Undo** button shows for 10 seconds; **Undo** puts the camera back on the same tile.
- **Empty tiles.** Click an empty tile to open **Assign camera** and pick a camera from the
  menu. Double-clicking an empty tile does nothing (it does not go fullscreen). With no cameras
  yet, the grid shows a short card with **Add camera** and three tips below it.
- **Keyboard.** `Tab` reaches the grid; the arrow keys, `Home` and `End` then move between
  tiles. Screen readers hear each tile as "camera name, state", and an empty tile by its number.
- **Narrow tiles.** When a tile is too narrow for all its hover buttons, the last ones move into
  a **More actions** menu.
- **Window.** Peeper has its own title bar. Turn on **Use system title bar** in Settings to
  get the standard Windows one. Dialogs and the Notification Centre open in their own windows,
  owned by Peeper. Alt+Tab shows a single Peeper entry, and you can Alt+Tab away from any popup
  to another app — the popup goes behind it. Small confirmations (Verify code, Save preset,
  Camera group) appear inside the main window over a dimmed
  backdrop and block the grid until you close them; other popups leave the main window usable.
  Peeper remembers each popup's position and size across restarts.

Peeper remembers the grid size, which camera sits on which tile, and the last position and size
of each floating popup window. They are saved in `layout.toml`.

### List and card view

The camera list can show each camera in one of two ways. Use the two buttons in the list
header, **List view** and **Card view**. Peeper saves your choice.

- **List view** shows one short row per camera: a status dot and the name. Point at a row to
  see whether the camera is a LAN or a cloud camera.
- **Card view** shows a 16:9 picture for each camera, then its name, a status dot with the
  state in words (the same words as in [Tile status](#tile-status)), and a chip on the picture
  with the source (**LAN / ONVIF**, or the bridge name).

Both views work the same way. Click a card or a row to select the camera, right-click it (or
press `Shift+F10`) for **Move to area** (or **Set group…** when no areas exist yet), type in the
search box, and fold or open areas or groups. A
camera that is in the grid has a brighter name. A selected card has an accent outline. The
folded sidebar does not change.

Where the card picture comes from:

1. The live picture of the camera, when its tile is already playing in the grid.
2. Otherwise a still that Peeper already has: the newest alarm picture, or else the newest
   preset picture.
3. Otherwise a camera icon on a dark background.

A card never starts a camera stream, so Card view adds no network traffic and no video
decoding. Peeper checks for a newer still picture every 3 seconds, and only for cards you
can see. It keeps at most 64 card pictures in memory. A camera with no alarm or preset picture
shows the camera icon until it plays in the grid.

To set the view in the config file, use `list_mode` under `[ui]`:

```toml
[ui]
list_mode = "cards"   # or "list" (the default)
```

Any other value is read as `"list"`.

### Tile status

A tile shows its state in the middle of the picture:

| Tile says | Meaning and what to do |
|-----------|------------------------|
| **Connecting** | Opening the stream. At startup a cloud tile stays here until its bridge has signed in and listed its cameras, then opens once. |
| **Reconnecting** | The stream dropped. Peeper retries by itself after 2, 5, 15 and 30 seconds, then every minute while the tile is on screen. The card shows **Retrying in N s**; click **Retry now** to skip the wait. |
| **Paused** | The tile is paused. |
| **Waking the camera** | A battery camera is waking up. A moon and a moving bar show it is working; it can take up to a minute. |
| **Offline** | The camera is off or unreachable. |
| **Waiting for video…** | Connected, no picture yet. A small spinner shows that Peeper is still working. |
| **Opened elsewhere** | Another client took the cloud stream. |
| **Can't connect** | See the detail line, and [Troubleshooting](#troubleshooting). The tile shows this after three failures for the same reason, but it does not give up: an offline camera or a timeout is retried once a minute for as long as the tile is on screen, with the countdown. |
| **Bridge unavailable** | The cloud bridge is not running. Open **Accounts & bridges**. |
| **FFmpeg missing** | The FFmpeg libraries beside `peeper.exe` are missing. Reinstall. **How to fix** opens the documentation. |
| **Credential store unavailable** | Windows Credential Manager cannot be used. Peeper tries again every minute. |
| **Missing or wrong verification code** | Enter the code again. See below. |

The resolution chip in a tile's header (such as **1080p** or **4K**) is the height of the
stream the camera sends, not the size the tile is drawn at. It is hidden while the camera has
not said. When a camera that had pan and tilt earlier in the session stops reporting it, the
tile shows an orange note.

### Verification code prompt

When a camera's video is encrypted and Peeper has no valid code, the tile asks for it. The
dialog titled **Verification code** says "Enter the 6-character code on the camera label."
Hover the field to see "Or the custom code set in the EZVIZ app." Peeper saves the code in
Windows Credential Manager (**Verification code saved; reconnecting.**). If the credential
store is unavailable, it uses the code for this session only.

## Pan, tilt, zoom and presets

PTZ controls appear on a tile only when the camera supports them. A camera can get PTZ from
ONVIF on the LAN or from the cloud bridge ("PTZ via {brand} cloud"). If neither is
available the tile says **PTZ unavailable**.

| Action | How |
|--------|-----|
| Pan and tilt | Hold the on-screen pad, or hold the arrow keys. (**Pan/tilt: hold to move, or use arrow keys**) |
| Zoom | **Zoom in (+)** and **Zoom out (-)** buttons, or the `+` and `-` keys. |
| Speed | **Slow**, **Medium** or **Fast**. |
| Point at a spot | **Tap to point**, then click the video to centre the camera there (**Click video to centre camera**). Only on cameras that support it. |
| Reset zoom | Double-click the zoom control (**Reset zoom (double-click)**). |

If the camera does not take a move or a preset command (offline, wrong login, or it refuses), Peeper shows a toast with the reason and a **Retry** button. The tile's pad also shows a warning badge, **Not responding. Retry**, which sends the last command again when you click it. The badge goes away as soon as a command works.

### Presets

Open **Presets** to view your camera's saved positions (**Position {n}**, or **No presets** when none are saved yet). Three view buttons in the picker header switch how positions are shown — **Preset cards** (default), **Preset list**, and **Preset table** — and Peeper remembers your choice across restarts (saved in `config.toml` as `[ui] preset_view_mode = "cards" | "list" | "table"`):

- **Preset cards:** a two-column grid of saved positions, each with a preview thumbnail and name.
- **Preset list:** compact single-line rows showing the position number, name (long names shorten with an ellipsis and show in full on hover), an explicit **Go to position** button, and **Rename** / **Delete position** buttons.
- **Preset table:** five structured columns — **#**, **Name**, **Source** (**Camera**, **Cloud** for bridge or EZVIZ cloud-borrowed names, **Peeper** for local-only names, or **Default**), **Schedule** (active run times or **Paused** when scheduled), and **Actions** (**Go to position**, **Rename**, **Delete position**). Narrow popups scroll the table horizontally so every column stays readable.
- **Keyboard:** use `Arrow` keys (`Home` / `End` jump to the first or last position) to move between positions without panning the camera, and press `Enter` to move the camera to the focused position.
- **Save position** stores where the camera points now (with an optional name) and captures a preview thumbnail from the live video.
- Click a preset card, row, name cell, or **Go to position** button to move the camera there. After the camera arrives and settles, Peeper refreshes that preset's preview thumbnail automatically from the live stream — no cloud calls are made.
- Click the **Rename** (pencil) button on a card to edit its name inline (`Enter` or the check button saves; `Esc` or the cross button cancels editing without closing the preset picker). Names supplied by the camera or bridge are shown first; a name saved only in Peeper is a fallback when the provider has no name. Imou cameras also get the new name in the Imou cloud, unless two positions share a name (the cloud cannot tell them apart, so Peeper refuses and says so). EZVIZ cameras added on the local network show the names from the EZVIZ app when the same camera is also in an added EZVIZ account: the camera itself reports no names, so Peeper reads the list from the EZVIZ cloud (read only, at most every 10 minutes) and keeps a name saved in Peeper only for positions the EZVIZ app has not named. Renaming in Peeper does not change the name in the EZVIZ app. Names are matched by position number (the camera's number = the EZVIZ app's number); this was checked on one camera model only. If a name sits on the wrong position, rename the positions in the EZVIZ app: a name from the EZVIZ app is shown before a name saved in Peeper. ONVIF rename is unsupported because it could change the saved camera position. ONVIF cameras do receive the name when you save a new position.
- Click **Delete position** (trash) to remove a preset along with its cached thumbnail. If a preset schedule still moves the camera to that position, a card on the tile first asks "Delete (position)?" and lists the schedule times that use it; **Cancel** is focused, so `Enter` keeps it. After the delete, a toast offers **Undo** for about ten seconds. The camera only gets the delete when that toast goes, so **Undo** brings the position back exactly as it was. If Peeper is closed while the toast is up, the delete is not sent.
- For LAN cameras that report PTZ position, Peeper updates the active preset area when the camera is moved from another app. On those cameras, a large scene change that Peeper did not cause clears the area until the next position check recognizes a preset. Scene changes within 30 seconds of Peeper's own preset move are ignored, and on cameras whose position is not read the area is never cleared this way.

### Scan panorama

A camera that can pan, and that has at least one saved position, can take a row of pictures and
join them into one wide picture of everything it can see. Open **Presets** on the tile and choose
**Scan panorama…**. When another camera is being scanned the entry is dimmed (**Another camera is
being scanned**): only one camera scans at a time.

- **How to scan:** **Visit saved positions** goes to the positions you tick. **Turn step by step**
  turns the camera in small steps over its whole range (one or two **Rows**), for cameras that can
  turn step by step. You can leave steps out, for example `3, 4`, to keep a private view out of the
  scan.
- **Start and finish at:** the saved position the camera starts from and goes back to at the end.
- **Before the camera moves by itself:** the first time after you open Peeper, you must allow
  scanning. The camera turns on its own and then goes back to the position you chose. Peeper cannot
  turn off the camera maker's own alerts on your phone or its recording to the SD card. Press **I
  understand, allow scanning**; this lasts until you close Peeper. **Start scan** stays off until
  then. This is for scans you start here; the Map does not ask before a camera turns (see
  [Cameras that turn by themselves](#cameras-that-turn-by-themselves)).
- **While it scans:** the tile shows **Scanning: manual controls will cancel** at the top, with what
  the camera is doing and how far it is, and a **Stop scan** button. The banner shows even when the
  PTZ controls are hidden. If you move the camera yourself, the scan stops. It also stops when the
  camera starts recording an event, is removed, or loses its picture for a while.
- **Limits:** a scan makes at most 15 moves and takes at most 5 minutes, and a camera makes at most
  40 scan moves an hour. The camera rests a few seconds between moves. When a limit is reached the
  scan stops early and goes back to the start position.
- **Alerts:** while a camera is being scanned, and for a short while after, its alarms make no
  toast or sound in Peeper. They are still listed in the notification centre, marked **During
  scan**. Other cameras are not affected. If the camera itself reports something its turning cannot
  cause, such as a person, a vehicle, a doorbell or smoke, the scan stops so you do not miss it.
- **Privacy:** Peeper covers the people and vehicles it finds with grey boxes before it saves a
  picture. It can miss some. The pictures are stored only on this computer, under the `scans`
  folder of Peeper's data folder, and are never sent anywhere.
- **Joining:** after the last picture Peeper joins them in a separate helper program
  (**Joining the pictures**). If the pictures do not overlap enough, the scan says so and keeps the
  pictures. Viewing the panorama in Peeper comes in a later version.

### Preset schedule

For cameras that support PTZ presets, open the tile's **More** menu and click **Preset
schedule** to move the camera automatically at chosen local times (for example, `07:00` to
preset `#1`, `17:00` to preset `#3`).

- Turn **Enable schedule** on or off per camera without deleting your rows.
- The buttons at the bottom say what they do: **Save schedule** saves every row and closes, and **Discard changes** closes without saving.
- Click **Add schedule** to add a row, set a 24-hour local time (`HH:MM`), pick the preset,
  choose which days of the week it applies to (defaults to every day), and toggle each row on
  or off.
- The **Preset** button shows the preset's number and name (for example, `#3 Door`). Click it,
  or focus it and press Enter, to open the same **Presets** picker (with the shared **Cards / List /
  Table** view toggle) as the tile's **Presets** panel, then pick a position. A preset without a
  name shows as **Position N**. The schedule stores the preset's number, so renaming a preset later
  does not change which position runs. For a linked camera, the picker lists the presets of the
  camera that moves.
- If a row's preset was deleted on the camera, the button reads **#N Missing preset** with a
  red outline and a hint, and **Run now** is off. The row keeps its number until you pick
  another preset.
- Schedules run only while Peeper is open. Peeper does not run missed moves retroactively at
  start-up or after sleep/resume (entries more than 3 minutes late are skipped).
- If you move the camera yourself (arrows, zoom, a preset or a click-to-point), Peeper holds
  that camera where you put it until that camera's next scheduled change, which then runs
  normally. A move that comes due at the moment you move the camera is skipped, never run late.
  With no enabled row left to run, your choice stays until you edit the schedule or restart.
- A preset number that the camera does not have (or that is outside 1 to 255) is not sent;
  Peeper reports a failed move in the Notification Center.
- If two enabled rows for the same camera share the same minute, the last row in the list
  wins. If a scheduled move fails (for example, the camera is offline), Peeper logs a warning
  and adds an entry to the Notification Center.

## Snapshots and recording

- **Snapshot** saves the current picture as an image. A toast says **Snapshot saved:
  {path}**.
- **Record** starts recording the tile's live video. It changes to **Stop recording**.

Both go to folders you can set in [Settings](#settings). By default snapshots go to
`<data folder>\snapshots` and recordings go to `<data folder>\recordings`. Folders must be
full paths. A folder on drive C: is allowed, with a warning.

## Playback and clips

Playback shows recordings stored on a camera's SD card. It needs a cloud-connected camera
whose bridge reports the playback capability.

> LAN cameras do not support playback yet. Sign in to a cloud account to view SD card
> recordings. Cloud recordings can't play in Peeper yet. If the camera has no SD card, the
> **SD card** source is disabled with the hint "No SD card".

1. Click **Playback** on a tile. A badge shows the source: **SD card** or **SD card · Cloud**.
   The header has a chip only for a source the camera has: a camera with an SD card only
   shows **SD card**, and **Cloud** appears when the camera has a cloud plan or a matching
   cloud device.
2. Pick the day with **Previous day**, **Next day** or **Today**, or click the date to open a month
   calendar and click a day. A dot marks days you opened here that had recordings; a day without
   a dot may still have some, because a camera only lists one day at a time. Days after today are
   greyed. Click **Reload recordings** to refresh the list.
3. The timeline covers 24 hours. The message "Select a segment on the timeline below to
   play" appears until you click a recorded segment. **Play latest** jumps to the newest.
   - To look closer, scroll the mouse wheel or pinch over the timeline: it zooms around the pointer, down
     to a 10-minute window, and the time labels follow. **Shift** + scroll (or a sideways scroll)
     moves along the day. With the timeline focused, `+` and `-` zoom and `0` shows the whole day;
     so does the **Whole day** chip that appears while it is zoomed.
   - Recorded stretches are the blue band; the range that is playing is shaded with a line
     at each end, and the playhead marks where it starts.
   - The day's alarms for this camera are tall marks: red for a person or face, amber for
     motion and everything else. They come from the notification history plus, for EZVIZ
     cameras, the camera's own alarm list for that day, so alarms from before Peeper started
     appear too. While the list loads, **Loading events…** shows quietly next to the segment
     count; if it can't be read, the marks come from the notification history alone and no
     error is shown. A day is read once when you open it (today again after a minute), and
     never while Eco mode is on and the window is minimised or unfocused; it is read when you
     come back.
   - Under the timeline, **Jump to event** lists those alarms by time. Click one to play the
     recording at that moment; an alarm with no recording near it is greyed out. Days
     without alarms list the recorded segments instead.
   - The legend on the right names the colours. Cloud-only recordings show in teal and
     can't play in Peeper yet.
4. The play bar between the picture and the timeline controls the recording that is playing:
   - **Pause** stops the stream and keeps the last picture with a **Paused** badge; **Resume**
     plays on from the same second. While paused Peeper uses no CPU for the picture.
   - **Back 10 seconds** and **Forward 10 seconds** jump within the recording; they stop at
     its start and end.
   - The speed chips (0.5× to 4×) are greyed: SD card recordings play at normal speed only.
     Hover them to see why.
   - The time shows where the playback is now.
   - With nothing else focused, **Space** pauses or resumes, and **Left** / **Right** jump 10
     seconds. Holding an arrow jumps once; press it again for the next 10 seconds.
5. Drag on the timeline to select a stretch for a clip. The selection stays inside one
   recording (a drag that starts in a gap up to 5 minutes from a recording snaps to it) and
   is at most 10 minutes long. A drag that starts far from any recording keeps the current
   selection. It is shaded with a grip at each end; drag a grip to move that
   end. A short click still plays from that moment. With a selection the play bar shows:
   - **Play from start of selection**, which plays it from its first second;
   - **Save clip**, which opens the clip dialog with the selection's times;
   - **Clear selection**. **Esc** clears it too; a second **Esc** leaves playback.
6. Click **Back to live** to return to the live picture.

### Save a picture or a clip

- **Save picture** saves the frame you see.
- **Save clip** opens a dialog with **Start**, **End** and **Folder**. With a selection on the
  timeline the times are the selection's; otherwise the alarm or the playing range. Enter
  times as `HH:MM:SS`. A clip can be at most 10 minutes, and **End** must be after **Start**. Click
  **Save**. You see progress (**Saving clip… {percent}%**), then **Clip saved: {path}** and
  an **Open folder** button. Click **Browse…** next to **Folder** to pick the folder in the
  Windows folder dialog; a folder on drive C: is allowed, with a warning under the field.

Clip folder choice: the last folder you used, else your Videos folder, else the recording
folder.

| Message | Meaning |
|---------|---------|
| Enter time as HH:MM:SS. | Fix the time format. |
| End must be after start. | Swap or fix the times. |
| A clip can be at most 10 minutes. | Shorten the range. |
| No video in this range. | Pick a range inside a recorded segment. |
| Disk is full. Clip not saved. | Free space or choose another folder. |

## Audio and push-to-talk

- **Unmute** and **Mute** turn the camera's sound on and off. Tiles of cameras without audio
  show no speaker button.
- To change the volume without opening a menu, scroll over the speaker button on the hover
  bar: each notch changes it by 5%, and up is louder. Right-click the button to see the
  **Volume NN%** heading, the mute switch and the volume slider. The **More** menu shows the
  same heading, switch and slider. The volume belongs to each camera.
- **Talk** is two-way audio. The button appears only when the camera advertises talk support.
  Click the mic button once to start talking and click it again to stop; its label says which
  ("Talking. Click to stop"). Or hold the mic button, or hold the talk key (`Space` by default;
  change it in Settings > Shortcuts) while the tile is focused and you are not typing in a text
  field: talk stops when you let go. Talk that you started with a click also stops by itself when
  the window loses focus, when the camera cannot take it, when another camera starts talking, or
  when you press the talk key. Talk is off during playback.
- While you talk, you hear the camera: the talking tile plays its sound even if it was muted,
  and other tiles are muted. When you let go, every tile goes back to the sound and volume it
  had before. Press **Mute** while talking to silence the camera for that talk only.
- If the camera hears itself and you get an echo, use headphones or turn on
  **Settings > Video and sound > Mute live audio while talking (reduces echo)**. Then the talking tile is muted while
  you talk, as in earlier versions.
- If Windows blocks the microphone, allow it in Settings > Privacy > Microphone.

## Quick controls

Open the **More** menu on a tile to see quick controls. Only the controls your camera
supports are shown.

| Control | What it does |
|---------|--------------|
| **Privacy** | Closes the lens and stops the video. |
| **Tracking** | Turns the camera to follow moving people. |
| **Light** | Alarm light. |
| **Flip** | Turns the picture upside down. |
| **Siren** | Sounds the siren after you confirm "Sound the siren?" Click **Stop siren** to end it. |
| **LED** | The status light on the camera. |
| **Detection** | **Sensitivity**, **Human** and **Vehicle** detection. |
| **Night vision** | **Smart**, **Colour**, **IR** or **Off**. |
| **Defence mode** | **Home**, **Away**, **Sleep** or **Off**. |
| **Live quality** | **Auto**, **Smooth** or **HD**. **HD** always plays the camera's main stream, **Smooth** its sub stream. A camera can still cap the main stream's resolution in its own video-quality setting; Peeper does not change that. |

If the camera rejects a change you see **Couldn't change the setting**.

### HD still looks low-resolution

**HD** makes Peeper play the camera's main stream, but the camera decides how sharp that
stream is. EZVIZ cameras have their own **video level** (for example smooth, balanced or
HD) that you set in the EZVIZ mobile app. If it is set low, the main stream is encoded at a
low resolution, such as 360p, and HD looks no better than **Smooth**. Open the camera's
settings in the EZVIZ app and raise the video level. Peeper never reads or changes this
setting.

## Pin actions to the hover bar

You can put the actions you use most on every tile's hover bar, so they are
one click away instead of inside the **More** menu.

1. Point at a tile and open its **More** menu.
2. Under **Pin to the hover bar**, click a row to pin it. The pin icon at the end of the row
   fills in while the action is pinned. Click the row again to unpin it.

The rows you see depend on the camera: **Sound**, the [quick controls](#quick-controls)
(**Privacy**, **Tracking**, **Alarm light**, **Image flip**, **Status LED**, **Siren**),
**Preset schedule** and **Device info**. A row shows only when that camera offers the action.

How pins work:

- The set of pins is the same for every camera. A pinned button shows on every tile and on the
  fullscreen bar, but only on cameras whose **More** menu offers that action.
- Pinned buttons sit between the push-to-talk button and **More**, in the order you pinned them.
- A pinned button does the same as the action's keyboard shortcut. A pinned **Siren** still
  asks "Sound the siren?" first, in the **More** menu, with the focus on **Cancel**.
- A pinned quick control is filled while it is on. Screen readers announce it as on or off.
- Scroll over the pinned speaker to change the volume; the level shows next to it while you
  scroll, even when the sound is muted. Scrolling over the rest of the bar, or pinching, still
  zooms the picture.
- In the focus view the tool bar already has the speaker and **Preset schedule**, so the hover
  bar leaves those pins out.
- Right-click a pinned button and choose **Unpin from the bar** to remove it.
- On a small tile, pins that do not fit are left out of the bar. They stay in **More**. The
  snapshot, record, playback, **More**, fullscreen and close buttons never drop.
- **Sound** is pinned until you change the pins, so the speaker is on the bar by default.

Peeper saves the pins in `config.toml` under `[shortcuts]` as `pinned`, a list of action ids,
for example `pinned = ["camera.mute", "camera.siren"]`. An empty list means no pins. If you
leave `pinned` out, only **Sound** is pinned.

## Detection area

The detection area is the part of the picture where the camera watches for motion. Only
motion in marked cells raises an alert. The **Detection area** section of the tile's **More**
menu appears only when the camera reports an area.

- **Show detection area** draws the marked cells over the picture. The cells follow digital
  zoom and pan, and stay on in fullscreen.
- **Edit detection area…** opens the editor. Drag over the picture to mark cells; start the
  drag on a marked cell to unmark them instead. **Select all** and **Clear** change every cell.
  The editor counts the marked cells and warns you when none are marked.
- **Save** writes the whole area to the camera and shows **Saved to the camera.** If the
  camera refuses, you see **Couldn't save** and the camera keeps its previous area. Your
  changes stay in the editor so that you can try again. **Cancel** closes the editor without
  saving. If you have unsaved edits, Peeper first asks **Discard changes?**; choose **Keep
  editing** to go back or **Discard** to close. The window's X button and `Esc` ask the same
  question.

If Peeper cannot read the area, **Couldn't read the detection area** says why, for
example "an area row is wider than the grid". The reason is also in `logs/bridge-ezviz.log`
(the `motion area reply` line, with counts only); share that line when you report it.
Press **Retry** in the editor to read the area again.

EZVIZ and Imou cameras can be edited. A LAN camera can only show its area ("This camera only
lets Peeper read its area."), unless the same camera is also in a signed-in EZVIZ or Imou
account; Peeper then edits it through that account.

The editor always fits the whole grid in its window; make the window larger for bigger cells.
You can also work it from the keyboard: Tab to the picture, the arrow keys move between cells,
`Space` marks or unmarks a cell and `A` marks all.

### Preset areas

A PTZ camera sees a different scene at each preset, so you can draw one area per preset. At
the top of the editor, **Area for** picks **Camera (all views)** (the camera's own area, as
above) or one of the camera's presets by name.

- A preset area is kept in Peeper, not in the camera: [local detection](#local-detection)
  only looks at these cells while the camera is at that preset. **Save** shows **Saved for
  this preset.**
- **Move to preset** turns the camera to the preset so the grid matches the picture.
- A preset that has no area yet opens with every cell marked. Use **Clear** and mark only
  what you want watched. With no cells marked, local detection ignores that preset (**No
  cells marked: local detection ignores this preset.**).
- While auto-tracking is on the camera moves by itself, so preset areas are off and the
  camera area is used.
- **Also set the camera's own area** (off by default, per camera) makes the camera's own
  alerts follow the preset too: after each move to a preset, Peeper writes that preset's area
  into the camera as soon as the camera is seen resting on the preset (or after a moment
  when its position cannot be read). The same area is not written again within 30 seconds,
  a camera hopping between presets gets at most 3 writes per 30 seconds, and writes are
  skipped while tracking is on. If a
  write fails, a notice says **Could not set the camera's area for this preset**.

## Device sheet

Choose **Device** in the **More** menu to open the device sheet. It shows:

- **Model** and **Firmware**.
- **Serial**, masked. Peeper never shows or logs the full serial number.
- **Wi-Fi** signal in percent.
- **Storage**: each card with "{free} free of {total}", or **No card**, **Not formatted**,
  **Formatting** or **Card error**.
- **Restart**, after you confirm "Restart the camera? It goes offline for about a minute."

## Notifications

Cameras that report events (motion, people, vehicles and so on) feed the notification
centre.

- Click the bell (**Notifications**) to open the **Notifications** panel. Events are grouped by
  day (**Today**, **Yesterday**, earlier dates) as rounded picture cards (with `HH:MM` timestamps
  and an unread accent dot) or icon cards for pictureless events. Use **Mark all read** in the
  header to clear the badge.
- Filter quickly with the **All**, **People**, **Motion** and **System** chips, narrow to one
  camera with the **Camera** menu (it reads **All cameras** until you pick one), or pick a single
  event type (such as Doorbell or Offline) from the **Kind** menu (it reads **All kinds** until
  you pick one). Each filter has a name that a screen reader reads out.
- An empty list says what to do. If no alarm has arrived yet, it reads "Alarms from your cameras
  show up here when they happen." with an **Open settings** button. If your filters hide
  everything, it reads "No notifications match this filter." with a **Show all** button that
  clears the filters.
- Click a card's picture or **View picture** to open the full-viewport **Picture Lightbox**.
  Press `Esc` (or click the backdrop) to close, use `Left`/`Right` arrow keys or the side buttons
  to step through pictures, click **Save picture** to save a copy to your snapshot folder, or
  click **Play back** to jump to the recording.
- Click the rest of a card or **Playback** to jump directly to the recording around the event.
  Offline events offer **Reconnect**, and preset-schedule failures offer **Open schedule**.

Errors, warnings and update news also show as notices in the corner of the window.
Information notices fade after a few seconds; warnings and updates stay until you close them.
A notice cut to two lines shows its full text when you point at it.

Events include **Motion detected**, **Person detected**, **Vehicle detected**, **Pet
detected**, **Face detected**, **Line crossing**, **Area intrusion**, **PIR alarm**, **Sound
detected**, **Baby crying**, **Doorbell**, **Lens blocked**, **Scene changed**, **Video
lost**, **Door sensor**, **Emergency**, **Smoke**, **Gas leak**, **Water leak**, **Low
battery**, **Storage error**, **Went offline**, **Back online**, **Privacy changed**,
**Defence changed**, and **Alert** for everything else.

### Windows notifications

In **Settings > Notifications**:

- **General**
  - **Enable system notifications** shows Windows toasts for events.
  - **Do Not Disturb** silences toasts during quiet hours. When it is on, two rows appear:
    **Quiet hours start** and **Quiet hours end**. Each row has an hour field and a minute field.
    The default is 22:00 to 07:00.
  - **At startup** decides what happens with events from while Peeper was closed:
    **Summary** (default) shows one toast such as "3 events while Peeper was closed", and
    nothing when there were none. **Nothing** shows no startup toast.
    In both modes, events from while Peeper was closed do not show one toast each; they go
    to the notification centre.
- **Event kinds** lists every kind in four groups (People and movement, Sound and doors,
  Safety, Camera and system). Each row has a short description and a switch. These choices
  apply to every camera.
- **Notify for cameras** has one switch per camera. Turn a camera off to silence it; the
  event kinds apply to the cameras left on.
- **Speech alerts** (Experimental) appears only in preview builds, not in normal releases. It has
  one switch per camera, and every switch is off until you turn it on. A camera that is on also
  shows **Sensitivity** (**High**, **Normal** or **Low**) and **Cooldown (seconds)**, from 10 to
  600.
  - It listens only while that camera's stream is already open. It does not open a stream to
    listen, and a camera that is not streaming never looks armed.
  - When it hears speech, Peeper sends a local **Speech detected** alert. Settings and the tile
    show whether the analyzer is listening, waiting for cooldown, or cannot hear the stream.
  - It compares sound level with the background noise. It does not know who speaks or what is
    said, and TV, radio or other loud sound can cause false alerts.
  - It works on the sound in memory and saves no audio. A recording you make yourself is separate
    and keeps its sound as usual.
  - How well it detects speech has not been measured, so do not rely on it for safety or security.

When **Enable system notifications** is off, the options below it are dimmed and a line says
"Turn on notifications above to change these."

A toast shows a small picture of the event when Peeper has one: the event picture from the
cloud, or for local detection the frame that was analysed. Peeper keeps these pictures on
your PC in the `toast-cache` folder of the data folder, at most 300 of them and none older
than 7 days. With no picture you get the text toast.

Clicking a toast brings Peeper forward and opens that event, as a click on its card in the notification panel does: the recording at the event time (starting a few seconds before it) when the camera has playback, otherwise the event picture.

Peeper never replays old events as toasts when it starts. An event is *old* when it
happened before Peeper started; old events only fill the notification panel. While it runs,
Peeper writes the time to the file `notify-seen` every 10 seconds and when it closes. Old
events after that time, which would have notified, are the ones the startup summary counts.
A camera's history counts for 2 minutes after its first old event arrives, however long the
login took; old events after that (for example after a reconnect) are not counted. During those
2 minutes, events stamped up to 5 minutes in the future also count as history, in case the
camera's clock runs ahead. On the first start (no `notify-seen` yet) nothing is counted.

The same holds after the PC wakes from sleep. Events from the sleep that a camera delivers
when it reconnects do not show one toast each: they fill the notification panel and give one
summary such as "3 events while the PC was asleep". The **At startup** choice, Do Not Disturb and
**Enable system notifications** apply to it as to the startup summary. Events that happen after
waking notify as usual. A camera that reconnects late, even hours after waking, still gives one
summary: its events from before the wake are gathered for 2 minutes from the first one, once per
camera per wake.

## Gamepad

Peeper can run the grid and PTZ from a controller. Turn it on in **Settings > Gamepad** with
**Use a gamepad**. If none is plugged in the panel says **No controller found**. Pick the
controller style: **Xbox style**, **PlayStation style** or **Other controller**.

Default buttons (Xbox naming):

| Action | Button |
|--------|--------|
| **Fullscreen** | A (south) |
| **Back** | B (east) |
| **Snapshot** | X (west) |
| **Mute** | Y (north) |
| **More menu** | Start |
| **Cycle grid** | Select |
| **Previous** / **Next** | Left bumper / right bumper |
| **Up**, **Down**, **Left**, **Right** | D-pad |

The left stick pans and tilts, the right stick moves the zoom, and the triggers (LT/RT or
L2/R2) zoom. Hold the preset button and press a D-pad direction to recall preset 1 to 4
(**Hold {button} + D-pad: preset 1-4**).

Settings under **Gamepad**:

- **Deadzone**: how far a stick must move before it counts.
- **PTZ speed** and **Invert Y**. The two sliders have names, so a screen reader reads
  **Deadzone** and **PTZ speed** with their values.
- **Work in the background**: keep reading the controller while Peeper is not focused.
- **Buttons**: click a button name (**Click, then press a pad button**), press the new pad
  button, and repeat. **Test** shows live input. If you give a button an action that another button already had, the
  two buttons trade actions so no button has two. A note under the list then says "{a} and {b}
  traded buttons, so no button has two actions."
- **Reset to default** asks first: "Reset the deadzone, speed, Y axis, background input and
  buttons to their defaults?" Choose **Reset** to restore the table and the other settings above, or
  cancel to keep them.

## Keyboard shortcuts

Peeper has keys for the main window. They pause while you type in a text field (such as the
camera search) and while a dialog is open. Keys you press once keep working while a small menu, such as a
tile's menu, is open, and they close that menu; keys you hold (talk, pan and tilt) wait until
the menu is closed, and the menu keeps the arrow keys, `Enter`, `Space`, `Tab`, `Esc`, `Home`
and `End` for itself. Camera keys act on the fullscreen camera, or else on
the selected tile.

| Group | Action | Default key |
|-------|--------|-------------|
| **View** | **Fullscreen the focused camera** | `F` |
| | **Focus the next camera** / **Focus the previous camera** | `.` / `,` |
| | **Search cameras** | `Ctrl+K` |
| | **Show or hide notifications** | `N` |
| **Layout** | **1 camera layout**, **4 camera layout**, **9 camera layout**, **16 camera layout** | `1`, `2`, `3`, `4` |
| **Camera** | **Take a snapshot** | `S` |
| | **Start or stop recording** | `R` |
| | **Sound on or off** | `M` |
| | **Hold to talk** | `Space` (hold) |
| **Pan and tilt** | **Tilt up**, **Tilt down**, **Pan left**, **Pan right** | arrow keys (hold) |
| | **Zoom in** / **Zoom out** | `+` or `=` / `-` (hold) |
| **App** | **Eco mode on or off** | `Ctrl+E` |
| | **Open settings** | `Ctrl+,` |
| | **Show keyboard shortcuts** | `?` |

Press `?` to see every shortcut with its current keys, grouped as above. `Esc`, **Close** or a
click outside closes the list.

Single-letter keys (letters, digits and punctuation without `Ctrl` or `Alt`) never act while you
type in a text field. To turn them off altogether, switch off **Single-key shortcuts** in
**Settings > Shortcuts** (on by default). Shortcuts with `Ctrl` or `Alt`, the arrow keys,
`Space` and `?` keep working.

Change them in **Settings > Shortcuts**. Each action shows its keys as key caps; actions marked
**Hold** work while the key is held down.

- Click **Change** next to an action, then press the new key with any of `Ctrl`, `Shift` and
  `Alt` ("Press a key for "…". Esc cancels."). Click **Cancel** or press `Esc` to stop.
- Keys that Windows or Peeper already use, such as `Tab`, `Enter`, `Esc`, `F10`, `Alt+Tab`,
  `Alt+F4` and `Ctrl+C`, can't be picked ("… is reserved and can't be used."); press another.
  `Space` is kept for **Hold to talk**: no other action can take it, but you can give **Hold to
  talk** another key.
- If the key belongs to another action, Peeper says so ("… is used by "…".") and offers
  **Replace**, which moves the key to this action and leaves the other one without it, or
  **Cancel**.
- **Reset** next to an action gives it back its default key. **Reset all shortcuts** restores
  every default.

Changes apply at once and are saved in `config.toml` under `[shortcuts]`, with only the keys you
changed.

## Local detection

Peeper can mark people, vehicles, animals and motion on live video. Everything runs on this
computer; no video leaves it. It is off until you turn it on.

1. In **Settings > Local detection**, turn on **Detect people, vehicles and motion on this
   computer**.
2. On a tile, open the More menu. Under **Detection**, pick **Off**, **Motion** or
   **Objects**. With **Objects**, turn on the classes to show: **Person**, **Vehicle** (car,
   truck, bus, motorbike, bicycle) and **Animal**.

Each box has its own colour per class, a label and the confidence, for example
"Person 82%". Motion regions show **Motion** without a percentage. Boxes fade out a moment
after the object is gone. Boxes show on the tile and in fullscreen.

On a PTZ camera at a preset that has a [preset area](#preset-areas), detection only checks
the marked cells of that area, and after a move it waits for the picture to settle first.

Settings under **Local detection**:

- **Detection device**: where the analysis runs. **Auto** (default) uses the graphics card
  when it works, is real hardware and is clearly faster than the CPU, and checks its results
  once against the CPU; otherwise the CPU. **GPU** uses the graphics card whenever it works.
  **CPU** never uses it. If the graphics card fails while detecting, Peeper switches to the
  CPU by itself and keeps going. If Peeper closed unexpectedly while loading the graphics
  card, it stays on the CPU until you change this setting. The status line shows the device
  in use, for example "Device: GPU (DirectML)", "Device: CPU" or "Device: CPU (GPU
  unavailable)". Changing the setting restarts the analysis; the first start on the GPU takes
  about two seconds. The GPU path uses about 175 to 220 MiB more memory than the CPU. It needs
  Windows 10 1809 or later and a DirectX 12 graphics card; no extra download.
- **Cameras at once**: how many cameras are analysed at the same time (default 4). Each
  camera is checked about twice a second.
- **Motion sensitivity**: higher catches smaller changes. A change over most of the picture
  (lights switching, day/night) is ignored.
- **Highlight the tile border**: also colour the tile edge while something is detected.
- **Add detections to notifications**: off by default. When on, detections appear in the
  notification centre, at most one per camera and class per minute.

The panel also shows a status line, in a warning colour when something stops detection:

- "Detection is on. Add a camera first, then set it to Motion or Objects." appears while no
  camera has been added yet. There is nothing to click until you add one.
- "Detection is on, but no camera uses it yet. Set a camera to Motion or Objects." is the
  usual reason nothing is drawn: the switch alone does nothing, each camera needs a mode.
  **Turn on Objects for all cameras** fixes it in one click, for every camera at once; each
  camera keeps its **Person**, **Vehicle** and **Animal** choices.
- "No picture was analysed lately. Cameras set to Motion or Objects must be visible in the
  grid." appears when no new picture was analysed for 10 seconds after pictures had started
  arriving: the cameras are off screen or minimized, or not showing video. It clears when a
  picture is analysed again.
- "Objects is unavailable: the model file is missing. Motion still works; reinstall Peeper to
  get Objects back." means the `models\yolox_nano.onnx` file next to `peeper.exe` is gone. A
  tile set to **Objects** then shows "Objects: model unavailable". If the file is there but
  cannot be loaded, the message says so and points to the log, which has the cause.
- "Detection could not start; see the log." means the analysis thread did not start. A tile
  then shows "Detection could not start".

**Cameras at once** is a hard cap. If more cameras are set to Motion or Objects than that,
the extra ones are not analysed; their tiles show "Not analysed: limit of N reached" and the
panel says how many cameras are on against how many are analysed. Raise **Cameras at once**
to include them.

The "no camera uses it" and "No picture was analysed" states are also written once to the log
at warning level. The badge on a tile sits under the tile's other badges (recording, siren).

When a camera's detection is **Off**, events the camera itself reports (see
[Notifications](#notifications)) still highlight its tile with a coloured border and a badge
for a few seconds.

Object detection on the CPU uses about half a CPU core for four cameras; on a graphics card
each picture takes a few milliseconds and the CPU stays mostly free. If Peeper feels slow,
check that **Detection device** is not set to **CPU**, lower **Cameras at once** or switch
some cameras to **Motion**.

### Tracking story

The tracking story is part of the normal download. It is on when you install Peeper for the first
time. An update keeps the setting you had.

Peeper can follow a person, vehicle or animal that leaves one camera and say where they are
likely to turn up next. Turn it on or off with **Tracking story** in **Settings > Local detection**;
turning it off forgets everything it learned. Open it with the **Tracking story** button in the
rail; it never opens by itself. Detection must be on and the cameras set to **Motion** or
**Objects** (see above). Detection is off in a new install, so nothing is followed until you turn
it on.
Objects are followed even when that camera only alerts on other classes or outside its preset
area.

Each card reads like "Person left Gate" and then where the story stands:

- "Learning (5 of 20 walk-throughs)": Peeper is still learning how long it takes to walk
  from this camera to the next.
- "Expected at Yard in 8–15 s", then "Not seen at Yard in the usual time" in a warning
  colour when that time has passed.
- "Gate moved, waiting to re-locate" or "Gate sends too few frames to follow people" while
  a camera is off its preset or below 2 frames a second.

Below that, the likely places are listed with a word, never a percentage: "At Yard (likely)",
"Between Gate and Yard (possible)", "May have left the site (possible)". The Map shows the same
people with percentages and times, see [Predictions on the map](#predictions-on-the-map).

The **Cameras** section draws the cameras in a circle: a solid line joins two cameras whose
walking time Peeper has learned, a dashed line a pair it is still learning, and a camera in a
warning colour is moved or too slow. The lines under the drawing say the same in words.

The stories in this window stay in memory only and are cleared after 10 minutes. Peeper keeps only
what it learned about how people walk between cameras (the places where they enter and leave a
picture, travel times and counts), on this PC, until you turn **Tracking story** off. Nothing here
is synced, added to notifications or shown to AI agents. Nothing pops up or makes a sound.

## Eco mode

Eco mode uses as little CPU, graphics and network as Peeper can while alarms keep arriving.
Turn it on in **Settings > Video and sound > Eco mode**, with the leaf button in the grid header, or
with `Ctrl+E`. While it is on, a small **Eco** badge
shows in the title bar; click it to turn Eco mode off again. It applies at once, with no restart.

| What changes | Notes |
|--------------|-------|
| Picture quality | Cameras set to **Auto** play the sub stream, even in a big tile. A quality you picked for a camera is kept. |
| Redraws | Video redraws at most about 10 times a second. |
| Local detection | Runs at the **Saver** speed. Your saved **Speed** setting is not changed and comes back when Eco mode is off. Boxes move a little less smoothly. |
| Detection device | **Auto** uses the CPU instead of the graphics card, which saves about 340 MB of reserved memory (**Commit size**). A device you pick yourself (**GPU** or **CPU**) is kept. |
| Memory | About 20 seconds after Eco mode starts, and again once the window has been hidden or out of focus for 15 seconds, Peeper hands the memory it is not using right now back to Windows. The **Memory** column of Task Manager then shows far less, and grows back only as far as the pictures need. This lowers the working set only: the memory Peeper has reserved (**Commit size** in the Details tab) does not change. |
| Window hidden or not in focus | Cameras without local detection stop their video after about 10 seconds and start again when you come back. Cameras with local detection keep analysing in the background, even when the window is minimised. |

Cloud alarms from EZVIZ and Imou are not affected, and Windows notifications keep arriving.
If you keep Peeper on a second screen as a wall display, turn Eco mode off: a window you are
not typing in counts as not in focus.

## Tray icon

Peeper shows an icon in the Windows notification area. Double-click it to show the window.
Right-click it for a status line ("3 cameras, 2 live"), **Open Peeper**, **Alerts: On** (or
**Alerts: Off**; click to switch), **Snapshot all cameras** (one snapshot per live camera; greyed
out when none is live), **Open settings** and **Quit**. With **Close button keeps Peeper running in the tray** on, closing the window only
hides it; use **Quit** to stop Peeper. If the icon cannot be created, closing the window quits
as usual, so the window never disappears with no way back.

## AI agents (MCP)

Peeper can let an AI app such as Claude Code, Codex, Claude Desktop, Cursor, Gemini CLI or Orca look at
your cameras and, if you allow it, control Peeper. It is off by default. Turn it on in
**Settings > Advanced > AI assistants**: **Allow AI agents (MCP)** opens a local port on this PC and gives read-only
tools (camera list, pictures, alarms, status). **Let AI agents control Peeper** adds actions (open
a camera, layout, recording, Eco mode, detection, PTZ). When you turn **Let AI agents control
Peeper** on, Peeper asks first: "Let AI agents control Peeper? They can open cameras, change the
layout, record and move PTZ cameras." The **Cancel** button has focus, so pressing Enter does not
turn it on; choose **Turn on** to confirm. Turning it off does not ask. The server runs inside
Peeper, so Peeper must be running. AI apps connect to `127.0.0.1` with a token that you copy from the same page;
nothing outside your PC can reach it. Because any program on this PC could try the port, keep the
token private and use **Regenerate** if it may have leaked. **Ask before AI actions** can be set to
**Never**, **Control** (the default), or **All**; the prompt offers **Allow once**, **Allow for this session** and **Deny**, and no answer within 60 seconds denies. Copying the token excludes it from Windows clipboard history
and cloud sync; Peeper clears it after 30 seconds only if it is still on the clipboard. Pictures an
agent asks for go to the AI app you connected.

To connect an assistant in one step, use **Copy setup for Claude Desktop** or **Copy setup for
VS Code** in **AI assistants**. Paste the copy into the assistant. The copy contains your token
and Peeper treats it as a secret, so it never shows the token on screen. After you copy, Peeper
says "Setup copied. It contains your token, so paste it only into your assistant." The Claude
Desktop setup needs Node.js (`npx`) on this PC. For other AI apps, the **Connect an AI app**
block has the settings to copy, with **Copy token** and **Regenerate**.

If the server fails, **AI assistants** shows an icon, the
word **Error** and what went wrong. Click **Restart** ("Restarts the server on another port.")
to try again on a new port. Setup steps for each AI app are in
[Peeper and AI agents](mcp.md).

## Phone apps (preview)

Peeper has a preview app for Android and one for iOS. They are for sideload only (there is no
store version), show one list of your LAN, EZVIZ and Imou cameras, and give alerts only while the
app is open. EZVIZ cloud live video is not on the phone; use the camera's LAN address for live
video. A LAN camera that answers RTSP but not ONVIF plays when you enter its RTSP path, and a
camera without a password plays when the password is left empty. How to build, install and re-sign them is in [mobile.md](mobile.md).

The phone apps show how they decode video in **Settings**:

- **Android** has a choice: **Auto**, **Hardware** or **Software**. **Auto** and **Hardware** use
  the phone's video chip when it has one for the stream. **Software** uses a software decoder,
  which works on every phone but uses more battery. If the decoder you chose cannot open, Peeper
  plays with the other kind and says why. The line under the choice shows the decoder in use,
  and changing the choice restarts the picture you are watching.
- **iPhone and iPad** show the row read-only. iOS picks the decoder itself (VideoToolbox), so
  there is nothing to choose.

To zoom a camera on the phone, pinch the picture. Drag to move around and double-tap to zoom
back out. On Android, while the picture is zoomed in, a **Sharp** chip shows that Peeper sharpens
it; tap the chip to turn the extra sharpening off or on. The same choice is in **Settings > Sharper
zoom**. The sharpening needs Android 13 or later. iOS does not sharpen the zoomed picture, so it
has no chip or setting.

## Settings

Open **Settings** from the toolbar. The left sidebar lists the tabs in this order:
**Appearance**, **Accounts & bridges**, **Areas**, **Storage**, **Video and sound**,
**Notifications**, **Gamepad**, **Shortcuts**, **Local detection**, **Start-up and updates**,
**Advanced**. The selected tab shows grouped cards and toggles on the right. To find a setting
without knowing its tab, use [Search settings](#search-settings).

Each tab title is a heading, so a screen reader can jump to it. **Apply** is the primary
button and stays off until you change something. An error shows an icon and the
word **Error**, so you do not have to rely on colour.

| Section | Setting | Notes |
|---------|---------|-------|
| **Appearance** | **Language** | **System**, **Tiếng Việt** or **English**. |
| | **Theme** | **System**, **Light** or **Dark**. The hint for **System** reads "Matches Windows when set to System." |
| | **Accent colour** | **Blue** (default), **Teal**, **Green**, **Amber**, **Rose**, **Violet**, **Graphite** or **Follow Windows accent** (blue when Windows does not report one). Applies at once. Colours for errors, warnings and success never change. |
| | **Use system title bar** | Use the standard Windows title bar for the main window and popups. |
| | **Keep popups on top of other windows** | Off by default. On: popups stay above other apps even after you switch away. Off: popups move with Peeper and go behind other apps on Alt+Tab. Alt+Tab still lists Peeper once. |
| | **Reduce motion** | Follows the Windows setting **Show animations in Windows** (Accessibility > Visual effects). When Windows turns animations off, or `reduce_motion = true` is set under `[ui]` in `config.toml`, fades and the tile spinner stop and the waiting bar stands still. |
| **Accounts & bridges** | **Peeper account** | Shows **Local mode** (the default, no account). **Sign in with Google** is optional and works only in a build with a sync service; it syncs your cameras and some settings between your PCs, end to end encrypted. Camera passwords sync while **Sync camera passwords** is on. Turning the **Cloud sync** switch off keeps Peeper in Local mode and hides sign-in. **Sign out** asks you to confirm and can also forget the sync data on this PC. See [Peeper account and sync](#peeper-account-and-sync). |
| | **Bridges** | **Manage** opens the accounts and bridges dialog, where you sign in to EZVIZ or Imou and manage bridges. See [Sign in to a cloud account](#sign-in-to-a-cloud-account). |
| **Areas** | **New area**, **Suggested areas**, **Your areas** | Group cameras by place (such as Garden or Front yard). Create, rename or delete areas, assign and reorder cameras, or accept/ignore local suggestions built from saved groups, camera names, local network, or cloud account (never applied automatically). Each camera belongs to at most one area, and linked LAN and cloud cameras count as one. |
| **Storage** | **Snapshots** | Type a full path and click **Apply**, or click **Browse…** to pick a folder. **Reset** goes back to the default. A folder on drive C: is allowed, with a warning. |
| | **Recordings** | Same rules. Empty means `<data folder>\recordings`. |
| | **Data folder** | Shows where Peeper keeps its data. Read-only, and the last item on the tab. |
| **Video and sound** | **Performance**: **Eco mode** | Off by default. Uses as little CPU and power as it can while alarms keep arriving; see [Eco mode](#eco-mode). Applies at once. |
| | **Performance**: **Decoding** | **Auto** (default), **GPU** or **CPU**; see [Decoding](#decoding). Changing it restarts the live pictures. |
| | **Performance**: **Decoding GPU** | Shown only when the PC has two or more graphics cards, and hidden in CPU mode. **System default** (default) or a card by name. See [Decoding](#decoding). |
| | **Performance**: **Sharper zoom** | **Auto** (default) or **Off**. "Sharpens a zoomed-in camera. Off uses the plain picture and the least CPU." See [Sharper zoom](#sharper-zoom). |
| | **Sound**: **Mute live audio while talking (reduces echo)** | Off by default. Mutes the talking tile while you talk; see [Audio and push-to-talk](#audio-and-push-to-talk). |
| **Notifications** | See [Notifications](#notifications). | |
| **Gamepad** | See [Gamepad](#gamepad). | |
| **Shortcuts** | See [Keyboard shortcuts](#keyboard-shortcuts). | |
| **Local detection** | See [Local detection](#local-detection). | |
| **Start-up and updates** | **Start Peeper when I sign in to Windows** | Off by default. Starts Peeper when you sign in. It shows what Windows really has, so it changes back if something else removed the entry. |
| | **Start minimised to tray** | Off by default. When Windows starts Peeper, it opens hidden in the [tray](#tray-icon). |
| | **Close button keeps Peeper running in the tray** | Off by default. Closing the window hides it instead of quitting, so detection, schedules and MCP keep running. |
| | **Check for updates automatically** | On by default. Checks at start and every 6 hours. See [About and updates](#about-and-updates). |
| | **Download updates in the background** | On by default. Downloads a found update so it is ready to install. Not in Eco mode or on a metered connection. |
| | **About Peeper...** | Opens the About dialog. |
| **Advanced** | **Log level** | **Default**, or a level. "Applies after restart." |
| | **AI assistants** | The home of the AI agent settings, which used to be the **MCP** tab. **Allow AI agents (MCP)** is off by default and opens a local port so a connected AI app can read cameras, pictures and alarms; see [AI agents (MCP)](#ai-agents-mcp). **Let AI agents control Peeper** asks before it turns on. **Ask before AI actions** is **Control** by default and asks before each call that changes something; **All** asks before every tool call and **Never** skips the question. Answers: **Allow once**, **Allow for this session**, **Deny** (also after 60 seconds). **Copy setup for Claude Desktop** and **Copy setup for VS Code** copy a ready setup that includes your token. **Connect an AI app** has the setup for Claude Code, Codex, Cursor, Gemini CLI and Orca (for Orca, paste the setup with its `Authorization` header; the URL alone does not work), plus **Copy token**, **Regenerate** and **Restart** for the server. See [Peeper and AI agents](mcp.md). |

### Search settings

The **Search settings** box sits above the tab list. Type a word and the right side shows
**Search results**: every setting whose name or tab matches all the words you typed. Click a
result to jump to its tab and clear the box, or press `Enter` to jump to the first result. If nothing matches, it says "No setting matches your search."

Matching is on plain text and ignores upper and lower case, but not accents. In Vietnamese, type
the accents ("thông báo", not "thong bao").

### Screen readers

Each popup window has its own accessibility tree. A screen reader such as Narrator or NVDA can
read and focus the controls in a popup. See [ADR-0065](adr/0065-popup-window-accesskit-layers.md).

### Map

**Map** is one screen for where your cameras are. Open it from **Map** at
the top of the camera sidebar (always there, even before you create any areas), or from
**Settings > Areas > Open map**. Click **Back to grid** or press Esc to return to the camera grid.

#### Building the map

You do not start the build. When the screen is open, there is no map yet and at least one camera
is live, Peeper starts it by itself (not when the map file is look-only, see
[Newer or damaged map file](#map-privacy-and-learned-paths)). With no live camera the screen says "No camera on the map
yet" and waits.

- **Scanning:** The card shows how many cameras are done, for example "2 of 4 cameras", and a
  progress bar. Cameras that can turn may look around first (see [Cameras that turn by
  themselves](#cameras-that-turn-by-themselves)). Peeper then takes a few pictures from each
  camera, places the cameras and draws the map. With no saved map, the map appears when the scan
  is done. With a saved map (a **Re-scan**, or a scan after a camera was added), that map stays on
  the screen while the scan runs, and you can only look at it: zoom and pan work, but moving a
  camera, placing one by hand, changing a heading, field of view or reach, **Undo** and zone edits
  do not, and an edit that is open on the map ends without saving. The card with **Stop scan** is
  beside the map and says so. Click **Stop scan** to cancel. A cancelled scan does not start again
  by itself until a camera goes live that was not live when it started.
- **Result:** The card says how many cameras were placed, for example "Placed 3 of 4 cameras."
  It also says how many were offline and skipped, had night pictures, gave no picture, or did not
  show enough ground. A camera that gave no picture may need to be opened once in Peeper first.
- **Try again in daylight:** If a camera only gave night pictures, click **Try again in daylight**.
  Peeper builds the map again at 10:00 and says so. Click **Cancel** to drop the retry.
  Closing Peeper drops it too.
- **Scan stopped:** If the build fails, a red banner says "Scan stopped: the map could not be
  built." Click **Retry**. If a map was already saved, it stays on the screen under the banner, and a
  card says "This scan made no new map. The map shown is the last saved one."; a second card,
  "What happened", appears when the scan counted cameras or has something to tell.
- **Re-scan:** With a map on the screen, **Re-scan** in the toolbar builds it again.

The pictures this step takes are temporary (see [Privacy](#map-privacy-and-learned-paths)).

#### Cameras that turn by themselves

While the Map is open and **Auto-turn to scan** is on (the default), a camera that can turn (PTZ)
may turn by itself to look around, one camera at a time. The Map does not ask first. It names the
camera that is turning. Peeper only does this with a camera that is live, has a saved position (two
if it can only turn to saved positions), is not being recorded by Peeper and has no finished scan
yet, and never in Eco mode.

- **Where it goes back to:** When the scan ends, Peeper sends the camera to its first saved
  position. That may not be where it pointed before.
- **To stop it:** Click **Stop scan**. The camera goes back to its first saved position, and no
  camera turns by itself until you leave the Map and open it again. Peeper then goes on to build
  the map from new still pictures, with no camera turning; click **Stop scan** again to cancel that
  too. Turning on Eco mode also stops the scan and sends the camera back, and so does a
  Peeper recording that starts on that camera.
- **After you stop it or move it:** Peeper does not scan that camera by itself again. When you open
  the Map again, other cameras that have no finished scan may still turn.
- **If you leave the Map:** The camera that is turning finishes and goes back. No other camera
  starts.
- **If you move a camera yourself:** Moving any camera ends the scan. The camera you moved stays
  where you put it. If you moved a different one, the camera that was turning goes back.
- **If a scan fails or is cut short:** This includes a scan ended by Eco mode, by a recording or by
  moving a different camera. Peeper may try that camera again 20 hours or more later, while the Map
  is open. It tries each camera at most three times in all.
- **To turn this off:** Turn off **Auto-turn to scan** in **Settings > Local detection**. It is
  on by default.
  - If the Map is scanning with a camera at that moment, the scan stops as with **Stop scan**: the
    camera ends the step it is in and goes back to its first saved position. A camera that has not
    moved yet stays where it is. A scan you started yourself goes on.
  - Scans and maps Peeper already has are kept.
  - If Peeper closed or crashed during a scan and a camera was left turned away, Peeper still sends
    it back once when you open the Map. It does not do this while Eco mode is on. With this setting
    off, the end of Eco mode does not send the camera back either: open the Map again.
  - The setting only covers scans the Map starts by itself. A camera can still turn for another
    reason, such as a preset schedule or its own auto-tracking.
  - When you turn the setting on again, a camera whose scan was stopped this way is not scanned by
    itself again. Cameras whose turn had not come yet can be scanned the next time you open the Map.

#### Reading the map

The map is drawn in relative coordinates, not on a street map.

- **Zoom:** Use **Zoom in**, **Zoom out** and **Fit** at the top right of the map, or scroll or
  pinch to zoom at the pointer. Drag to pan. With the map focused, `+` and `-` zoom, `0` fits the
  map and the arrow keys pan.
- **Scale:** The bar at the bottom right shows a length with its error, for example "5 m · ±10%"
  (good) or "~5 m · ±30%" (fair). When the scale is low there is no bar and the map says "Scale
  unknown, scale bar hidden".
- **Legend:** The legend lists what the map draws: the defined field of view, inside and outside
  cameras, "Reach unsure" (a dashed cone where the far part is a guess), "Direction unknown",
  "PTZ sweep range" (only when a wedge is drawn, see **Turning range of a PTZ camera**) and drawn
  blind spots. Under the legend, a line says "Up = reference direction · Relative
  coordinates": up on the map is the home direction of the camera the map starts from,
  not north.
- **Cameras:** Each camera is a chip with its name. "Fair" on the chip means that its place is an
  estimate; "100%" means that you set or confirmed it. A camera whose place is too unsure is not
  drawn: it waits under **Not on the map yet**. Drag a camera to move it, or select it and use the
  arrow keys. An arrow shows which way the camera looks; it is dashed and faded when Peeper only
  guesses.
- **PTZ cameras:** The arrow follows the camera when Peeper reads its pan, for example after a
  saved position that is on the map. After a move Peeper cannot follow (a manual move, tap to
  point, or a scan step between saved positions) the camera shows a "?" and a grey cone, and says
  "moved, direction unknown". Peeper never moves a camera to draw the arrow. If a camera does not
  report its position but has a finished scan, Peeper may open its stream for a few seconds and
  compare the picture with that scan. It does this while the Map is open: after Peeper moves the
  camera, when the picture changes suddenly, and otherwise about once a minute or less often. It
  does not do this in Eco mode.
- **Turning range of a PTZ camera:** When a scan measured how far a camera turns, a light amber
  wedge with a dashed edge and a hatch lies under its cone. It is measured from the home direction
  of the camera, so it can reach further to one side, and shows what the camera saw while it
  turned, edge to edge: its field of view is already inside it. A live heading moves the cone only,
  not the wedge. When the camera's place or its home direction is only a guess, the wedge has no hatch.
  When the range is rough or unknown there is no wedge, and the camera card says "Turning range: unknown".
- **Blind spots:** Places no camera covers are drawn as "Drawn blind spot" boxes. The side panel
  lists them with their size. Type a name in **Name this spot** to keep it.

#### Cards beside the map

- **Low confidence:** Shown when the scale is unknown. The far part of every view is dashed and
  the scale bar is hidden. The card can name the cameras whose reach Peeper is least sure of.
- **Summary:** "N/M cameras placed", how many need a look, and how many have a good, fair or low
  position. A camera with a low position is not drawn; it is under **Not on the map yet**.
- **Camera:** Shows the selected camera, or the first one on the map. The title ends in "PTZ" for a
  camera that can turn, and that camera has a dashed ring on the map. **Position** says whether
  the place is **Auto**, **Owner** or **Default**, and how sure it is (Fair, or 100% for your
  own answer). Click **Confirm** to accept it, or **Change** to select the camera so you
  can drag it or use the arrow keys.
  **Heading** says which way the camera looks on the map, for example "Facing right · 90°". Click
  **Change**, then click the map where the camera looks, or turn the arrow with the arrow keys and
  press Enter. Esc cancels, and **Undo** takes the change back. This changes the map only: the
  camera does not move. For a PTZ camera it is the direction of its home position.
  **Turning range** (PTZ cameras only) says how far the camera turned in the last scan, for example
  "about 180°", with how sure that is and **Auto**, or "unknown". It has no
  **Confirm** or **Change**: it is what the scan measured.
  **Field of view** is how wide the camera sees, in degrees, and **Reach** is how far, in metres.
  Click **Confirm** to keep the value Peeper shows, or **Change** to type your own: 20° to 130° for
  the field of view, 3 m to 30 m for the reach. Enter, Tab or a click elsewhere saves the number;
  Esc cancels. A number outside the range is not saved, and the card says which range is allowed.
  - Your value says **Owner** and 100%. Peeper uses it instead of its own estimate, and keeps it
    when the map is built again.
  - You cannot go back to the automatic value, and there is no **Undo** for these two. To correct
    a value, click **Change** again and type another number.
  - When **Field of view** says **Default**, the value is a usual one for a camera, not measured on
    yours. If Peeper's value is outside the range, there is only **Change**.
  - While the scale of the map is unknown, **Reach** shows no metres and has no **Confirm** or
    **Change**. A reach you set earlier is kept.

  When the map is unsure of a camera, the card also has **Take more photos** and **Place by
  hand** (see "Not on the map yet").
  **Indoor / outdoor** works the same way: **Confirm** keeps the guess, **Change** opens a
  question, "Is the Gate indoors or outdoors?", with **Indoors**, **Outdoors**,
  **Skip, keep as is** and **Confirm**. The question opens on the side of the camera where it
  covers no camera or area name, or, when no side is free, where it still fits the map. A message of
  two lines tells you what changed ("Gate set to indoor." and "Source changed to Owner (100%).") and
  offers **Undo** (or Ctrl+Z). When the answer is unsure, the card shows **Inside** and **Outside**
  buttons.
- **Why it matters / What changes:** Above the camera's facts, while the question "indoors or
  outdoors?" is open, **Why it matters** gives the reason for the guess. It adds that indoor
  and outdoor cameras are drawn differently on the map, and that for now both count toward the
  viewed area and the blind spots. After you answer, **What changes** says "Gate is now drawn as
  an indoor camera. Later scans will not overwrite your choice." (or an outdoor camera). A camera
  that is not on the map gets neither card.
- **Area and distance:** Under the camera card, pick an **Area** for the camera. Under **Known
  distance to**, choose another camera, type the **Distance (m)** and confirm. The other camera
  moves to that distance. The line says "Saved: 12 m" or "Not saved."
- **Not on the map yet:** A camera that Peeper cannot place is listed with the reason, for example
  "Nothing links it to the other cameras yet". Open it to set a known distance to another camera,
  or use one of these buttons:
  - **Take more photos** takes new pictures of every camera and works the map out again. Taking
    them moves no camera.
  - **Place by hand** shows the outline of the camera on the map. Click where the camera is, or
    move the outline with the arrow keys (Shift for bigger steps) and press Enter. Esc or
    **Cancel** leaves the map as it was. A camera you placed stays there when the map is built
    again.
- **Live stories:** With **Tracking story** on, stories that are running show here. See
  [Tracking story](#tracking-story). Where people may go next is described in
  [Predictions on the map](#predictions-on-the-map).

#### Predictions on the map

The Map can show where a person may go next. It uses the live tracks of your cameras and the paths
learned by the [tracking story](#tracking-story), so detection and **Tracking story** must be on.
A prediction is an estimate from earlier walks, not a promise.

- **Turn it on or off:** Use the **Prediction** switch in the Map toolbar. It is on by default and
  counts for this PC only. Off hides the predictions; Peeper goes on learning. With **Tracking
  story** off there are no predictions, whatever this switch says. The information button beside
  it, **About prediction**, explains the state and lists predictions that are not drawn on the map.
- **Inside one camera's view:** A fading path with an arrow head shows where a person may walk in
  the next 2 seconds. It is for people only, not for vehicles or animals.
- **Between cameras:** While Peeper is still learning a path, a dashed line and "Learning 5 of 20"
  show how many of the 20 walks it needs it has seen. After that a coloured band shows the path,
  with a label such as "Likely · Yard · 60% · 8-15 s": the share of earlier walks that went there,
  and how long they usually took. "Possible" is less likely than "Likely". When the usual arrival
  time has passed, the band goes away and an "Overdue" label stands at the next camera.
- **In the side panel:** The panel lists the same predictions in words. Places that are not a
  camera show only there: "Maybe in the blind spot near Gate", "Left the site", "Indoors" and
  "Standing still". One person has at most three predictions.
- **When a camera's place is rough:** A rough place alone does not stop a prediction, so what is
  drawn can be as far off as the camera is. To draw a path inside a view, or the exact spot where
  a person comes in or goes out, Peeper also needs a direction, height, tilt and field of view it
  trusts. Without them the path inside the view is not drawn, and the label can give the reason
  "The camera position and viewing direction are not trusted".
- **When the next camera is not on the map:** That prediction is not drawn on the map. If the
  camera has a row under **Not on the map yet**, the prediction shows beside that row. If it has no
  row, the side panel lists it.
- **When nothing is predicted:** Peeper makes no prediction from a camera that was moved off its
  place or that sends too few frames.
- **Privacy:** Live predictions stay in memory only, for 10 minutes at most, and are never saved.
  What Peeper learned about paths is kept on this PC, see
  [Map privacy and learned paths](#map-privacy-and-learned-paths).

#### Areas

- **New area** in the header opens a name field. Click **Create** to add it, or **Cancel**.
- **Manage areas** opens **Settings > Areas**, where you rename or delete areas.
- Above the map, one chip per area shows the name and its cameras, for example "Garden · 2
  cameras". Click a chip or the area on the map to rename it. Press Esc or **Close** to leave.
  Areas on the map change shape when a camera moves.
- Areas that have no camera on the map yet are listed as "Not on the map yet".
- **Suggestions:** From where cameras sit on the map, Peeper may suggest areas. Click **Accept**
  to create one or **Ignore** to dismiss it for this session. Nothing is applied by itself.

#### Measure turning range

Until a PTZ camera's turning range is measured, the side panel says where it looks on the map is
a guess. Click **Measure turning range** under that camera and answer the question. The camera
turns left until it stops, then right until it stops, and then comes back: to its home position
if it has one, else as close as Peeper can get it. The panel shows each step, and **Cancel** stops
the camera and, if it has already turned, sends it back. The result is kept on the map, for example "Gate turns 340
degrees, left 170, right 170." The recording of that camera may show the sweep. Peeper does not
measure while a panorama scan runs, while that camera is recording or while it moves to a saved
position, and it measures only one camera at a time. If you move the camera yourself, the
measurement stops and the camera is not sent back. The camera must be on the map.

#### Map privacy and learned paths

- **Where it is kept:** The map is saved on this PC in `sitemap\site.json`. Peeper does not send
  the map or its pictures anywhere. For a camera you reach through its maker's cloud, the video and
  the commands that turn it go through that cloud, as they do in the camera grid.
- **Pictures:** The build takes a few pictures from each camera and deletes them when it ends,
  fails or is cancelled. When a camera turns to look around, Peeper keeps the pictures and the
  panorama made from them on this PC, in the `scans` folder of its data folder. It covers the
  people and vehicles it finds before it saves a picture, but it can miss some. When a scan that
  the Map started finishes, Peeper deletes the older scans that the Map started for that camera.
  Until then, pictures of stopped or failed scans stay. Scans you start yourself always stay.
- **Forget learned paths:** With **Tracking story** on, Peeper learns how people walk between
  cameras: where they enter and leave a picture, travel times and counts. Click **Forget learned
  paths** in the toolbar, then **Forget** to delete it (**Cancel** or Esc keeps it). Turning
  **Tracking story** off or removing a camera deletes it too. See [Tracking
  story](#tracking-story) and "Learned paths" in [PRIVACY.md](../PRIVACY.md).
- **Newer or damaged map file:** If the saved map was made by a newer Peeper, you can look at it
  but changes are not saved, **Re-scan** is hidden, and **Confirm**, **Change** and **Retry** are off. If the
  file cannot be read, Peeper says so, leaves it as it is and builds no new map.

### Sharper zoom

When you zoom into a camera picture (scroll or pinch on a tile) past about 1.25x, Peeper
makes the zoomed picture sharper. With **Sharper zoom** on **Auto**:

- Peeper decodes only the zoomed part of the camera picture at the tile size, so you see the
  camera's own detail instead of an enlarged small picture. The sharper picture follows about
  0.15 s after you stop zooming or panning.
- The tile you work with (fullscreen, or the tile you last zoomed) uses a finer scaling
  filter. If the PC falls behind, Peeper drops back to the plain filter for a few seconds.
- A zoomed tile is drawn with a light sharpening filter.

If **Local detection** is on for a camera, Peeper still decodes that camera's whole picture,
because detection must see all of it. Only the sharpening filter applies to its zoomed tile.
Recordings and snapshots always keep the whole picture.

An unzoomed tile costs nothing extra. Choose **Off** to use the plain picture and the least
CPU.

A zoomed tile shows its zoom level at the top right. Under it, a **Sharp** chip says Sharper
zoom is working on that tile. If the sharpening filter cannot run on your graphics card, the
chip says **Sharp: decode only** (only the zoomed decode helps) or **Sharp unavailable** (Local
detection is on, so nothing sharpens). Click the chip to turn Sharper zoom off. To turn it back
on, right-click the zoom level and tick **Sharper zoom**, or use **Settings > Video and sound**. Click
the zoom level, or choose **Reset zoom** in its right-click menu, to zoom back out.

A folder you enter or pick must be a full path such as `E:\Peeper`. Peeper rejects relative
paths ("Enter a full path (e.g. E:\Peeper)."). A folder on drive C: is allowed, but Peeper warns
you: "This folder is on drive C:. Recordings can fill the system drive and slow Windows down."

### Browse for a folder

Each storage folder has a **Browse…** button next to **Reset** and **Apply**.

1. Click **Browse…**. The Windows folder dialog opens. Peeper keeps running while it is open, and
   both **Browse…** buttons stay off until you close the dialog.
2. Pick a folder and confirm. Peeper puts the path in the field and applies it, as if you had
   clicked **Apply**. If the folder is not allowed (for example, it is not a full path), the field
   shows the same message as for a typed path. A folder on drive C: is applied, with the warning.
3. If you cancel the dialog, nothing changes.

The text field stays editable, so you can still type or paste a path and click **Apply**.

### Cameras with the same name

When two cameras in a list have the same name, Peeper adds only what it needs to make the
names differ. It adds where the camera comes from (its bridge, or LAN), then the last four
characters of its ID. For example, a LAN camera and a bridge camera both named Garden show as
`Garden · LAN` and `Garden · ezviz`; two Garden cameras on the same bridge show as
`Garden · …1234` and `Garden · …5678`. Cameras with a unique name show only the name. Peeper never
shows a full serial, ID or IP address in these lists.
This applies to **Notify for cameras** in **Settings > Notifications**, **Settings > Areas**, and to the camera list in
**Preset schedule**.

### Decoding

**Settings > Video and sound > Decoding** chooses which part of the PC turns the camera stream into a
picture.

- **Auto** (default) uses the graphics card (GPU) when it can decode the stream, and the CPU
  otherwise. It switches without a warning.
- **GPU** always tries the graphics card. If the card cannot decode a stream (for example the
  codec is not supported, or the driver fails), that camera plays on the CPU so you still see
  video, and the status line says why in a warning colour. Peeper tries the card again the next
  time the stream opens, for example after a reconnect.
- **CPU** never uses the graphics card. Use it if video glitches or the colours are wrong.

**Decoding GPU** appears only when the PC has two or more graphics cards, and it is hidden when
**Decoding** is **CPU**. **System default** (the default) lets Peeper pick the first graphics
card, as before. Pick a card by name to use it instead. The choice is kept across restarts. If
that card is not there any more (for example you removed it), Peeper uses the default card and
the line says "Chosen GPU not found".

The line under the setting starts with "Now:" and shows what is really in use, for example
"Now: GPU (NVIDIA GeForce RTX 3060) on all 4 cameras". When some cameras are on the CPU it says
how many and why, for example "Now: GPU (...) on 3 of 4 cameras; 1 on CPU: H.265 Main 10 not
supported by this GPU". Press `F3` over the grid to see the decoder of each tile in its debug
overlay: the card name when it uses the GPU, or **CPU** and the reason.

Changing **Decoding** or **Decoding GPU** restarts the live pictures so the change applies at
once. A camera that is recording or talking keeps its decoder until its picture opens again,
so the recording is not cut.

## About and updates

Open **About Peeper** from the **About** button at the bottom of the navigation rail or from
**Settings > Start-up and updates > About Peeper...**. It shows the logo, app name, version,
licence (`MIT OR Apache-2.0`), and a **Copy version info** button that copies the app version,
OS/architecture and build type (with no personal data or file paths) for bug reports.

Under **Project** and **Policies and licences**, Peeper links to its official GitHub pages
(**Repository**, **Documentation**, **Release notes**, **Report a bug**, **Request a feature**,
**Security policy**, **Privacy**, and **Licence** — opened over HTTPS only in your browser) and
**Third-party licences** (opens `THIRD_PARTY_NOTICES.md`, next to `peeper.exe`). Every link in
**About** looks the same, and each group has a proper heading so a screen reader can jump to it.

**Check for updates** asks GitHub for the newest release of Peeper. When **Check for updates
automatically** is on, Peeper also checks when it starts and every 6 hours; that automatic check
says nothing unless a newer version exists.

When an automatic check finds a newer version and **Download updates in the background** is on,
Peeper downloads the installer into `<data folder>\updates` without asking. It does not do this
in [Eco mode](#eco-mode) or on a metered connection (a phone hotspot or a data plan); then it
shows a notice and you download it from the update dialog. An interrupted download carries on
where it stopped. Before Peeper keeps the file it checks the SHA-256 published with the release,
that the file is a Peeper installer, and its signature (see
[The signature check](#the-signature-check)); anything else is deleted.

When the download is ready, a notice, a dot on the **About** button and a Windows notification
say **Peeper X.Y.Z is ready to install**. Click any of them to open the one update dialog. Its title is
"Update Peeper" and it says "Peeper {version} is ready to install". It shows your current
version, the installer size, a plain list of **What's new** (release notes without markup),
the download progress and a line that says the installer's signature and SHA-256 are checked
before it runs. The **About** dialog also has a **View update** card that opens the same
dialog. Its choices are these.

- **Install and restart** is the main button. Its label says what it does and changes as it
  works: **Downloading...**, then **Restarting...**. It closes Peeper (cameras and cloud connections stop cleanly), installs
  the update silently into the folder Peeper runs from and starts Peeper again. Your data and
  settings stay. If the install fails, Windows puts the old version back, Peeper starts again
  and tells you the error code and where the install log is (`<data folder>\logs`).
- **Later** closes the dialog. The update waits until you install it.
- **Skip this version** closes the dialog and forgets this update. Peeper does not remind you
  about it again and tells you only when a newer version comes out. **Check for updates** in
  **About** still shows it if you change your mind.

A developer build (one built from the source code) never installs updates by itself. Its update
dialog says so and has a **Download** link to the release page instead.

### The signature check

Once the maintainer's key is in place, every Peeper release is signed by its maker with a minisign
key. Peeper then has the matching public key built in, and it installs an update only when the installer's signature (the `.minisig` file
of the release) verifies with that key and names that exact installer. The SHA-256 is checked as
well, but it only shows that the download is whole; the signature shows that the file comes from
the maker of Peeper and not from someone who got into the download page. Until the key is in
place, Peeper has no key built in and installs no update by itself: the update dialog says so and
links the release page.

When the check fails, Peeper installs nothing, deletes the file and says why in the update
dialog, with an **Open the release page** link:

- **This release has no signature, so it was not installed.** The release has no `.minisig` file.
- **The installer's signature is not valid, so it was deleted and not installed.** The signature
  is damaged, was made with another key, is for another file, or the installer was changed.
- **This build cannot check release signatures, so it does not install updates.** This copy of
  Peeper has no release key built in (a build made before the key was set).

**Open the release page** opens the release on GitHub in your browser, so you can download the
installer yourself. Check it first, as below, before you run it. If the signature of an official
release is reported as not valid, do not install it by hand either; report it as described in
`SECURITY.md`.

To check a download by hand, install [minisign](https://jedisct1.github.io/minisign/), put the
installer and its `.minisig` file in one folder and run:

```
minisign -Vm Peeper-<version>-x64.msi -P RWTZj7ck4moMkVp5vfICFI8mbvaEfrBzpPVbGx6gXHXmI7yLdnHFbB/H
```

The key after `-P` is the owner's public key. Compare it with the one printed in `SECURITY.md` in the
Peeper repository on GitHub before you trust it. minisign must say `Signature and comment signature verified`, and the trusted
comment it prints must contain `file:Peeper-<version>-x64.msi`, the name of your file. The
`.sha256` file is not a proof of origin: it is on the same page as the installer.

### Results of a manual check

The results of a manual check:

- **Peeper is up to date.** You have the newest version.
- **Peeper X.Y.Z is available.** Read **What's new**, then press **Download and install**.
  Peeper downloads and checks the installer, then installs it as above.
- **Cannot reach GitHub / GitHub is limiting requests / No release has been published yet.**
  Nothing changed. Try again later.

Peeper only talks to the GitHub releases of its own project, over HTTPS. Prereleases and drafts
are ignored. Nothing installs unless you press the button. A copy of Peeper you copied by hand
(without the installer) is updated in its own folder the same way.

## Where Peeper keeps your data
All state lives in one data folder:

- By default it is `data` inside the folder where `peeper.exe` is installed.
- If the environment variable `CAMDECK_HOME` is set and not empty, Peeper uses that folder
  instead.

You can see the active path in **Settings > Storage > Data folder**.

```text
<data folder>
  config.toml        cameras, folders, notifications, gamepad and bridge settings
  layout.toml        grid size, tile assignments, and floating popup window positions
  import-done.toml   marks the one-time EZVIZ Studio import as done
  logs\              log files
  bridges\<id>\      per-bridge working data
  toast-cache\       small pictures for Windows notifications (pruned automatically)
  preset-thumbs\     local JPEG preview thumbnails for PTZ presets (bounded, pruned automatically)
  notify-seen        when Peeper last ran, for the startup summary
  snapshots\         default snapshot folder
  recordings\        default recording folder
```

Passwords, verification codes, session tokens and app secrets are not in these files. They
are in Windows Credential Manager. The installer never packages the data folder, and
upgrade and uninstall leave it in place, so back it up if you move to a new PC. Credentials
do not move with the folder; you enter them again.

If Peeper cannot write to the data folder on start, it shows **Cannot write to data
folder:** with the path and exits. Make the folder writable, or set `CAMDECK_HOME` to a
folder you can write to. If Peeper lives in a protected location such as `Program Files`,
use the per-user MSI default or set `CAMDECK_HOME`.

## Troubleshooting

### A tile shows "Can't connect" or never shows video

1. Check the camera is on and on the same network. Open its address in the Add camera
   dialog and click **Test**.
2. **EZVIZ:** RTSP must be turned on in the EZVIZ app. The password is the 6-character
   verification code on the camera label, or your custom code.
3. **Imou/Dahua:** the password is the Safety Code on the label, or your custom device
   password.
4. Check the RTSP port and the paths under **Advanced**.
5. Wrong password or code shows "Wrong password or verification code. Update it and retry."
   Enter it again. Peeper does not retry a wrong password by itself.
6. A tile hidden by Playback, a minimised window or Eco mode does not retry in the background.
   It tries again as soon as it is on screen, and after the network changes or the PC wakes.

### Video glitches or colours are wrong

Open **Settings > Video and sound** and switch **Decoding** to **CPU**. If you have more than one graphics
card, you can first try another card with **Decoding GPU**. The line under **Decoding** says what
Peeper is using now and, when a camera is on the CPU, why. See [Decoding](#decoding).

### "FFmpeg missing"

The FFmpeg DLLs must sit next to `peeper.exe`. Reinstall Peeper with the MSI. If you built
from source, run `scripts\package.ps1` and start `peeper.exe` from the package folder.

### "Credential store unavailable" or "Could not save password"

Peeper keeps secrets in Windows Credential Manager. Check that the service is available and
that your user can write to it. Without it, Peeper can use a code for the current session
only and nothing is written to disk.

### A cloud bridge shows Crashed, Retry or Disabled

Open **Accounts & bridges**. Hover the state to see the log path (**Log: {path}**) and read
the log. The log holds today's lines; the previous day is next to it as `bridge-<id>.log.1`.
After the cause is fixed, click **Connect**. See [Bridge states](#bridge-states).

### Sign-in says "Sign-in session expired"

Start the sign-in again. For EZVIZ, you may be asked for the picture code and the SMS or
email code again.

### No picture or no recordings in Playback

Playback needs a cloud-connected camera with an SD card. When Peeper knows the camera has no
card, the **SD card** source is greyed with "No SD card" and the empty view says so. Peeper checks
again each time you open Playback (at most every 30 seconds), so after you insert a card, close and
reopen Playback. LAN cameras do
not support it yet, and cloud recordings cannot play in Peeper yet.

### Peeper will not start

If a message says **Cannot write to data folder:**, see
[Where Peeper keeps your data](#where-peeper-keeps-your-data).

### Where are the logs?

In `<data folder>\logs`. Bridge logs are written under the same folder. To raise detail,
set **Log level** in Settings and restart, or set the `CAMDECK_LOG` environment variable
(it overrides the setting). Logs never contain passwords, verification codes or tokens. If
you share a log, still read it first.
