# ADR-0051: Account sign-in and end-to-end encrypted config sync

- Status: Accepted. Key model accepted 2026-12-08 (Q-11 = A). Backend decided 2026-12-08: Supabase
  (Free) with Google sign-in, see "Update 2026-12-08: Supabase + Google sign-in decided".
- Date: 2026-12-07, updated 2026-12-08
- Amended by [ADR-0077](0077-easy-mode-server-escrowed-recovery-code.md) (2026-12-13): a new
  account is **Easy** by default, but only if the first-setup upload of the recovery code
  succeeds. Otherwise it starts Strict. On an Easy account the server holds the recovery code, so
  "never stored" and "pairing is the only way in" no longer hold for it. Remove device on an Easy
  account now also signs out the other devices, which removal below never did. Existing accounts
  and **Strict** accounts keep everything below as written.
- Amended by [ADR-0084](0084-reconcile-sync-state-per-account-and-camera.md) (2026-12-15):
  device verification codes (`device-key/…`) sync as `secret` records under **Sync camera
  passwords**, and the `bridge_account` kind gets a producer. Vendor tokens, SMS codes and CAPTCHA
  answers still never sync.
- Amended by [ADR-0085](0085-peeper-account-is-the-only-sign-in.md) (Proposed 2026-12-16): if the
  vendor proof passes, a Strict account may sync the EZVIZ session (not the Imou token) under a
  `session_sync` switch. Until then vendor tokens never sync.

## Context

Owner request #11 asks for an account and sync across Windows, Android
and iOS, like Beeper. Today nothing follows the user to a second device:

- ADR-0007 lists as a known downside that Credential Manager entries "do
  not follow a config copied to another PC".
- `config.toml` is local (ADR-0008). Mobile has its own store
  (`Engine::new(data_dir, vault)` in `src/camdeck-mobile/src/engine.rs`).
- Secrets live behind the `SecretStore` trait (`keyring_store.rs`) on
  desktop and the `SecretVault` callback on mobile
  (`src/camdeck-mobile/src/vault.rs`).

The owner suggested Vercel + Next.js + Supabase, "always on and free".
Constraints from the repo:

- The repo is public (MIT OR Apache-2.0, ADR-0044). No keys, no project
  URLs, no secrets (AGENTS.md).
- `peeper.exe` must not link TLS crates (`deny.toml`,
  `docs/architecture.md` section 2.3). HTTPS on desktop goes through
  WinHTTP behind the `Http` trait with a host allow-list (ADR-0024).
  Mobile already has rustls (ADR-0042).
- The Web UI (ADR-0045) is a POC that was never released. It is not a
  sync service. Only its Argon2id parameters are of use.
- ADR-0042 records that the owner refused server-side work for push.
- Any cloud write or real login needs the owner's OK. This ADR creates
  nothing in the cloud.

Facts checked on 2026-12-07 (sources at the end):

- Supabase Free: projects pause after 1 week of inactivity, can be
  restored within 1 year, paid projects do not pause. 2 active projects,
  500 MB DB, 50,000 MAU, 5 GB egress. Pro is $25/month. The built-in
  e-mail sender only delivers to team members, at 2 messages per hour.
  Passkeys are in beta since 2026-05-28 and the SDKs call them
  experimental.
- Vercel Hobby: free, non-commercial personal use only. A Hobby team that
  exceeds a limit can be paused for 30 days. Pro is $20/month.
- Cloudflare Free: Workers 100,000 requests/day, D1 5 GB and 5M rows
  read/day, R2 10 GB with free egress. Paid starts at $5/month.
- PocketBase: single server, pre-1.0 (v0.43), "no promises for
  maintenance and support". It needs an always-on host.
- A free Apple ID (sideload) cannot sign iCloud, Push or Universal
  Links, so iCloud containers and passkeys (associated domains) are
  unavailable to the iOS app.

What syncs (from `src/camdeck-config/src/model.rs`) is decided in the
Decision section.

## Considered options

### A. Supabase (Auth + Postgres + RLS)

Good: auth built in (e-mail OTP, OAuth, passkeys beta). Row-level
security keeps users apart. Plain REST works, so no SDK is needed.
Bad: the free tier pauses after 1 week idle, which breaks "always on".
Fixes are Pro ($25/month) or a keep-alive ping (a workaround, not a
guarantee). The default mail sender cannot serve real users, so a
third-party SMTP service is needed. It is a hosted account the owner
must create and pay for if usage grows.

### B. Cloudflare Worker + D1 (ciphertext only)

Good: a free tier with large limits and no inactivity pause in the docs
read. We control the API, about 100 lines for push and pull.
Bad: we write and secure the auth ourselves (OTP mail, OAuth, token
issue). That is the biggest code and risk item. Not on the owner's
requested stack. Two products to learn.

### C. No backend: encrypted per-device files in a user-synced folder

Each device writes `<deviceId>.pvault` into a folder the user picks
(OneDrive, Google Drive, Syncthing, iCloud Drive via the file picker).
Every device reads all files in the folder and merges them.
Good: zero cost, zero server, zero accounts, nothing to pause. No cloud
write by us, so no owner gate. Each device writes only its own file, so
the sync tool never produces conflict copies. Same crypto and merge code
as A and B.
Bad: not a real "login". Sync is as fast as the user's sync tool.
Mobile has no background sync, so it syncs when the app opens. iOS
access to a cloud-drive folder through the document picker, without the
iCloud capability, is not verified yet.

## Decision

> Superseded on 2026-12-08: the owner chose option A (Supabase) with Google sign-in. Folder sync (C)
> is not built. See "Update 2026-12-08: Supabase + Google sign-in decided".

Build C first. Keep the transport behind a trait so A or B can be added
later without touching crypto or merge. Do not create any cloud project
now.

Recommendation: C for P0 and P1. If the owner wants accounts, P2 uses A
with custom SMTP. B is the fallback if the pause rule hurts.

### Layout in code

- New pure crate `camdeck-sync`: record codec, HLC, merge, crypto. No
  I/O, no TLS, no network. Used by `camdeck-app` and `camdeck-mobile`.
- `trait SyncBackend { list(since), put(records) }` with
  `FolderBackend` first. A later `HttpBackend` uses the WinHTTP `Http`
  trait on desktop (ADR-0024) and reqwest in `camdeck-mobile`.
- `argon2` and `chacha20poly1305` are not TLS crates. They still need a
  `deny.toml` and `check-deps` review before use. Pin versions then.

### Crypto

> Superseded in part on 2026-12-08: there is no passphrase. See "Update 2026-12-08" below.

- Passphrase: Unicode NFKC, minimum 12 characters, with a strength meter.
- KDF: Argon2id (RFC 9106 second recommended set): m = 64 MiB, t = 3,
  p = 4, 16-byte random salt, 32-byte output. The parameters are stored
  in the vault header, so they can be raised later. The reader rejects
  anything below the OWASP floor (m = 19 MiB, t = 2, p = 1).
- Data key (DK): random 256 bits, made once. The passphrase never
  encrypts records directly.
- Wrap: KEK from Argon2id wraps DK with XChaCha20-Poly1305. The header
  holds `wrapped_dk_pass`. Changing the passphrase re-wraps DK only.
- AEAD for records: XChaCha20-Poly1305, random 24-byte nonce per record.
  AAD = `"peeper-sync/v1" | record_id | kind | schema | hlc | deleted`.
  The server cannot move ciphertext between records or forge a newer
  version.
- Everything in a record payload is encrypted, including names and
  hosts. One rule, no split between "secret" and "not secret". Visible
  to a server or folder reader: record id (random UUID), kind, HLC,
  tombstone flag, size, device id, and the e-mail under A.
- DK on a device is stored in the existing `SecretStore` or `SecretVault`
  under `sync/dk` (32 bytes, far below the 2560-byte limit of ADR-0007).
- Recovery key: optional, random 256 bits, shown once as grouped base32,
  never stored. It wraps DK a second time (`wrapped_dk_recovery`). It is
  high entropy, so no KDF is needed.
- Passphrase lost, a device still unlocked: that device holds DK, so the
  user sets a new passphrase and DK is re-wrapped. No data loss.
- Passphrase lost, recovery key present: unwrap DK with it, set a new
  passphrase.
- Passphrase lost, no recovery key, no unlocked device: the ciphertext
  is gone for good. The user resets the vault and re-enters secrets.
  Camera and layout metadata can be re-imported from the local config on
  any device that still has it.
- Suspected DK leak: make a new DK, re-encrypt all records, upload.
- Threat model: the server or folder owner can delete, withhold or
  roll back records. It cannot read or forge them. A dump of
  `wrapped_dk_pass` allows an offline guess attack, limited by Argon2id
  cost and passphrase strength. A second "secret key" factor was
  considered and rejected as too much for a first version.

### What syncs

One record per item. `kind` and id:

- `camera` per camera, id = `DeviceId`: name, provider, preset, host,
  rtsp_port, onvif_port, username, main_path, sub_path, needs_secret,
  group.
- `camera_prefs` per camera: preset_names, preset_schedules,
  preset_areas, preset_area_sync, live_quality, detection.cameras entry.
- `secret` per `credentialRef` (`lan/<uuid>` or
  `bridge/<bridge>/<account>/<name>`): the password, token or code.
  Applied to `SecretStore` or `SecretVault`.
- `bridge_account` per bridge account: display_name and credential_refs
  (not the secrets).
- `prefs`: ui.language, theme, accent, notification kinds, off_kinds and
  dnd, detection motion_sensitivity, fps and notify.
- Later (P3): layout `pages` and `grid` per platform class, desktop
  shortcuts.

### What never syncs

- Paths: snapshots.dir, recordings.dir, clip_dir, every bridge data
  dir, and all caches, logs and alarm thumbnails.
- Window state: popups (`PopupRect`), fullscreen, system_title_bar,
  popups_on_top, close_to_tray, start_minimized.
- Per-device hardware choices: media.decode, detection.gpu, device,
  max_cameras, budget_fps, performance.eco.
- Per-device switches: notifications.enabled and at_startup, log_level,
  updates.last_check and skipped.
- Anything about access to this PC: the whole `mcp` section and its
  token, and the web POC settings.
- The `[sync]` section itself, device keys, `sync/dk`, login tokens.

### Data model and conflicts

- Record: `{ id, kind, schema, hlc, deleted, nonce, ciphertext }`.
- HLC: wall milliseconds + 16-bit counter + 8-hex device id. A remote
  HLC more than 24 hours ahead of local time is not adopted.
- Rule: per record, higher HLC wins, ties go to the larger device id.
  Two edits to different fields of one camera lose one of them. This is
  rare and accepted.
- Delete = tombstone (`deleted = true`, empty payload), kept 90 days.
  A device offline for more than 90 days must pull first and then ask
  before it re-uploads records the vault no longer has.
- State is kept outside `config.toml`, in `<DataDir>/sync-state.toml`
  (device id, last HLC, per-record HLC, dirty set). Writes are atomic
  (ADR-0008 pattern).
- Applying a remote record writes through the existing `ConfigStore`
  and `SecretStore`, so validation and migration still apply.
- Offline first: the app always works from local data. Sync runs on
  start, after a save, and on a manual "Sync now".

### Auth (only for P2 with a hosted backend)

> Decided 2026-12-08: Google sign-in through Supabase Auth, system browser plus PKCE, and nothing
> else. E-mail one-time codes, magic links and passkeys are not used now (and so no custom SMTP
> is needed). See "Update 2026-12-08: Supabase + Google sign-in decided". The text below is the
> original comparison.

Login lets the server accept your requests. The passphrase decrypts.
They are separate. The login token is kept in `SecretStore` or
`SecretVault`.

- E-mail one-time code (6 digits): first choice. It needs only a text
  field, so it fits desktop and sideloaded mobile with no deep link.
  Under A it needs a custom SMTP provider.
- OAuth (Google or GitHub), system browser plus PKCE:
  - Windows uses a loopback `127.0.0.1:<random port>` redirect.
  - Android uses Custom Tabs and a custom scheme.
  - iOS uses `ASWebAuthenticationSession` with a custom scheme, which
    needs no associated domain.
- Magic link: rejected, because a link opens the wrong app or device.
- Passkeys: later. Supabase passkeys are beta and SDK parity (Swift,
  Kotlin) is not confirmed. iOS needs associated domains, which a free
  Apple ID cannot sign.

### Client config and the public repo

> Decided 2026-12-08: the `[sync]` section, `PEEPER_SYNC_KEY` and pairing-code config below are
> not used. The two compile-time variables `PEEPER_SYNC_URL` and `PEEPER_SYNC_ANON_KEY` replace
> them, see the 2026-12-08 Supabase update.

- The repo holds no URL, no key and no project id.
- Config comes at runtime, in order: `[sync]` in `config.toml`
  (backend kind, URL and public client key), env `PEEPER_SYNC_URL` and
  `PEEPER_SYNC_KEY`, or a pairing code (`peeper://sync?...` or a QR)
  from a device that is already set up.
- Folder sync has no config except the chosen path.
- If the owner later hosts for everyone, release builds may embed the
  URL from a CI variable (never committed). That is a separate decision.
- Tests use an in-memory backend and a temp folder. No test and no
  agent calls a real cloud service.

### Owner gate

- This ADR is a proposal. Nobody creates a Supabase, Vercel or
  Cloudflare project, logs in, or writes to the cloud (including through
  the connected MCPs) without the owner's OK for that exact step.
- P2 starts on a throwaway project the owner creates or approves.
- A hosted service for other people stores e-mail addresses. That needs
  a privacy statement and is an owner and legal call.

### Phases (smallest first)

- P0 (no cloud): `camdeck-sync` crate with test vectors, tamper and
  wrong-passphrase tests, merge property tests, deny and check-deps
  review. Then encrypted export and import of one file in Settings on
  desktop and mobile.
- P1: `FolderBackend` with per-device files, passphrase setup, recovery
  key, sync on start and on save. Android folder access through SAF. iOS
  through the document picker (to verify on a device).
- P2 (owner decision and OK): `HttpBackend`, one hosted backend, login,
  device list and revoke.
- P3: layouts, shortcuts, passkeys.

## Update 2026-12-08: automatic account keys (owner decision Q-11 = A)

The owner chose to keep end-to-end encryption but take the passphrase away. Keys are made and
moved by the apps. This section replaces the passphrase parts of "Crypto" and the `secret`
record kind of "What syncs" above. The backend choice (A, B or C) is still open.

### Key model (`src/camdeck-sync`)

- **Account keyring.** Random 256-bit symmetric keys, each with a `u32` key id. Records are
  sealed under the current key. Old keys stay in the keyring so old records still open, up to
  16 old keys. Data sealed 17 or more rotations ago can no longer be read and must be written
  again by a device that still has it.
- **Record envelope v1:** `"PSE" | version 1 | key id (u32 BE) | 24-byte nonce |
  ciphertext+tag`, XChaCha20-Poly1305. The AEAD associated data is the 32 header bytes plus
  `record_aad(kind, record_id)`, so the server cannot change the key id or nonce, or move a
  ciphertext to another record. Unknown versions and unknown key ids are refused.
- **Device keys.** Each device makes an X25519 key pair on first use. The secret half stays in
  the device secret store under `sync/device-key`: Windows Credential Manager (DPAPI) through
  `SecretStore`, the Android Keystore vault and the iOS Keychain vault through `SecretVault`.
  The device id is a random UUID, never a serial or hardware id.
- **Bundle.** What devices share is a bundle: the epoch, an account key `A` (X25519, it
  authenticates rotations), a recovery authentication key and the keyring. Each device keeps its
  bundle under `sync/keyring` and a pin `sync/account-pin` (the public half of `A`, the epoch and
  the device that sent it).
- **Wrapping v2 (security review 2026-12-08).** The bundle is wrapped per device. Format
  `"PSW" | version 2 | mode | sender public key | epoch (u64) | ephemeral public key | nonce |
  ciphertext+tag`. The wrapping key is HKDF-SHA256 (`"peeper-sync/v2 keyring-wrap"`) over
  `DH(ephemeral, recipient) || auth`, with all three public keys in the salt. Mode 1:
  `auth = DH(sender static, recipient)`, so only the sender's secret key can make a wrap that
  opens (sender-authenticated, like HPKE auth mode). Mode 2: `auth` is a pre-shared key, used for
  the recovery wrap. The AEAD associated data is the whole header (so the epoch) plus the slot
  (`device:<id>` or `recovery:<recipient>`). The server stores only these wraps and cannot forge
  one.
- **Adoption rules.** A device takes a wrapped bundle only if its epoch is newer than the one it
  holds (an older one is `Rollback`), the header epoch equals the bundle epoch, the sender is the
  account key `A` it pinned (or, for a new device, the approver it pinned and the user
  confirmed), and the new keyring is a superset of the one it holds: every key id it has must be
  there with the same bytes. A device that lost its keyring copy (signed out) takes a newer epoch
  only from itself, from the pinned `A` or from the confirmed approver; whoever signed the pinned
  bundle may only deliver that same bundle again. So a device that has moved past a rotation never
  takes a bundle signed by the account key that rotation replaced.
- **Adding a device.** A pairing exchange with commitments, so neither side can grind the code:
  1. The new device posts its public key and `SHA-256("peeper-pair/v2 commit" || n_new)` for a
     fresh 128-bit nonce `n_new`.
  2. A signed-in device answers once with its public key and a fresh nonce `n_old`.
  3. The new device pins that answer (`sync/pair-approver`), then reveals `n_new`; the approver
     checks it against the commitment.
  4. Both show a 16-character code (`XXXX-XXXX-XXXX-XXXX`, 80 bits) of
     `SHA-256("peeper-pair/v2" || old public || new public || n_new || n_old)`. Before step 3
     nothing is shown (the app says it waits for the other device, with **Check again**).
  5. The user compares the codes on both devices. On the old device **Approve** wraps the bundle
     for the new device in mode 1 with its own device key. On the new device **Codes match**
     (`confirm_pairing`) saves `sync/pair-confirmed`, which binds the pinned approver key, its
     nonce and `n_new`; a later answer with another key or nonce does not carry it over. The new
     device accepts a wrap only from the approver it pinned, and only after this confirmation,
     in either order.
  A server in the middle has to fix its keys and nonce before it sees the other side's nonce, so
  it gets one guess per attempt at 2^-80. Without step 5 on the new device, a server could answer
  first with its own key and then send a wrap signed by it (trust on first use); the confirmation
  closes that, because the server's code does not match the one the real old device shows (or
  the old device shows none at all). Approving a request whose device id is already listed is
  refused (`DeviceExists`), so an approval cannot replace a device's key.
- **Recovery code.** Shown once at first setup (120 random bits, 24 Crockford base32
  characters in groups). The user must click **I saved it** before the first sync runs. The
  code is a second recipient: Argon2id (m = 64 MiB, t = 3, p = 4, random salt, parameters stored
  with the recipient; readers refuse anything below m = 19 MiB, t = 2, p = 1 or above m = 256 MiB,
  t = 10, p = 16) derives a key that wraps the bundle (mode 2, the epoch in the associated data).
  It is never stored. **New recovery code** replaces the recipient and rotates the keyring and
  `A`, so the old code stops working and a stale recovery wrap the server kept only opens to old
  keys at an old epoch, which every device refuses as `Rollback`.
  The code is strong enough against offline brute force by whoever holds the recovery wrap (the
  server, or a thief of its database): 120 bits means about 2^119 guesses on average, and each
  guess costs one Argon2id run with 64 MiB of memory. That is far beyond any realistic attacker,
  so the code needs no extra secret or rate limit.
- **Epoch and compare-and-swap.** Every directory write is one `commit(expected_epoch, …)`:
  add a device, remove one, the wraps and the recovery recipient, all or nothing. If another write
  came first the directory answers `Conflict` and nothing changes, so a failed removal leaves no
  mixed state and can simply be retried.
- **Removing a device.** Rotates the keyring (a new current key) and `A`, re-wraps the bundle for
  every device that stays (signed by the old `A`), makes a new recovery code with a new recipient
  and authentication key, and deletes the removed device's wrap and listing, in one commit. The
  app shows the new recovery code once, like **New recovery code**; the old code stops working,
  so the removed device, which knew the old recovery authentication key, cannot forge a recovery
  wrap. After a removal or **New recovery code** the card says the old code no longer works and
  that the paper copy should be destroyed and any saved copy deleted.
- **The new code is not lost.** Once the commit landed the old code is useless, so the new one is
  shown even when saving the bundle on this PC fails (the stale local copy is dropped and the
  next key check restores it from this device's wrap). A commit whose reply was lost counts as
  landed when the directory already holds the new recovery recipient, whose key only this PC
  knows.
  The last device cannot be removed; the user signs out instead.
- **Sign-out** deletes this PC's keyring copy. The device key and id stay, so signing in again
  on a PC that is still listed unwraps its keyring again without a new approval. Removing the
  device from another device is what revokes it.
- Crates: `chacha20poly1305`, `x25519-dalek`, `hkdf`, `sha2`, `argon2`, `getrandom`, `zeroize`
  (RustCrypto and dalek). None of them is a TLS crate.

### What syncs now

- Synced (encrypted): camera list, names, areas, layouts, settings, schedules, bridge account
  display data. `RecordKind` is `camera`, `camera_prefs`, `bridge_account`, `prefs`, `layout`,
  `schedule`.
- **Not synced, by default:** camera passwords, device verification codes, vendor tokens and
  sessions, app keys and secrets. The user enters them again on each device. *Amended by ADR-0081
  and ADR-0083:* camera passwords, device verification codes and vendor sign-in fields (account
  password, Imou appId and appSecret) now sync behind **Sync camera passwords**; vendor tokens,
  SMS codes and CAPTCHA answers still do not. Reasons: these
  secrets already sit in the per-device secret store (ADR-0007) and give direct control of
  cameras and vendor accounts; keeping them local means a lost account key or a compromised
  device exposes no other device's camera credentials; and the vendor tokens are tied to one
  client session anyway. There is deliberately no `secret` record kind, so a later change has
  to add one on purpose.
- Everything in "What never syncs" above still never syncs.

### In the app

- `SyncKeys` (`sync_flow.rs`) is the seam: `prepare`, `view`, `act`, `forget_local`.
  `DirectoryKeys` (`sync_keys.rs`) implements it over `camdeck_sync::KeyService`, the app
  `SecretStore` (through `SecretStoreKeys`) and a `KeyDirectory`.
- The flow runs the key step after sign-in and before the first sync. Outcomes: ready, a new
  recovery code to show once, or waiting for approval (with the code once both sides have
  exchanged nonces). Settings shows the recovery code, the approval code with **Check again** and
  an **Unlock** field for the recovery code, pending requests with **Approve** and **Deny**
  (Approve stays off until the code exists), **Codes match** on the new device next to its code
  (keyboard and screen reader reachable; the button description names the code), the device list
  with **Remove** (asks first, Cancel focused, then shows the new recovery code) and **New
  recovery code** (asks first).
- **Devices changed.** Each device list after the first one is compared with the one before; a
  device that left or joined shows "Devices changed: X removed" (or added) above the list, with a
  polite live region, until the user presses **Got it**. It only shows changes the directory
  reports, and the earlier list lives in memory for this run, so it does not detect a directory
  that withholds a rotation (the fork risk below); it is a convenience, not a security control.
- `SecretStoreKeys::load` tells "nothing saved" from "store failed"; a failure stops the key step
  and never starts a first setup. Copying the recovery code uses the clipboard helper that keeps
  it out of clipboard history; if that fails the app shows an error and does not fall back to a
  plain copy. Device names from the directory or `COMPUTERNAME` lose control and bidi characters
  and are cut to 64 characters before they are shown.
- **Production keeps `DisabledSyncService` and `NoKeys`** until the owner approves a backend.
  No code talks to a network directory. (Superseded 2026-12-08: builds compiled with a sync URL
  and anon key use the real service, see the Supabase update; other builds keep the disabled
  one.) Tests use `camdeck_sync::memory::MemoryDirectory` (behind
  the `test-support` feature) and an in-memory secret store.

### Known limits

- **The directory controls the device list.** Rotation wraps go to the devices the directory
  lists. It can leave a device out (that device stays at the old epoch and needs a new approval)
  but cannot add a key the user did not approve, because adding goes through the pairing code.
- **A removed device colluding with the server (fork, accepted residual risk).** A removed
  device still holds the old `A`. If the server withholds the real rotation from a device that has
  not fetched it yet, the removed device can sign a higher-epoch bundle for it (a superset of what
  it holds, plus a key the removed device knows), and that device would follow the fork. The
  superset rule stops it from dropping or changing keys. Once a device has adopted the real
  rotation it refuses anything signed by the old `A`, also after signing out. Devices adopt on
  every sync round, so the window is short. The **Devices changed** notice does not help here:
  the same server serves the device list, so a server that withholds the rotation also shows the
  old list. Closing it fully would need a transparency log or an out-of-band check of the epoch,
  which is out of scope for P1.
- **The recovery authentication key** is known to every device until it is rotated. Removing a
  device and **New recovery code** both rotate it, so a removed device learns nothing useful from
  the old code; the user should still destroy the old paper copy.
- **Lost pin.** A device whose secret store was wiped trusts the first approver or recovery again.
  A device signed out across two rotations needs a new approval.
- **The recovery code is shown once.** If the app closes before **I saved it**, the code is
  gone. The user makes a new one with **New recovery code** on a device that is still ready.
- **Rotation does not re-encrypt old records.** A removed device that kept a copy of the old
  keyring can still read records written before its removal. New records use the new key.
- **No device left and no recovery code:** the synced data cannot be read. Local data on each
  PC is unaffected.
- **A removed device, or a stolen refresh token, keeps write access** until its Supabase session
  ends. `commit` and `put_records` check only `auth.uid()`, not which device calls. The damage is
  bounded: after the rotation it cannot read new records, it cannot add a key without the pairing
  code, its directory writes cannot get past the signature and superset checks every device runs,
  and its record writes are capped by the rate limits (60 `commit` and 600 `put_records` calls an
  hour), the per-user quotas (10 000 rows, 32 MiB of envelopes) and the `hlc` bound (at most
  24 hours ahead of the server clock, so a tombstone cannot be stamped to win for years). It can
  still delete or overwrite records within those limits, which the user sees as lost edits.
  Next step: a device-signed proof on `commit` and `put_records` (the call carries a signature by
  a listed device key over the request, and the server checks it against `devices`), and revoking
  the removed device's session (tie each device row to its Supabase session id and sign that
  session out on removal, or sign out every other session and have the remaining devices sign in
  again).

### Backend work waiting on owner OK

> Decided 2026-12-08: the owner approved Supabase. The schema is now written in
> `supabase/migrations/20261208000000_sync_init.sql` and its contract is `docs/sync-backend.md`.
> The sketch below is the original proposal; where it differs, the migration wins (size limits,
> `put_records`, `has_account_key`, `read_recovery`, rate limits). The owner still creates the
> Supabase project, see `docs/sync-setup.md`.

Sketch for Supabase (option A); the same shape fits option B.

```sql
-- every table: row level security on, policy user_id = auth.uid() for select/insert/update/delete
devices(user_id uuid, device_id uuid, name text, public_key bytea, created_at timestamptz,
        primary key (user_id, device_id))
approval_requests(user_id uuid, device_id uuid, name text, public_key bytea,
                  commitment bytea,                         -- SHA-256 commit of the new nonce
                  approver_id uuid, approver_key bytea, approver_nonce bytea,  -- set once
                  revealed_nonce bytea,                     -- set once, only after the answer
                  created_at timestamptz, expires_at timestamptz,   -- created_at + 10 minutes
                  primary key (user_id, device_id))
account_epoch(user_id uuid primary key, epoch bigint not null default 0)
wrapped_keyrings(user_id uuid, device_id uuid, wrapped bytea,   -- epoch is inside the wrap
                 primary key (user_id, device_id))
recovery(user_id uuid primary key, recipient bytea, wrapped bytea)
records(user_id uuid, record_id uuid, kind text, hlc text, deleted bool, envelope bytea,
        primary key (user_id, record_id))
```

- One function `commit(expected_epoch, add, remove, wraps[], recovery)` does every write in one
  transaction: it locks `account_epoch`, fails with a conflict when the epoch is not
  `expected_epoch`, applies everything (removing a device deletes its row, wrap and request) and
  bumps the epoch. There is no other write path for devices, wraps or recovery.
- Pairing requests: live at most 10 minutes (expired rows are not listed and answer not found),
  the approver answer and the reveal are each set once (a second write is a conflict), the reveal
  is refused before the answer, at most 10 requests per account per hour.
- Rate limits on recovery reads too (the recovery recipient allows an offline guess only against
  a 120-bit code, but reads should still be limited).
- `camdeck_sync::memory::MemoryDirectory` enforces this contract in tests.
- Auth method and plan: decided, see the 2026-12-08 Supabase update (Google only, Free plan, no
  SMTP).

## Update 2026-12-08: Supabase + Google sign-in decided

The owner approved option A: **Supabase on the Free plan, with Google as the only sign-in
provider**. This section records the decision, the desktop sign-in flow, the build configuration
and the threat notes, and then designs the next lane (record push and pull). The owner still
creates the Supabase project and the Google client by hand; the steps are in
`docs/sync-setup.md`.

### Decision

- **Backend:** Supabase (Auth + Postgres + Row Level Security), Free plan. The schema is
  `supabase/migrations/20261208000000_sync_init.sql`. The request contract between it and the
  client is `docs/sync-backend.md`. Plain REST is enough, so no Supabase SDK is linked.
- **Own project preferred, shared project allowed:** a Supabase project of its own for Peeper is
  the preferred setup. A project that already serves another app may be shared when Peeper uses
  only its own schemas and touches nothing else: every Peeper table and function lives in the
  schema `peeper`, and its private helpers live in `peeper_private` (not exposed through the Data
  API). Peeper creates nothing in `public`. The client selects the schema with the PostgREST
  profile headers: `Accept-Profile: peeper` on `GET` and `HEAD`, and `Content-Profile: peeper` on
  `POST`, `PATCH`, `DELETE` and RPC calls to `/rest/v1/...`. The auth endpoints `/auth/v1/...`
  take no profile header. The client maps each request to a header through its `Method` enum
  (`GET` to `Accept-Profile`, `POST` to `Content-Profile`), so that mapping must grow with the
  enum when a new method such as `PATCH` or `DELETE` is added. A shared project adds the threat notes below; the steps are in
  `docs/sync-setup.md`.
- **Sign-in:** Google only, through Supabase Auth, in the system browser with PKCE. Why Google
  only: it needs no passwords and no e-mail delivery (the built-in Supabase mail sender is meant
  for the project team only, so e-mail codes would need a paid SMTP service), the user already
  has the account on every phone and PC, and the same flow works on Windows, Android and iOS.
  E-mail sign-up and every other provider stay switched off in the Supabase dashboard.
- **Plan risk, accepted:** a Free project pauses after about a week without activity and can be
  restored. While it is paused the app sees "no connection" and keeps working from local data
  (offline first). A keep-alive ping or the paid plan is a later owner choice.
- **Google consent screen:** scopes `openid`, `email` and `profile` only. While the consent screen
  is in testing, only listed test users can sign in.
- Folder sync (option C) is not built. `camdeck-sync` stays I/O-free; the network code lives in
  `src/camdeck-app/src/cloud/`.

### Desktop sign-in (Windows): PKCE through a loopback

1. The app makes a PKCE pair (a 32-byte random verifier in base64url, and its S256 challenge) and
   a random `state`.
2. It binds a one-shot HTTP listener on `127.0.0.1` with a random port.
3. It opens the system browser at
   `<url>/auth/v1/authorize?provider=google&redirect_to=http://127.0.0.1:<port>/auth/callback?state=<state>&code_challenge=<challenge>&code_challenge_method=s256`.
4. Google signs the user in. Supabase sends the browser back to the loopback with `code=`.
5. The listener waits for one request with the right `state` (compared in fixed time). A
   missing or wrong `state` gets 400 and the listener keeps waiting, so a stray request cannot end
   the sign-in. Other paths get 404. A request is capped at 8 KiB, and each connection has
   5 seconds in total, so a slow client cannot hold the listener past the overall deadline. The wait ends after 3 minutes or when
   the user presses **Cancel sign-in**. The browser tab gets a short "you can close this tab"
   page.
6. The app exchanges the code at `POST /auth/v1/token?grant_type=pkce` with
   `{auth_code, code_verifier}`.

Session handling:

- The refresh token, the user's e-mail and the user id are stored only in Windows Credential
  Manager (the app `SecretStore`, credential `camdeck-sync/auth/session`). The access token stays
  in memory.
- On start the app restores the session by refreshing it. It also refreshes when the access token
  is within 60 seconds of expiry, and once after any `401`, then retries the call once.
- Refresh tokens rotate: the new one is saved at once. A refused refresh signs the user out
  locally.
- **Sign-out** calls `POST /auth/v1/logout?scope=local` (best effort) and deletes the stored
  credential even if the call fails.
- HTTPS goes through WinHTTP (ADR-0012, ADR-0024): Windows' own TLS, no rustls. The client is
  locked to the one configured sync host, follows no redirects and caps response bodies. Every
  request carries `apikey: <anon key>` and `Authorization: Bearer <access token>`.
- The key directory is a real `KeyDirectory` over PostgREST and RPC as in
  `docs/sync-backend.md`. Tests run it against an in-process mock server; no test uses the real
  network.

### Config and build

- Sync exists only if the build was compiled with both `PEEPER_SYNC_URL` (the
  `https://<project-ref>.supabase.co` URL) and `PEEPER_SYNC_ANON_KEY` (the public anon key) set as
  environment variables at compile time (`option_env!`). An empty value counts as unset. The URL
  must be `https`.
- Debug builds, and only debug builds, also read the same two names from the runtime environment;
  those override the compiled values. Release builds ignore the runtime environment.
- Without both values the app installs `DisabledSyncService` and `NoKeys`, and Settings says
  sign-in is not available.
- The anon key is public by design: it only identifies the project, and Row Level Security
  protects the data. It is still never committed to this public repo. The release workflow reads
  it from the GitHub Actions repository variables `vars.PEEPER_SYNC_URL` and
  `vars.PEEPER_SYNC_ANON_KEY`, with an empty fallback.

### What this lane does and does not do

It connects the account and sets up the account keys (first setup, pairing, recovery, device
removal, as in the section above). It does **not** push or pull camera or settings records yet.
**Sync now** reports a distinct "keys only" state, and the UI says "Connected. Keys are set up;
cameras and settings don't sync yet." The sign-in preview shows how many encrypted records of
each kind the account already holds (counts per `kind` from
`records?select=kind&deleted=eq.false`).

The UI is **Settings > Accounts & bridges > Peeper account**. Signed out, it shows a
Google-branded **Sign in with Google** button with the hint "Opens your browser. Peeper never sees
your Google password." While waiting, it says "Finish signing in in your browser, then come back
here." with **Cancel sign-in**. Signed in, it shows "Signed in as <e-mail>", **Sign out**, the
"Stored in your account" counts and **Sync now**. This replaces the e-mail and password form of
ADR-0061. Vietnamese strings exist too.

### Threat notes

- **Token storage.** The refresh token lives only in Windows Credential Manager (DPAPI, per
  user). The access token lives only in memory. Neither is written to `config.toml`, the log or an
  error message. A process running as the same Windows user can read the credential; that is the
  same trust level as the camera passwords (ADR-0007).
- **Redirect hijack.** The callback listens on `127.0.0.1` only, on a random port, for one
  request. The `state` value must match, so another page or process cannot feed the app a code it
  did not ask for (anti-CSRF). PKCE makes a stolen code useless: the exchange needs the verifier,
  which never leaves the app. The Supabase redirect allow-list holds only the loopback pattern
  `http://127.0.0.1:*/auth/callback` (the wider `http://127.0.0.1:*/**` only as a fallback if
  that is refused), so Supabase will not send a code to any other host. Anonymous sign-ins stay
  off. The owner checks
  in the live check that the wildcard port is accepted (`docs/sync-setup.md`).
- **Row Level Security.** Every table lets a user `select` only their own rows
  (`user_id = auth.uid()`). `authenticated` has no `insert`, `update` or `delete` grant. Every
  write goes through a `SECURITY DEFINER` function (in `peeper`, using helpers in
  `peeper_private`) with `search_path` pinned to an empty path that
  acts only on `auth.uid()` and refuses an anonymous caller. RLS is enabled but not forced: the
  table owner (`postgres`) bypasses it, and only the `SECURITY DEFINER` functions run as owner,
  each scoped to `auth.uid()`. Those functions also rate-limit writes, cap each user's rows and
  envelope bytes, refuse an `hlc` that is malformed or more than 24 hours ahead, and accept a
  wrap only for a listed device (a foreign key ties `wrapped_keyrings` to `devices`). The server
  sees only ciphertext, public keys, wrapped bundles, pairing commitments and the plaintext
  `kind`, `hlc` and `deleted` of a record. It is trusted for availability and the device list, never for confidentiality or
  integrity (the limits of the key model above still apply).
- **The anon key is public.** Anyone can read it from the binary. It grants nothing without a
  user JWT, and the JWT grants only the user's own rows. In a shared project the anon key is
  public for the other app too, so sharing it adds no secret to protect.
- **Shared project: data is isolated per schema.** Peeper's tables sit in `peeper` with Row Level
  Security, and the other app's tables sit in its own schemas. A user JWT reaches only the rows
  that the policies of the schema in the request profile allow, so neither app's policies grant
  access to the other's tables. Peeper adds only `peeper` to the exposed schemas of the Data API
  and never `peeper_private`.
- **Shared project: Supabase Auth is shared.** Users, providers and the redirect allow-list belong
  to the project, not to an app. Supabase automatically links identities that have the same
  verified e-mail address. If the owner of the other app signs in to Peeper with a Google account
  whose e-mail matches their account in the other app, the Google sign-in can land on the same
  `auth.users` row. The Peeper access and refresh tokens are then also valid for the other app's
  API, because both apps trust the same project JWT secret. Mitigation: sign in to Peeper with a
  Google account whose e-mail differs from the other app's owner account. Enabling Google and
  adding the loopback redirect must not remove the providers and redirect entries that the other
  app uses.
- **Shared project: open sign-up and the loopback redirect.** With Google on and sign-up open, any
  Google account becomes an `authenticated` user of the whole project. The other app's policies
  must check the owner uid or a claim, never `to authenticated using (true)`; a
  `before-user-created` Auth hook or an allowlist can restrict sign-up. The loopback redirect
  `http://127.0.0.1:*/auth/callback` applies project-wide, so any app in the project can redirect
  there; the other app should use PKCE.
- **Server caps.** At most 32 devices per account. Wraps and the recovery wrap count toward the
  account's 32 MiB storage quota. `put_records` takes at most 1 MiB of envelopes per call and
  64 MiB per account per rolling hour, checked before anything is written. Anonymous Supabase
  users are refused (401).
- **Google never sees Peeper data, and Peeper never sees the Google password.** Peeper receives a
  Supabase session, not a Google token.

### Next: Android and iOS sign-in

Mobile uses the same Supabase project and the same PKCE flow, with a platform redirect: a custom
scheme or an app link on Android, and `ASWebAuthenticationSession` with a custom scheme on iOS (see
"Auth" above). Each redirect must be added to the Supabase redirect allow-list. This is not part
of this lane.

### Local mode is the default (2026-12-09)

Peeper is a local app first. With no account it runs in **Local mode**: every feature works and the
client sends no request to the backend. Signing in is an option, never a gate, and the mobile
apps have no account at all.

- **Setting.** `sync.cloud_off` (config, default `false`, not written when `false`; the schema
  version stays 2, and an older build ignores the key). When it is on, the sign-in is hidden, the
  session is not restored at start, and `SyncStart`, `SyncSignIn` and `SyncRestored` do nothing.
  The guard sits in both `state::update` and `composition::apply`, so no effect reaches the
  service even if a message slips through. A mock-backend test proves that no request is made,
  even when a session is stored.
- **Only while signed out.** Turning it on while signed in or busy is refused: the user signs out
  first, so a live session is never left behind. Turning it off saves the config and asks for a
  restore, which picks up a stored session.
- **Sign-out.** Sign-out asks for confirmation. A box, off by default, also calls
  `SyncKeys::forget_all_local`, which deletes the device id, the keyring, the device key and the
  pairing entries on this PC. Without the box the keys stay, so signing in again needs no new
  device approval. A pending pairing request from another device (`sync/pair-resp/<hash>`) cannot
  be listed, so its nonce can remain after a forget.

### Next lane: record push/pull

This lane makes the camera list and settings follow the account. It needs **no schema change**:
the `records` table, its RLS and `put_records` already exist. The work is in `camdeck-sync` (pure
codec and merge) and `src/camdeck-app/src/cloud/` (transport).

**Row and envelope.** One row per item, with `record_id` (uuid), `kind`, `hlc`, `deleted` and
`envelope` (bytea, at most 256 KiB). The envelope is the existing **record envelope v1** of
`camdeck-sync`: `"PSE"`, version `1`, key id (u32 big endian), a 24-byte XChaCha20 nonce, then
ciphertext and tag, sealed with `Keyring::seal` under the current key. The header holds the key id
only. There is no separate epoch byte: the key id names the key, and `Keyring::open` picks it. The
decrypted payload is UTF-8 JSON that starts with its own `schema` number, because the table has no
schema column. This lets the shape change without a migration.

**Kinds.** They are `camdeck_sync::RecordKind` and nothing else; the wire names are
`camera`, `camera_prefs`, `bridge_account`, `prefs`, `layout` and `schedule`. There is no secret
kind: camera passwords, verification codes and vendor tokens never sync (Q-11). The `secret` line
in the old "What syncs" list is superseded by "What syncs now". This lane ships `camera`,
`bridge_account` and `prefs`; the other three use the same machinery and follow.

| Kind | Rows | `record_id` | Payload |
|---|---|---|---|
| `camera` | one per camera | UUIDv5 of the camera's `DeviceId` under a fixed Peeper namespace | the `camera` fields of "What syncs" |
| `bridge_account` | one per bridge account | UUIDv5 of `bridge/<bridge>/<account>` under the same namespace | display name and credential refs, never the secrets |
| `prefs` | one per account | UUIDv5 of `prefs` under the same namespace | the `prefs` fields of "What syncs" |

The same camera added by hand on two PCs has two `DeviceId`s and so two records. This is
accepted.

**AAD.** `record_aad(kind, record_id)` is `"peeper-sync/v1" 0x00 kind 0x00 id`. It stops a server
from moving a ciphertext to another record or kind. It does **not** bind the user id or the `hlc`.
Server-side last-writer-wins by `hlc`, plus the client refusing an `hlc` below the one it already
holds, covers accidents and a replay of an old copy of the same record. It does not cover a
malicious server that re-stamps an old ciphertext with a newer `hlc` to win the rule. So this lane
adds `record_aad_v2(kind, record_id, user_id, hlc)`: `"peeper-sync/v2"` followed by the four
fields, each after a `0x00`, with `user_id` the Supabase user id. The envelope layout does not
change, because the `aad` is caller-supplied. A row whose AAD does not authenticate is dropped as
unreadable. This is a code change in `camdeck-sync`, not a schema change. A tombstone has no
envelope, so its `hlc` is not authenticated; the server can already delete or withhold rows (see
the threat model), so this adds no power.

**HLC.** A fixed-width string `<13-digit unix ms>-<6-digit counter>-<device uuid>`: at most 57
characters, within the 64 of the column, and it sorts in time order as plain text. It replaces the
"wall milliseconds + 16-bit counter + 8-hex device id" line in "Data model and conflicts". A device
stamps the larger of its clock and the highest HLC it has seen, and raises the counter on a tie. A
remote HLC more than 24 hours ahead of the local clock is not adopted, and its row is skipped.
The server refuses the same in `put_records`: an `hlc` that does not match the format or is more
than 24 hours ahead of the server clock fails the whole call.

**Conflict rule.** Last writer wins per record by HLC. The server applies it in `put_records`: a
row is written only if its `hlc` sorts after the stored one, and older or equal rows are skipped,
not errors. The client applies it again on merge: a pulled row replaces the local item only if its
HLC is higher than the HLC kept for that record in `sync-state.toml`. A tie goes to the larger
device uuid. Two edits to different fields of one camera lose one of them, as accepted above.

**Tombstones.** Deleting an item pushes `deleted = true` with a fresh HLC; the envelope may be
null. The migration has no purge job, so the 90-day rule of "Data model and conflicts" is a later
change. Until then, tombstones stay, and a device that was offline for a long time still sees the
delete.

**Push.** The dirty set in `<DataDir>/sync-state.toml` goes out in batches of at most 100 through
`POST /rest/v1/rpc/put_records`. The client pulls first, then stamps and pushes, so a new HLC
sorts above everything the server held at that moment. The answer is a count; fewer rows written
than sent means a newer row was already there, so the client pulls again and merges. Before every
push the client compares its keyring epoch with the account epoch. If the account is ahead, it
runs the key step first and does not seal with a key that a removed device may know.

**Pull.** `GET /rest/v1/records?select=record_id,kind,hlc,deleted,envelope&hlc=gt.<cursor>&order=hlc.asc&limit=500`,
repeated until a page has fewer than 500 rows. The cursor is the highest HLC applied. It is kept
per account (by user id) in `<DataDir>/sync-state.toml`, outside `config.toml`, and is not a
secret. To cover rows pushed late by a device with a slow clock, the request uses a cursor 10
minutes behind; applying a row twice is harmless because the merge is idempotent. An empty cursor
omits the `hlc` filter. Applying a row writes through the existing `ConfigStore`, so validation
and migration still apply.

**Keys.**

- *Reading.* The header names the key id, and the keyring opens the record with that key. It holds
  the current key and up to 16 old ones, so records sealed under an older key still open.
- *Unknown key id.* A row sealed under a key this device does not have (it is one rotation behind,
  or the key is more than 16 rotations old) is not opened. The client puts its record id in an
  "unreadable" set in `sync-state.toml`, carries on with the pull, and retries that set after
  every keyring change. It never deletes a local item because a row was unreadable.
- *Re-sealing.* A rotation does not re-encrypt old rows (a known limit above). An item is sealed
  under the current key the next time it is written. A device that still holds an item the account
  can no longer open writes it again with a new HLC.
- *After a device removal.* Removing a device rotates the keyring. The remaining devices adopt the
  new keyring at their next key check and seal with the new key from then on. A device that has
  not adopted it yet does not push (the epoch check above). Rows written before the removal stay
  readable to the removed device, as "Known limits" says.

**What the UI shows.** **Sync now** and the title-bar status move from "keys only" to the normal
states (syncing, up to date, failed). The Peeper account group shows the time of the last sync and
how many records came down and went up. If the unreadable set is not empty, it says how many items
could not be opened on this PC yet. The "keys only" text goes away when this lane ships.

## Consequences

Good:
- Sync works on all three platforms with no server, no cost and no
  cloud OK needed for P0 and P1.
- Secrets are never plaintext outside the device. Losing a backend
  loses nothing a user cannot rebuild.
- One crypto and merge core serves any backend, so A or B is a swap.
- `peeper.exe` stays free of TLS crates.

Bad:
- Not a real account until P2. The owner's "login like Beeper" is
  delayed.
- A lost passphrase with no recovery key and no unlocked device loses
  the secrets.
- LWW per record can drop one of two concurrent edits to the same
  camera.
- Two new crypto crates enter the dependency set and need review.
- Mobile syncs only when the app is open.

## What would change this decision

- The owner wants a one-tap account for end users: go to P2 earlier,
  choose A with Pro or B.
- The owner is the only user: A on the free tier plus a keep-alive is
  acceptable, and the pause risk shrinks.
- iOS cannot write to a cloud-drive folder from a sideloaded app: C
  fails on iOS, so P2 moves up.
- Cloudflare offers free transactional mail or built-in auth: B
  becomes cheap and beats A.
- Supabase passkeys leave beta with Swift and Kotlin support.

## Alternatives rejected

- Vercel + Next.js: no web front end is needed, Hobby is
  non-commercial, and it adds a second platform.
- PocketBase self-host: needs an always-on host (about $4 per month),
  is pre-1.0, and a server contradicts ADR-0042.
- Reuse the web POC (ADR-0045): it is a local sidecar, not a sync
  service. Reuse nothing but its Argon2id parameter knowledge.
- iCloud, Google Drive or OneDrive APIs: iCloud is not signable with a
  free Apple ID, and each other API needs its own OAuth app.
- Plaintext metadata with encrypted secrets: two rules, more leaks.

## Open owner questions

1. Hosted backend: none, owner-run for everyone, or bring your own? Decided 2026-12-08: one
   owner-run Supabase project (Free plan). Whether to keep it free long term, and the privacy
   statement for other users' e-mail addresses, stay with the owner.
2. Sign-in method for P2. Decided 2026-12-08: Google only.
3. Recovery key: offer it or not. Answered 2026-12-08: a one-time recovery code, see the
   update above.
4. Do LAN hosts sync? Do layouts and shortcuts sync later? Still open. The "What syncs" lists
   above stand until the owner answers.

## Sources

- https://supabase.com/pricing
- https://supabase.com/docs/guides/platform/free-project-pausing
- https://supabase.com/docs/guides/platform/billing-on-supabase
- https://supabase.com/docs/guides/auth/auth-smtp
- https://supabase.com/changelog/46458-passkeys-for-supabase-auth-beta
- https://vercel.com/docs/plans/hobby
- https://vercel.com/docs/limits/fair-use-guidelines
- https://developers.cloudflare.com/workers/platform/limits/
- https://developers.cloudflare.com/d1/platform/pricing/
- https://developers.cloudflare.com/r2/pricing/
- https://pocketbase.io/faq/
- https://www.rfc-editor.org/rfc/rfc9106.html (section 4)
- https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html
