# Privacy

This page says what Peeper stores on your device, what it sends over the network and to whom,
and how to delete it. It describes the code in this repository. If the code and this page ever
disagree, the code wins, and the page is a bug: please report it.

## In short

- Peeper needs no account. It has no telemetry, no analytics and no crash reporting. Unless you
  sign in to the optional Peeper account, the project receives nothing from your copy of Peeper.
- Your cameras, settings, snapshots, recordings and logs stay on your device. If you sign in to
  account sync, your camera list and some settings are also uploaded, encrypted (see below).
- Passwords, codes and tokens are kept in the system secret store, never in a file. If you
  choose Easy mode for account sync, the sync server also keeps your recovery code, and the
  server operator can read your synced data. You choose Easy or Strict yourself at first sign-in.
- Peeper talks to the network only to reach your cameras, the vendor clouds of accounts you
  added yourself, GitHub to check for updates, and the Peeper sync service if you sign in.

## What Peeper stores on your device

### Windows

Everything is kept in the data folder. That is `data\` next to `peeper.exe`, or the folder in
the `CAMDECK_HOME` environment variable if you set it. With the installer, `peeper.exe` is in
`%LOCALAPPDATA%\Programs\Peeper`.

| What | Where | Content |
|------|-------|---------|
| Settings | `config.toml` | Camera names and addresses, rooms, layout choices, schedules, detection areas, shortcuts, and settings. No passwords. When you press **Sign in with Google**, the `[sync]` table also stores your Easy or Strict choice and the time you made it (UTC). It stays on this PC until you delete it. |
| Layout | `layout.toml`, `import-done.toml` | The grid and whether an import already ran. |
| Logs | `logs\` | One app log per day; the last 7 days are kept. Each bridge has its own log, capped at 10 MB per day. Logs can contain camera names, host names and IP addresses. Peeper tries to keep passwords, tokens and the secret parts of URLs out of the logs. Do not share logs in public without reading them first. |
| Bridge data | `bridges\<bridge>\` | Working data of a cloud bridge. The bridge protocol forbids passwords and tokens here; those go to the secret store. |
| Snapshots | `snapshots\`, or a folder you choose | Pictures you take. |
| Recordings and clips | The snapshot folder, or a folder you choose | Video you record or export. |
| Alarm pictures | `toast-cache\` | Small copies of alarm pictures for notifications. Old ones are deleted when Peeper starts. |
| Update files | `updates\` | Downloaded installers and the install log. |
| 2D map | `sitemap\site.json`, `sitemap\stills\` | Where your cameras stand on the map, what they cover, and the blind spots with the names you gave them. For each camera: its id, height, direction, tilt, field of view and lens distortion. For a PTZ camera, also how far it can turn, when known. The scale of the map, and when it was built. The corrections you made on the map: where a camera stands, which way it points, its field of view, how far it sees, and whether it is inside or outside. The map is built the first time you open **Map** with a live camera, and again when you click **Re-scan** or ask for a retry. To build it, Peeper takes a few pictures from each camera, runs person detection on them on this PC (nothing about people is saved), and deletes them when the build ends, fails or is cancelled. |
| Camera scans | `scans\` | Pictures that Peeper takes while a PTZ camera turns, the panorama made from them, and details of the scan. You can start a scan yourself, and the Map can start one while it is open. Peeper covers the people and vehicles it finds before it saves a picture, but it can miss some. When a scan that the Map started finishes, Peeper deletes the older scans that the Map started for that camera. Until then, pictures of stopped or failed scans stay. Scans you start yourself always stay. |
| Learned paths | `sitemap\learned.json` | Only while story tracking is on (it is on after a first install; an update keeps your setting). Counts that the 2D map learns about how people, vehicles and animals move between your cameras. See "Learned paths" below. |
| Small markers | `notify-seen`, `detect-gpu-loading.marker` | A time stamp and a start-up flag. |

Secrets are stored in Windows Credential Manager, protected by your Windows sign-in. Their
names start with `camdeck/`. They are: LAN camera passwords, values a cloud sign-in returns
(such as session tokens), camera encryption keys or verification codes, and the token of the
local MCP server. Peeper keeps your EZVIZ password (with the account and region) and the Imou
app ID and app secret only while **Sync camera passwords** is on, so your other devices can sign
in; with the switch off it uses the EZVIZ password once to sign in. Codes you
type during sign-in (SMS, email, captcha) are used once and not stored. See
[SECURITY.md](SECURITY.md) for details.

Motion and person detection runs on your PC with a model that ships with Peeper. No picture is
sent anywhere for detection.

#### Learned paths

Story tracking is on when you install Peeper for the first time. An update does not change your
setting, so it stays off if it was off before. You can turn it on or off in Settings. While it is
off, Peeper keeps no tracks or stories and learns no paths. While it is on:

- **What it uses:** the boxes that local detection on this PC draws around people, vehicles and
  animals. From them Peeper follows each one through a camera's view (a track) and notes when one
  leaves a view and may have shown up on another camera (a story).
- **What stays in memory:** tracks and stories. Peeper never writes them to disk. It drops each
  one after about 10 minutes at most, also when its camera is no longer analysed. Turning story
  tracking off or closing Peeper drops them all.
- **Clothing colours:** used when you install Peeper for the first time; an update does not turn
  this on. While `story_appearance` is on in `config.toml`, Peeper also compares the colours of
  people to tell them apart, on live video and in the pictures it takes to build the 2D map. To
  stop this, remove `story_appearance` from `config.toml` or turn story tracking off. The colours
  come from the whole box around a person, so skin, hair and some of the background are in them.
  They stay in memory only.
- **What predictions use:** the prediction layer on the Map shows two things. For a person in view,
  it uses the live point where their feet touch the ground, their speed, the frame size of the
  picture, and the camera's pose (where it stands, its height, direction, tilt, field of view and
  lens distortion) to show where they may walk in the next 2 seconds. For someone who left a view,
  it uses the zone where they left, the time since then, the frame size and pose of the cameras,
  and two of the counts described below: how often a track ended in that zone, and the travel
  times from it to other zones. The counts of where a track probably went are not used. From these
  it shows which camera they may reach next and when. While Peeper cannot follow people on a
  camera, because it was moved or is analysed too slowly, it makes no prediction from that camera.
  A prediction is a guess.
- **How long predictions stay:** foot points, speeds and the drawn predictions stay in memory only,
  for about 10 minutes at most. They are never saved.
- **How to hide predictions:** the **Prediction** switch on the Map toolbar is on by default, but
  the layer shows only while story tracking is on. Turning the switch off hides the layer; tracking
  and the counts below go on until you turn story tracking off.

Peeper writes the counts to `learned.json` in the `sitemap` folder of the data folder, so that it
still knows the usual paths after a restart.

- **What it holds:** the ids of your cameras; the zones learned for each camera view, with how
  often a track started or ended there; how many times someone or something moved between two
  zones, counted by travel time in 1-second steps; and, for each exit zone, how many times a track
  ended there and where it probably went: left the site, indoors, or standing still.
- **What it never holds:** no person or track ids, no appearance data, no time stamps or time
  of day, and no pictures. It cannot tell who walked or when.
- **Where it goes:** nowhere. It stays on this PC and is not synced, not sent and not read by
  MCP.
- **How to wipe it:** turn story tracking off, which deletes the file. Press **Forget learned
  paths** on the Map toolbar to delete it and reset what the map has learned so far. Remove a
  camera, which drops that camera's zones and counts (a camera removed while Peeper was closed is
  dropped the next time Peeper starts with story tracking on). A file that is locked when you wipe
  it is deleted again a minute later.

If you use **Import from EZVIZ Studio**, Peeper reads that app's profile from your user folders
to copy the camera list. It does this only when you start the import.

### Android and iOS

- Settings and logs are in the app's private storage.
- Secrets are in the Android Keystore or the iOS Keychain. On iOS they stay on this device and
  are not in backups. On iOS they also stay after you delete the app (see below).
- On Android, app data is excluded from cloud backup and device transfer.
- Snapshots you take are saved to your photo library or gallery. On iOS Peeper asks for "add
  only" access, so it cannot read your other photos. On Android 10 and later it needs no
  permission for this; on older Android it asks for storage access.
- The Android app asks only for internet access, Wi-Fi state and multicast (to find cameras on
  the local network), and storage access on Android 9 and older (to save snapshots).

## What leaves your device, and to whom

| Destination | When | What is sent |
|-------------|------|--------------|
| Your cameras on the local network | When you add a camera, open it, or search the network | Normal camera protocol traffic (WS-Discovery, ONVIF, RTSP) and the camera's password. Many cameras only support these protocols without encryption, so others on the same network may be able to see this traffic. |
| EZVIZ cloud (servers under `ezvizlife.com` and `ezvizru.com`) | Only after you add an EZVIZ account | Your sign-in details and the requests needed to list cameras, play video and control them. For a PTZ camera that you also added on the local network, Peeper reads its saved preset list from EZVIZ to fill in blank preset names. This read is on by default (there is no switch for it): it sends the camera's serial number and your EZVIZ session to EZVIZ, happens only while a preset name is blank, and at most every 10 minutes per camera (a failed read is not retried sooner). Only the names are kept. A camera added only through the EZVIZ account does not have its presets read, unless the test setting `CAMDECK_EZVIZ_CLOUD_PRESETS` is turned on. EZVIZ handles this data under its own privacy policy. |
| Imou cloud (`openapi.easy4ip.com`) | Only after you add an Imou account | Your own Imou Open Platform app id, and the requests needed to list cameras, play video and control them. The app secret itself is not sent: Peeper uses it to sign each request. Imou handles this data under its own privacy policy. |
| GitHub (`api.github.com`, `github.com`, `*.githubusercontent.com`) | At most every 6 hours (at start and while Peeper runs), if **Check for updates automatically** is on (it is on by default) | A normal web request for the latest release. It contains Peeper's version in the user agent. GitHub sees your IP address, like for any web request. If an update is found and **Download updates in the background** is on, the installer is downloaded too. |
| An AI app on the same PC (MCP) | Only if you turn on **Allow AI agents (MCP)**, which also starts the local server. Both MCP switches are off by default | Camera names, status, snapshots and alarm pictures that the AI app asks for. The server listens only on `127.0.0.1`, so other devices cannot reach it. The AI app may send what it gets to its own provider; that is under the AI app's terms. See [docs/mcp.md](docs/mcp.md). |
| Google, in your browser | Only when you sign in to a Peeper account | Your Google sign-in, which happens in your browser. Google learns that you signed in to Peeper. From the sign-in answer, Peeper reads only your account id and e-mail address. |
| Peeper sync service (Supabase, `*.supabase.co`) | Only after you sign in to a Peeper account (Windows app, see below) | Your e-mail address, this PC's name, your synced data encrypted on this PC, and in Easy mode your recovery code. Like any web service, the sign-in service sees your IP address and the user agent. |
| Links in the app | Only when you click them | Your browser opens the page. |

On the phones, the EZVIZ and Imou parts run inside the app, and send the same data to the same
clouds.

Nothing else is sent. Peeper does not download anything at run time except updates and, if you
sign in, your synced data. Fonts come from your system, and the detection model is part of the
install.

## Peeper account sync (optional)

The Windows app can sync between your PCs through a Peeper account
([ADR-0051](docs/adr/0051-account-and-e2e-sync.md)). It is off until you sign in with Google in
**Settings > Accounts & bridges**. Sign-in opens your browser; Peeper never sees your Google
password. Without an account, Peeper stays in local mode and sends nothing to the sync service.

- **What syncs:** your camera list (with each camera's address, ports, user name and stream
  paths; some cameras put a token in the stream path), names, rooms, settings and the
  do-not-disturb schedule, encrypted on your device. Layouts do not sync. The service stores the
  encrypted data, your e-mail address, and a list of your devices with their PC name and a
  random id that Peeper makes up (not a serial number or hardware id). Even in Strict mode, the
  service can see how many records you have, their kind, size and time, and your devices' public
  keys.
- **What never syncs:** cloud sign-in tokens, and the SMS codes and CAPTCHA answers a vendor asks
  for at sign-in. Camera passwords, device verification codes and cloud account sign-ins (EZVIZ
  account, password and region; Imou app ID and app secret) sync only while **Sync camera
  passwords** is on; otherwise you enter them again on each device. Also never synced: file
  paths, window positions, per-PC hardware choices, the MCP section and logs.
- **Keys:** each device keeps its key in the system secret store. A recovery code is made when
  you set up the account. What happens to it depends on the account's mode
  ([ADR-0077](docs/adr/0077-easy-mode-server-escrowed-recovery-code.md)):
  - **Easy:** the server keeps your recovery code. The Peeper server operator can read your
    synced data, and so can anyone who gets into your Google account. A new device needs only
    your sign-in.
  - **Strict:** the server does not keep your recovery code. Data you sync from now on can be
    read only by your devices. A new device is approved from one you already use by comparing a
    short code, or with the recovery code. Peeper shows the code once; it does not keep it. The
    service still sees the metadata described above.

  **You choose.** At first sign-in, the Peeper account form shows Easy and Strict. Neither is
  pre-selected, and the **Sign in with Google** button stays disabled until you pick one. The
  choice applies only when this sign-in creates a new account. If you already have an account,
  its stored mode stays. When you press **Sign in with Google**, Peeper stores your choice and
  its time (UTC) in `config.toml` on this PC (`[sync]` table). The record stays on this PC until
  you delete it; signing out does not remove it. Peeper sends this record nowhere; the mode you
  chose does what it does (see above), and nothing more. If no choice was recorded (older
  settings) and a new account must be set up, Peeper sets it up as Strict.

  Accounts made before Easy mode existed stay Strict. You can switch to Strict (or back to Easy)
  later in Settings; each switch makes a new recovery code, and a switch to Easy signs out your
  other devices. Switching to Strict protects data synced after the switch. Data synced while
  the account was in Easy may stay readable to anyone who kept the old recovery code, because
  old keys are kept and old records are not encrypted again.

## Who is responsible, and the legal basis

This section says who runs the sync service and why your data is processed. It applies to the
optional Peeper account. This page aims to meet Vietnam's Law 91/2025/QH15 (Personal Data
Protection Law), Decree 356/2025/ND-CP, and, for people in the EU, the GDPR.

- **Who runs it:** the Peeper sync service is run by Le Thuc Thanh Tu, who can be reached
  through the private channel in [SECURITY.md](SECURITY.md#reporting-a-security-problem). This
  operator decides why and how the account data is processed. Without an
  account, the project receives nothing from your copy of Peeper.
- **Who processes data for the operator:** Supabase hosts the sync service (database and
  sign-in). Google provides the sign-in. Cameras and their vendors are covered in the table
  above.
- **Where:** the sync service is hosted by Supabase in Tokyo, Japan. For people in Vietnam and
  elsewhere, this means your account data is processed outside your country. The safeguards for
  such a transfer are to be confirmed.
- **Why, and the legal basis:** to sync your camera list and settings between your PCs. The
  basis is your consent. You give it by choosing Easy or Strict at first sign-in. Peeper stores
  your choice and its time on this PC when you press Sign in (see "Keys").
- **Withdraw your consent:** at any time. Sign out to stop syncing from this PC, and ask for
  your account to be deleted (see "How to delete your data"). Withdrawing does not undo what
  was done before.
- **How long we keep it:** [RETENTION: to be decided] for the account, the escrow row (Easy
  mode) and backups.
- **Privacy contact:** for privacy questions and requests, use the private channel in
  [SECURITY.md](SECURITY.md#reporting-a-security-problem) (a private GitHub security
  advisory). The app has no delete-account button yet; ask for deletion there.
- **Your rights:** you can ask to see your data, correct it, delete it, or withdraw your
  consent. You can also complain to your data protection authority.

## Your choices

- **Update check:** turn off **Check for updates automatically** and **Download updates in the
  background** in Settings. You can still check by hand.
- **Cloud accounts:** do not add one, or sign out. See "How to delete your data" for what
  signing out removes and what stays.
- **MCP:** leave it off, which is the default.
- **Logs:** set a lower log level in `config.toml` (`log_level`) or with the `CAMDECK_LOG`
  environment variable.

## How to delete your data

- **One camera:** remove it in Peeper. For a LAN camera this also deletes its password. It also
  drops that camera's learned paths.
- **Learned paths:** turn story tracking off, or press **Forget learned paths** on the Map
  toolbar. Both delete `sitemap\learned.json`.
- **2D map:** close Peeper, then delete the `sitemap` folder in the data folder. This also
  deletes the learned paths. Peeper builds a new map the next time you open **Map**.
- **One cloud account:** sign out of it in Peeper. Peeper attempts to delete the account's
  sign-in credentials and its cameras' verification codes even if the vendor's sign-out fails
  (for example when you are offline). If a local secret cannot be deleted, its reference stays
  with the account so sign-out can be retried. On Windows, you can also remove Credential
  Manager entries whose names start with `camdeck/device-key/`.
- **Everything on Windows:**
  1. Uninstall Peeper. Uninstall does not delete your data on purpose, so a reinstall keeps
     your cameras.
  2. Delete the data folder.
  3. Delete the Credential Manager entries whose names start with `camdeck/` (Control Panel,
     Credential Manager, Windows Credentials).
  4. Delete snapshots, recordings and clips you saved in other folders.
- **Android:** uninstall the app. This removes its private storage and its Keystore secrets.
- **iOS:** deleting the app removes its private storage, but iOS keeps Keychain items on the
  device. On the first launch after reinstall, Peeper clears its Keychain entries when its app
  data directory is empty; existing app data is preserved during an upgrade. This is fixed in
  code, awaiting live check ([threat model](docs/security/threat-model.md), gap 15).
- **Both phones:** pictures you saved to the photo library or gallery stay there until you
  delete them.
- **Peeper account:** the app has no button to delete the account yet. Signing out ends the
  session and removes it from this PC; it deletes nothing on the sync server. To have your
  account and its synced data deleted, ask through the private channel in
  [SECURITY.md](SECURITY.md#reporting-a-security-problem).
- **Data at the vendor:** Peeper cannot delete data that EZVIZ or Imou keep in their clouds.
  Use the vendor's app or contact the vendor.

## Your cameras and other people

Peeper is a tool. If your cameras record other people, for example visitors, neighbours or
staff, you may have duties under privacy law where you live. See [DISCLAIMER.md](DISCLAIMER.md).

## Changes

Changes to this page are listed in [CHANGELOG.md](CHANGELOG.md) and are visible in the git
history. Questions or problems: see [SECURITY.md](SECURITY.md) for a private channel, or open an
issue for anything that is not sensitive.
