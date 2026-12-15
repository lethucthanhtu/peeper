# ADR-0063: Record sync for cameras and settings

- Status: Accepted
- Date: 2026-12-09
- Builds on: [ADR-0051](0051-account-and-e2e-sync.md) ("Next lane: record push/pull"),
  [ADR-0061](0061-sign-in-sync-flow.md)
- Amended by [ADR-0081](0081-account-pull-all.md) (2026-12-14): more record kinds sync (a `Secret` kind, camera preferences, a second address).
- Amended by [ADR-0083](0083-sync-cloud-bridge-sign-ins.md) (2026-12-15): bridge sign-in fields (vendor account passwords, Imou appId/appSecret) sync as `secret` records when **Sync camera passwords** is on; vendor tokens still never sync.
- Amended by [ADR-0085](0085-peeper-account-is-the-only-sign-in.md) (Proposed 2026-12-16):
  a synced vendor session would need an expiry, because `secret` rows are never
  tombstoned and a sign-out cannot reach the other devices.
- Spec: [2026-12-09-record-sync](../superpowers/specs/2026-12-09-record-sync.md)

## Context

Sign-in, the account keyring and device pairing ship (ADR-0051, ADR-0061), but a sync only checks
the keys and says "cameras and settings don't sync yet". The `records` table, its RLS and
`put_records` exist on the server. This ADR fixes the open points of ADR-0051's next-lane design
and records what changed from it.

## Decision

1. **Kinds in this lane: `camera` and `prefs`.** `bridge_account`, `camera_prefs`, `layout` and
   `schedule` follow later on the same machinery. `bridge_account` waits because a new PC would get
   accounts without their credentials and needs its own "sign in again" UX.
2. **Random UUIDv4 record ids** (changes ADR-0051's UUIDv5). The id is made once by the first
   device to push the item and kept locally as `record_id -> (kind, local id)`. A UUIDv5 of a
   `DeviceId` would be an unkeyed hash of a value that can hold a vendor serial.
3. **Addresses inside the envelope, behind one flag (Q-24, confirmed by the owner).** Host, RTSP
   and ONVIF ports, username and stream paths sync only inside the E2EE envelope. They are behind
   the single constant `SYNC_CAMERA_ADDRESSES` in the record mapper, so turning them off is a flag
   flip. Passwords, appKey/appSecret, tokens and verification codes never sync. *Amended by
   ADR-0081 and ADR-0083:* passwords, verification codes and vendor sign-in fields (including the
   Imou appSecret) now sync as `secret` records; tokens still never do.
4. **Client-side natural-key merge (Q-24, confirmed by the owner).** On first sync, local items
   and decrypted remote records match by `DeviceId` or `provider + host + rtsp_port`, after
   decrypt, on the device. No host, IP or serial, and no unkeyed hash of them, is ever a
   server-visible id or column. Remote duplicates collapse to the smallest record id and the
   others are tombstoned; a local camera keeps its `DeviceId`, so its secret stays.
5. **AAD v2** `"peeper-sync/v2" 0 kind 0 record_id 0 user_id 0 hlc` on envelope v1. It binds
   the account and the HLC, so a server cannot move a ciphertext between accounts or re-stamp an
   old one to win last-writer-wins. Payload JSON carries `schema: 1`; payloads over 256 KiB are
   refused before sealing.
6. **HLC + last-writer-wins per record**, text order of `<ms13>-<counter6>-<device uuid>`.
   A pulled HLC equal to or below the kept one is ignored (replay, rollback). A remote HLC more
   than 24 h ahead is refused. Tombstones are ordinary writes: the newer of edit and delete wins.
7. **Edit detection by digest.** The state keeps a SHA-256 of each synced payload. A changed
   digest is stamped and queued; a vanished item with a synced record becomes a tombstone; with
   no state, deletes are never inferred. The queue is persisted, so offline edits survive.
8. **Pull** is incremental with a 10-minute overlap, plus a full reconcile (list ids and HLCs,
   fetch the differing rows) on the first round after start and every 6 hours, so a row written
   late by a slow clock is never missed for long.
9. **Push** in greedy batches of at most 100 rows and 1 MiB of envelopes. 429 and network errors
   pause with backoff (30 s doubling to 15 min, jitter); 413 is an "account storage is full" error;
   401 asks to sign in again.
10. **Engine pure in `camdeck-sync::records`** (HLC, envelope, merge, state, batching, backoff), with
    seeded randomised property tests and no new dependencies. Transport is `RecordTransport` in
    `cloud/records.rs`; the app wiring is `record_sync/`. Remote changes go through existing
    `AppState` messages, so the config is saved by the normal path.
11. **Sign-out** stops rounds and cancels the round in flight: a phase still running returns
    `Cancelled` and stores nothing, so it cannot finish under the next account. It keeps the
    per-user state, so signing in again resumes without duplicates; "remove sync data from this
    PC" also deletes it. **Local mode** never runs a round.
12. **Mobile** is not in this lane; `camdeck-mobile` has no key step yet.
13. **One account per data folder.** The OS credential store is shared by every Peeper profile of
    a Windows user, so each data folder (`CAMDECK_HOME`) gets a random profile id in its
    `sync-profile-id` file and every `camdeck-sync/` credential (session, device key, keyring, PIN,
    pairing state) is filed under `camdeck-sync/<profile id>/` (`cloud/profile.rs`). A second
    profile starts signed out. On upgrade, only the default data folder (no `CAMDECK_HOME`) takes
    over the old global entries, once; it never overwrites an entry it already has. A damaged id
    file turns sync off instead of creating a new profile.
14. **Applying pulled changes and pacing.** A round has two phases. First the runner checks the
    session, then pulls and merges off the UI thread. Then the UI thread applies the result through
    the normal `AppState` messages (add, edit and remove camera, set theme and so on), so tiles,
    layout and the saved config react as to a local edit, and the config is saved once per round.
    Last, the runner pushes. A round runs every 5 minutes and 10 seconds after a local edit to a
    synced field. Offline, it backs off from 30 s, doubling to 15 min, with jitter, and edits do not
    shorten that wait. Other errors stop automatic rounds until the user acts. The app timer ticks
    every 5 s and only while a round is planned. `needs_secret` (the per-PC "password stored"
    switch) does not sync: a camera pulled to a new PC asks for its password there. When a pulled
    change moves a LAN camera (host, RTSP or ONVIF port, or user name), the UI thread deletes the
    stored password before the config is saved and the tile reopens, so the old password never
    goes to the new target. An edit saved while a round runs makes the next round come 10 s after
    it instead of 5 minutes.

## What never syncs

Allowlist mapper; full list in the spec. In short: every secret (camera passwords, bridge
credentials, appKey/appSecret, tokens, verification codes, CAPTCHA), sign-in tokens, device keys,
the keyring and recovery code, the `[sync]` and `mcp` sections, local paths, window state and
layout, decoder and GPU choices, detection hardware settings, per-device switches, and for now
per-camera extras and bridge accounts.

*Amended by ADR-0081 and ADR-0083:* camera passwords and bridge sign-in fields (vendor account
passwords, Imou appId/appSecret) now sync as `secret` records when **Sync camera passwords** is on.
Vendor tokens, SMS codes and CAPTCHA answers still never sync.

## Threat notes

What the server (or anyone with its database) sees per record: the user id, a random record id,
the kind, the HLC (write time in ms, a counter, and the writing device's random uuid), the deleted
flag, the envelope size, the key id in the envelope header, and when calls are made. It does not
see names, hosts, usernames, paths or any setting value.

- The server can withhold, delete or roll back rows (ADR-0051). AAD v2 stops it from forging,
  moving or re-stamping them. Tombstones are sealed too: a delete seals the fixed marker
  `peeper-tombstone/v1` under the same key and AAD v2 as a live version, and a pulled deleted row
  counts only when its envelope opens to exactly that marker under its own kind, record id, user
  id and HLC. A deleted row with no envelope, a bad one, one replayed under another record or HLC,
  or a live row that holds the marker is unreadable and changes nothing. So a server can still
  withhold or roll back rows, but it cannot make a device delete a record by flipping the flag.
  The server stores the envelope of a deleted row unchanged (`put_records` accepts it), so this
  needs no migration.
- A removed device that kept the old keyring can read rows sealed before the rotation (ADR-0051
  known limit). Rows are re-sealed under the current key when next written.
- The client never logs payloads or decrypted rows, only counts.
- HLCs reveal when a device edits. Accepted.
- Round timing (every 5 minutes, and soon after an edit) shows the server roughly when a device is
  on and when the user edits. Accepted.
- Profiles on one PC are separated by the profile id, not by the folder path: the id is random,
  is never derived from or logged with the path, and never leaves the device. Anyone who can copy
  a data folder can already read that Windows user's credential store, so a copied folder sharing
  the account is not a new exposure. Other credentials (camera passwords, MCP token) are unchanged.

## Consequences

Good: cameras and settings follow the account with no schema change; offline edits survive;
first sync on a second PC does not duplicate cameras; secrets stay on the device.

Bad: two edits to different fields of one camera keep one (LWW per record). Settings are worse:
all synced settings are one `prefs` record, so if two devices change different settings between
two rounds, the device with the older stamp loses all its changes, not only the setting both
touched. The user sees a setting go back to its old value after a sync. Splitting `prefs` into one
record per setting group would fix it and is not done yet. Per-camera extras and bridge accounts do
not sync yet. Migration: tombstones written by an older client carry no
envelope, so a client with sealed tombstones reads them as unreadable and ignores them. Such a
delete does not reach the new client until the record is deleted again, and the record counts in
the unreadable total until then. Update all devices of an account together.
