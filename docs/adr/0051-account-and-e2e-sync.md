# ADR-0051: Account sign-in and end-to-end encrypted config sync

- Status: Proposed (backend); key model accepted 2026-12-08 (Q-11 = A)
- Date: 2026-12-07, updated 2026-12-08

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
  sessions, app keys and secrets. The user enters them again on each device. Reasons: these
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
  No code talks to a network directory. Tests use `camdeck_sync::memory::MemoryDirectory` (behind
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

### Backend work waiting on owner OK

Nothing below exists. No table, function or project was created. Sketch for Supabase
(option A); the same shape fits option B.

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
- Auth method, SMTP and plan: the open owner questions above.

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

1. Hosted backend: none, owner-run for everyone, or bring your own?
2. Sign-in method for P2.
3. Recovery key: offer it or not. Answered 2026-12-08: a one-time recovery code, see the
   update above.
4. Do LAN hosts sync? Do layouts and shortcuts sync later?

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
