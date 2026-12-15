# ADR-0066: Family share and opt-in credential sync

- Status: Accepted 2026-12-09 by the owner after three security reviews (amends ADR-0051 and ADR-0063)
- Date: 2026-12-09 (revised the same day after security review 1)
- Amended by [ADR-0077](0077-easy-mode-server-escrowed-recovery-code.md) (2026-12-13): the
  `secret` kind below must sync only on a Strict account (§3). On an Easy account the server holds
  the recovery code, so **Sync camera passwords** must be unavailable. The `secret` kind does not
  exist yet. The lane that builds it must gate on local, authenticated state, never on the escrow
  row the server reports, and must turn the switch off when the account switches to Easy.
- Amended by [ADR-0081](0081-account-pull-all.md) (2026-12-14): the `Secret` kind also syncs on an Easy account, default on, with one warning line.
- Amended by [ADR-0083](0083-sync-cloud-bridge-sign-ins.md) (2026-12-15): vendor account passwords and the Imou appId/appSecret sync as `bridge-login` secret records to the user's own devices (§3, §5). Family share still never shares them.
- Design: [family share design](../superpowers/specs/2026-12-09-family-share-design.md)
- Plan: [family share plan](../superpowers/plans/2026-12-09-family-share.md)

## Context

ADR-0051 and ADR-0063 sync one person's settings between their own PCs. The server holds only
encrypted envelopes, and camera passwords, verification codes and vendor tokens are never synced:
there is no `secret` record kind.

The owner wants two more things (Q-29, Q-30):

1. **Family share.** People in one household who each use Peeper can share cameras. For each
   shared camera they share its name and group, its presets (including preset schedules), its
   detection areas and alerts (alert mode, quiet hours), plus the grid layout and the site map.
   Both sides can edit.
2. **Credential sync, off by default.** When the user turns it on, LAN camera passwords and device
   verification codes are end-to-end encrypted. They sync to the user's own devices and, camera by
   camera, to the family members the user picks. Vendor cloud tokens and vendor account passwords
   are never synced or shared.

Constraints that shape the design:

- Sync is not connected in any release yet (production builds install `DisabledSyncService` and
  `NoKeys`). There is no user data in production to migrate, only test accounts.
- The backend is the same Supabase project as ADR-0051 (Free plan, Google sign-in only). The
  server must stay unable to read content and unable to change who is in a family without a
  member noticing.
- Crypto comes only from audited crates with MIT, Apache-2.0, BSD or ISC licences. The crates
  already in use are chacha20poly1305 (Apache-2.0 OR MIT), x25519-dalek and curve25519-dalek
  (BSD-3-Clause), hkdf, hmac and sha2 (MIT OR Apache-2.0), zeroize (Apache-2.0 OR MIT) and subtle
  (BSD-3-Clause). This design adds one crate: ed25519-dalek (BSD-3-Clause), in the release that
  builds on the curve25519-dalek already in `Cargo.lock`. Adding it is an owner gate.
- Vendors also have their own sharing (an EZVIZ or Imou camera shared with another vendor
  account). The bridges carry no "shared" flag today. The only signal is the same serial showing
  up under two connected accounts. Vendor sharing grants the right to stream. A Peeper share
  never grants that.

Security review 1 (independent, design only) asked for changes: 1 P0, 5 P1 and 14 P2 findings.
This revision addresses all of them. Where a finding offered two fixes, the one not taken is
listed under Alternatives.

## Decision

### 1. Share groups and membership

A **share group** ("family") is a set of Peeper accounts. Each account can be in at most 8 groups,
and a group has at most 16 members.

- **Roles.** The creator is an **admin**. Admins invite, approve, remove and promote members and
  rotate the group key. A **member** edits the shared settings, shares their own cameras into the
  group and can leave. Any member may share a camera. The person who shared a camera (its
  **sharer**) is the only one who can change its connection details, lock it, or pick who gets its
  connection details and credentials. An admin may only unshare it or take a recipient off it.
- **Limits on admins.** An admin cannot remove or demote another admin; an admin can only step
  down or leave. The last admin cannot leave while other members remain until they promote
  someone. A compromised admin can therefore remove members, but not take over the group from
  the other admins.
- **Joining by invite.** An admin makes an invite: a random 128-bit secret `s`. The admin passes
  it on as a link (the secret sits in the URL fragment, so it never reaches a web server), a QR
  code, or a code of 26 letters and digits to read out. The server stores only an id derived from
  `s` and a small blob encrypted under a key derived from `s` (group name, the admin's identity
  keys, and the membership log sequence number and head hash at the time of the invite). An
  invite expires after 48 hours, works once, and an admin can cancel it. A group has at most 5
  pending joiners at a time; pending joiners count toward the 16-member cap and expire after 7
  days.
- **The joiner proves they hold the invite.** The joiner signs in to Peeper (a new or existing
  account). Their client opens the blob and pins the admin's identity keys and the log head from
  it. It then posts its user id, identity public keys, display name and a commitment to a fresh
  nonce, all **encrypted** under a key derived from `s`, so the server learns neither the name nor
  the keys. The post carries an HMAC keyed from `s` over the bound fields, and the joiner signs the
  same bytes with `IK_sig`. The admin's client checks both before it goes on. A server in the
  middle does not know `s`, so it cannot swap either side's keys.
- **Both sides compare a join code (commit, then reveal).** Anyone who saw the invite link could
  race the intended person, and a hostile server could help them. So the code is built in three
  steps, as in ADR-0051 pairing v2: the joiner commits to a nonce `n_j`; the admin's client answers
  with its own nonce `n_a`; then the joiner reveals `n_j`. Both screens show a **join code** of 16
  base32 characters (80 bits, four groups of four) derived from the bound fields and both nonces.
  Because the joiner is bound to `n_j` before it sees `n_a`, an attacker gets one guess per
  attempt instead of grinding keys offline. The approval dialog also shows the joiner's name and
  key fingerprint. The admin approves only when the joiner reads out the same code (in person or
  on a call). Exact derivations are in the spec (§4.3).
- **Approval.** An admin taps **Approve** after the checks pass and the codes match. Approval
  signs the joiner's keys into the membership log and wraps the group key for them. That step
  needs an admin's device to be online.
- **No direct add in v1.** Every member joins through an invite, even one the admin already shares
  another group with, so nobody is placed in a group without their own consent. v1 has no search
  by e-mail, because that would let anyone with an account test which e-mails use Peeper. Members
  see each other's chosen display names, never e-mail addresses.
- **Leaving.** A member who leaves appends a signed `leave` entry. In the same server call their
  membership turns into a `removed` tombstone, every key wrap they held is deleted and the group
  enters a pending rotation (§2). The leaver never picks the next key; the next admin client that
  comes online does.
- **Vendor shared-device hints never share anything.** When the same serial appears under a
  member's vendor account and the sharer's, Peeper may show "This camera may be the same as
  *Kitchen* shared by *Mai*. Link them?". Linking is a manual tap, and it only maps the member's
  local camera to the shared record. The match uses a keyed hash computed on the client
  (HMAC-SHA-256 over provider and serial under a per-group **match key** that is made once with
  the group and handed to members inside the `group_meta` record, so it does not change when the
  group key rotates). The hash sits inside the encrypted envelope, so the server never sees a
  serial or its hash.

### 2. Identity and key model

- **Identity keys per user.** Each account gets an identity: an X25519 key pair `IK_dh`, used to
  receive key wraps, and an Ed25519 key pair `IK_sig`, used to sign. Both live in the ADR-0051
  account bundle (bundle format v2), so every one of the user's own devices holds them and gets
  them through the existing pairing and recovery paths. The public halves sit in
  `peeper.identities` together with a self-signature and an identity epoch.
- **Bundle v2 upgrade and pinned heads.** Upgrading a bundle from v1 to v2 bumps the account
  epoch, so ADR-0051's "refuse an older epoch" rule stops a stale v1 bundle from being served
  back. Pinned membership log heads (one `(group_id, seq, head hash)` per group) live in the
  bundle. A client commits the bundle when one of its pins advances, at most once per sync round;
  log entries are rare, so this is cheap. Each device also keeps the pins locally. A device
  refuses a bundle that lacks a group it has pinned, or whose head is not on the chain the device
  already holds, unless the device has seen its own signed `leave` or `remove` for that group.
- **Pinning.** Nobody trusts the server's copy of another user's key. A client learns a member's
  keys only from the invite exchange or from a membership log entry signed by an admin it already
  trusts. Each member page shows a **safety code** of 100 bits (20 base32 characters in groups of
  four) over both users' identity keys. People who want to can compare it in person.
- **Group key.** Each group has one current symmetric key `GK` (256 bits, `u32` key id, an
  epoch). Old keys are not kept, because every rotation re-seals all live rows. An admin wraps
  `GK` for each member's `IK_dh`.
- **Key wraps reuse ADR-0051 wrap v2 unchanged.** A wrap is made by `device::seal_to` and opened
  by `device::open_from` (`src/camdeck-sync/src/device.rs`), exactly as for device keyrings:
  mode 1 (sender-authenticated): the sender calls `seal_to(&DevicePublic(recipient IK_dh),
  WrapAuth::Device(&DeviceSecret::from_bytes(sender IK_dh)), epoch, &context, &key)` and the
  recipient calls `open_from(&own IK_dh secret, &wrapped, WrapCheck::Devices(&[DevicePublic(pinned
  sender IK_dh)]), &context)`, where the pinned sender is the admin for a `GK` and the sharer for a
  `CK`. `WrapAuth::Psk` is never used. `IK_dh` is a key of its own, never one of the ADR-0051
  device keys. The header's epoch field carries `key_epoch` for a `GK` and the scope's `ck_epoch`
  for a `CK`, with the same `peeper-sync/v2 keyring-wrap` HKDF info. No new key schedule is
  added. The share binding goes into the AEAD context argument instead:
  `lp("peeper-share-wrap/v1") lp(group_id) lp(scope) lp(key_id) lp(epoch) lp(sender_user_id)
  lp(recipient_user_id)`, where `lp` is a 4-byte big-endian length followed by the bytes. The
  context is part of the associated data together with the wrap header, so a wrap cannot be
  replayed into another group, camera, epoch or recipient. Its first byte is 0x00 (from the length
  prefix), so it cannot collide with the existing `device:` and `recovery:` contexts. A client
  accepts a `GK` wrap only from an admin, and a `CK` wrap only from that camera's sharer.
- **Credential key per camera.** Each camera whose connection details or credentials are shared
  has its own key `CK`, wrapped only for the members the sharer picked (and the sharer). The group
  key never opens them, so a member who was not picked gets nothing even if they hold `GK`. A
  group shares at most 30 cameras.
- **Shared record envelope.** Shared records reuse envelope v1 (`"PSE" | 1 | key id | nonce |
  ciphertext and tag`, XChaCha20-Poly1305) under `GK`, or under `CK` for a camera's address and
  credentials. The associated data uses the label `peeper-share/v3` and binds, each
  length-prefixed, `group_id`, `scope`, `kind`, `record_id`, `hlc`, `owner_user_id`,
  `author_user_id`, `key_epoch` and `ck_epoch`. A group-scope row sets `key_epoch` (the GK
  epoch) and leaves `ck_epoch` empty; a camera-scope row sets `ck_epoch` (that camera's CK epoch)
  and leaves `key_epoch` empty, so a GK rotation never touches CK rows. The spec (§4.1) holds the
  one normative table of every label, and §4.2 the normative byte encoding (`lp` = u32
  big-endian length, UUIDs as 16 raw bytes, integers as u64 big-endian, strings UTF-8); every
  label and `rid()` has a known-answer test.
- **Writer signatures bound to a log position.** The author signs the record's stable content with
  `IK_sig`: `group_id`, `scope`, `kind`, `record_id`, `hlc`, `owner_user_id`, `author_user_id`,
  the author's identity epoch, the membership log `seq` the author had verified when writing, the
  `locked` and `deleted` flags, and the SHA-256 of the plaintext. That signature lives inside the
  ciphertext, so it survives re-sealing. A reader accepts it only if the key was the author's
  current, confirmed key at that log position, and the position is not older than the current
  epoch's `rotate` entry unless the latest reseal attestation lists the row. Validity is decided
  by log position and identity epoch, never by the `hlc` the writer chose. The server keeps a
  plain copy of the signed `log_seq` and refuses a group-scope write whose `log_seq` is before
  the current (or pending) epoch's `rotate` entry; readers ignore a row whose copy and signed
  value differ. Signatures use Ed25519 strict verification.
- **Reseal attestation.** When an admin finishes a rotation, it signs an attestation over the
  group, the new epoch, the `rotate` entry's seq and the sorted list of `(record_id, hlc,
  SHA-256(plaintext))` for the rows this admin re-sealed in this rotation (live rows and
  tombstones), and the server checks the count. The admin's client re-seals and lists a row only
  after it passes the reader rules. Rows that members wrote fresh under the new epoch
  are not listed and must carry a `log_seq` at or after the `rotate` entry instead, so a back-dated
  fresh row cannot borrow the attestation. New devices and new members check what they pull
  against it, so a server cannot roll them back to older valid rows from before the last
  rotation.
- **Author and physical writer.** The server keeps two columns: `author_user_id`, which must be
  the caller on a normal write and is copied unchanged when an admin re-seals a row, and
  `resealed_by`, which records the admin who re-sealed it. The signed and authenticated field is
  the author.
- **Ownership is bound by a signed log entry.** Sharing a camera appends a `share` entry signed by
  the sharer that names the group, the camera's record id and the sharer. Readers accept a
  `shared_camera` row only if its owner and author match that entry. Every other per-camera record
  (`camera_address`, `camera_recipients`, the editable settings records and `secret`) has a record
  id derived from the group, the camera record id and the kind, so there is exactly one row per
  camera and kind and nobody can plant a second one. The server checks the same derivation.
- **Who may write what.** `shared_camera` (runner, cloud match, lock flags), `camera_address` and
  `camera_recipients` and every `secret` are sharer-only: no admin may write them. Other members
  edit names, presets, schedules, areas, alerts, the layout and the site map. When the sharer
  locks a camera, its alert, area and schedule records become sharer-only too, on the server and
  on every client. `kind`, `scope` and the owner never change after the first write.
- **Address pinning.** A client pins, per (device, camera), the address it last used with a
  shared password. On first use, and whenever the address differs, it asks the user before it
  sends a shared password and shows the host. A main or sub stream path whose query carries
  credential-style parameters (`user=`, `password=`, `token=` and similar) is refused by the
  mapper.
- **Pending rotation instead of one big call.** Removing someone is split in two, so the removal
  itself has no size dependency:
  1. **Revoke (small, immediate).** `begin_rotation` appends the signed `remove`, `leave` or
     `confirm_key` entry and a `rotate` intent, turns the membership row into a `removed`
     tombstone (for remove and leave), deletes every wrap the subject held, marks the subject's
     `CK` scopes stale and sets `pending_epoch = n + 1`. From then on the server refuses every
     group-scope write sealed under epoch `n` and every write by a non-member, and clients hold their outbox
     for that group. This also closes the window after a `leave` where others would keep writing
     under the old key.
  2. **Re-key (resumable).** An admin publishes the `GK_{n+1}` wraps for the remaining members, so
     new writes resume under the new epoch. It then re-seals the old group-scope rows in chunks of at most
     100 rows or 1 MiB per call (a row already rewritten under `n + 1` is skipped, so a member
     cannot stall it by writing newer rows), and finally signs the reseal attestation. The epoch
     becomes current only when no group-scope row under epoch `n` remains. Camera-scope rows are
     sealed under a `CK` the admin does not hold: they are never re-sealed, never counted by the
     finish step, and keep their own `ck_epoch` until the sharer re-keys (next bullet). A family
     that shares a password can therefore always finish a rotation.
  `put_shared_records` enforces this (the first draft did not): `key_epoch` of a group-scope row must equal the
  group's `epoch` when no rotation is pending, or `pending_epoch` once its wraps are published;
  while wraps are not yet published every write is refused with 409 `rotation_pending`, and any
  other value is 409 `epoch_mismatch`. A camera-scope row's `ck_epoch` must equal the epoch of
  the scope's current CK wraps (spec §6).
  The group size is bounded by construction (spec §7): each kind has a row cap, per-camera kinds
  have one row per camera, and the live bytes of a group, tombstones included, are capped at
  4 MiB, which one admin client re-seals in a few calls. A member who is not an admin may own at
  most a third of each row cap (counted on `owner_user_id`, which never changes, so editing other
  people's rows never counts) and author at most a third of the bytes; admins are exempt.
  Tombstones of owners who are gone are deleted after a 90-day retention window, so a device that
  missed the delete cannot bring the record back (a device that has not synced for 90 days does a
  full pull first). Before re-sealing, the admin's client runs the reader rules on each row and
  never re-seals or attests a row that fails them; it overwrites that row with its own signed
  tombstone under the new epoch, which members see as "Removed by <admin>" with Undo. The server
  never deletes a group row on an admin's word alone: `reseal_chunk` deletes only the rows of
  cameras with an `unshare` entry. A member who fills the group cannot block their own removal, and a pgTAP
  test proves it.
- **Credential keys after a removal.** An admin may not hold a camera's `CK`. So the revoke step
  marks every `CK` scope the removed person held as **stale**. Clients hide stale rows. The
  sharer's client, at its next sync, makes a new `CK` under a higher `ck_epoch`, wraps it for the
  members listed in its own signed `camera_recipients` record (the only source of the list) minus
  anyone no longer in the group or dropped by an admin, and re-publishes the address and secret
  under it. The sharer also gets the "change the camera password" card (§6). An admin can take a
  recipient off a camera but can never add one or write a wrap. Taking someone off writes a signed
  `camera_drop` log entry (and marks the scope stale). A drop may name only an active member
  who is not the camera's sharer, so an admin cannot block a sharer's own re-key; the server
  refuses any other subject. The sharer's client removes that person
  from its `camera_recipients` record and the server refuses a CK wrap for them, until an admin
  writes `camera_undrop` (**Allow again**). So the sharer's next re-key cannot quietly undo the
  admin's decision.
- **A removed sharer's cameras.** When the removed or leaving person shared cameras, the rotating
  admin unshares them: it writes `unshare` log entries, and the server deletes every row of those
  cameras (GK and CK) and their wraps outright, with no tombstones; the `unshare` entry is the
  signal every client acts on. Remaining members are told "Mai's camera
  *Gate* is no longer shared" and keep a personal copy of the names and presets, as with any
  unshare.
- **Device loss.** Removing one of your own devices (ADR-0051) already rotates the account keyring
  and `A`. It now also rotates your identity keys, bumps the server-side identity epoch, revokes
  the removed device's Peeper session (a prerequisite this ADR adds to ADR-0051) and re-seals your
  account-scope `secret` rows under the new account key. Your client publishes the new keys in a
  **key-change entry** signed by the old `IK_sig` and the new one. Other members' clients do not
  trust the new keys automatically. They show "Mai's key changed. Compare the safety code with Mai
  before Peeper shares with this key." When someone confirms, the confirmation is treated like a
  removal of the old identity: it starts a group-key rotation through the path above and marks
  Mai's `CK` scopes stale, so the stolen device loses `GK` and every `CK` it held at the next
  rotation. Until then nobody wraps a key for the new identity, and writes under it show as
  unverified.
- **Who confirms a key change.** Any admin may confirm. When the subject is the only admin, any
  member who compared the safety code with them may confirm instead, and the subject's double
  signature on the `key_change` entry is required. This keeps a one-admin family from being stuck.

### 3. The `secret` record kind (opt-in)

ADR-0063 has six kinds and on purpose has no `secret`. This ADR adds `secret` in two scopes, both
off until the user turns on **Sync camera passwords** (Settings > Account, off by default):

- **Account scope.** Sealed under the account keyring, so only the user's own devices read it. A
  device removal re-seals these rows under the new account key (§2).
- **Shared scope.** Sealed under the camera's `CK`, so only the members the sharer picked read it.
  Only the camera's sharer may write it.

**What it holds.** `{schema: 1, camera: <shared or account camera record id>, kind: lan_password
| verification_code, value}`. `value` is at most 2048 bytes, so it fits the 2560-byte limit of the
Windows credential store. The camera record id and `kind` are bound into the record id and the
associated data, so a password cannot be replayed onto another camera. LAN cameras carry a
`lan_password`. Cameras with a device verification code (cloud and bridge cameras, and LAN
cameras that have one) carry a `verification_code`.

**What it never holds:** vendor cloud tokens, refresh tokens or session cookies; vendor account
passwords; the appKey and appSecret of a vendor developer account; the MCP token; CAPTCHA answers;
the Peeper session; device keys, the keyring and the recovery code; anything for a camera the user
did not choose. *Amended by ADR-0083:* in account scope only, the vendor sign-in fields (EZVIZ
account, password and region; Imou appId and appSecret) sync as `bridge-login` records; vendor
tokens, codes and CAPTCHA answers still never do, and a shared scope never holds them.
The mapper is an exact allow-list. It never takes a reference string from a
payload. It builds the reference itself from the camera's own id, and accepts only these shapes:

- `lan/<uuid>` (`CredentialRef::lan`), the password of a LAN camera;
- `device-key/<device id with ':' replaced by '/'>` (`device_key_ref` in
  `src/camdeck-bridge/src/host/provider.rs`), the verification code of that device.
- *Amended by ADR-0083:* `bridge-login/<bridge>/<account>/<field>`, the allow-listed sign-in
  fields of a vendor account, account scope only.

Every other prefix is refused, including `bridge/…` (vendor tokens and account passwords),
`camdeck-sync/<profile>/sync/…` (device key and keyring), `camdeck-sync/auth/session` and
`mcp/http-token`. A test feeds one reference of every known shape and expects exactly these two to
pass (three after ADR-0083).

**Where plaintext lives.** On disk it lives only in the OS credential store (Windows Credential
Manager with DPAPI, ADR-0007). A secret pulled from a share is stored under its own target,
`share/<group_id>/<record_id>/<kind>`, so it never overwrites the member's own `lan/…` or
`device-key/…` entry. When a linked camera connects, the member's own stored secret wins; the
share copy is used only when the member has none. A secret whose source is a share is never pushed
again, and linking a camera never uploads the member's own credential. A pulled secret is opened in
memory into a `SecretString` (zeroized on drop) and written straight to the `SecretStore`. Nothing
writes it to `config.toml`, the sync state file, logs, crash reports, MCP replies or the UI (the
edit field shows dots, as today). `Debug` on every type that holds one prints `<redacted>`. The
plaintext never leaves the device except sealed inside an envelope.

**Turning it off.** Switching **Sync camera passwords** off writes a sealed, signed tombstone
(the ADR-0063 `peeper-tombstone/v1` form) over every account-scope `secret` record this user wrote
and every shared-scope one they shared. Members' clients delete the `share/…` copies from their
credential store on the next pull. A member who did not run Peeper since then, or who altered their
client, keeps what they already had. The UI says so, and suggests changing the camera password.

### 4. Conflict rules

- **Per-field merge.** Shared records carry a clock per field (an ADR-0063 HLC). Merging takes,
  field by field, the value with the larger clock. The record-level HLC still drives transport and
  the server-side last-writer-wins check. When the server skips a write because a newer row is
  there, the client pulls, merges and pushes again (at most three times per round, then backs off).
  Two people renaming different presets of one camera at the same moment therefore both win. Two
  people renaming the same preset get the later rename.
- **Deletes.** Deleting a preset, a schedule entry or a detection area writes a field tombstone with
  a clock, and the later of the edit and the delete wins. A field tombstone is kept 90 days, then
  dropped. Deleting a whole record writes a sealed, signed record tombstone; the server refuses a
  deleted row without an envelope.
- **Unshare is not a delete race.** Only the sharer or an admin may unshare a camera. Unsharing is
  a signed `unshare` log entry plus sealed tombstones, and readers check both. A member who wants a
  shared camera gone from their own screen hides it locally (a per-user setting).
- **Schedule clashes.** Two schedule entries for one camera in the same minute: the entry with the
  larger clock runs, and the schedule list shows both with a clash badge. Only one PC runs a
  camera's preset schedule: the **runner**, which is the sharer's PC. This prevents two homes from
  moving the same PTZ camera at once.
- **Safety-relevant edits** (alert mode, quiet hours, detection areas, schedules) by someone else
  show "Changed by Mai" on the camera and in the sharer's notification list, with **Undo** for the
  last 20 changes per record. Undo stamps the restored value with a clock one tick past the
  largest clock it has seen for that field, so it always wins. The sharer can lock a camera, which
  makes these records sharer-only (§2).
- **Clock abuse.** Shared records accept an `hlc` at most **10 minutes** ahead of the server clock,
  on the server and on every client. Account records keep the ADR-0063 24-hour window.

### 5. What is never shared

Per-user data stays in each person's own account records, or on the device only:

- UI preferences: theme, language, Reduce motion, shortcuts, window positions, the personal grid
  layout and pages (the shared group layout is a separate, extra page set).
- Story data, learned site-map aggregates (`learned.json`) and the alarm and event history. Only
  the drawn site map is shared.
- Notification on and off per camera and per device, the global do-not-disturb, and the sound.
- Decoder, GPU, Eco mode and live-quality choices; recording and snapshot folders and their files;
  local paths.
- MCP settings and tokens; bridge and vendor account details; the Peeper session.
  *Amended by ADR-0083:* vendor sign-in fields sync to the user's own devices, never to a family
  member.
- Which shared cameras a member has hidden.
- A camera's address and credentials, except to the members its sharer picked.

### 6. Revocation

- **Remove a member** (admin) or **leave** (member): see §1 and §2. The revoke call turns the
  membership into a `removed` tombstone and deletes the subject's key wraps, so row-level security
  stops their reads of records, keys and the log tail at once.
- **The removed person's client** acts only on proof. It deletes the credentials it received
  through the group, and turns the group's names, presets, areas and schedules into a personal
  copy, only after it has read a **signed** `remove` entry about itself, or written its own
  `leave`. A removed member can still call `my_removal(group_id)`, which returns the log from the
  client's pinned head up to and including the signed entry that removed it, and nothing after.
  The client verifies that chain, then wipes the credentials and converts the rest. A bare 403, an
  empty read or a missing group does not count: the client then pauses that group's sync, keeps
  its data and shows "Can't reach this family". This keeps a broken or hostile server from wiping a
  member's cameras.
- **Credentials cannot be taken back.** A password someone has seen stays known. When credentials
  were shared with the removed person, the sharer gets a card: "Mai had the password for *Gate*.
  Change it on the camera, then update it in Peeper." Peeper only reminds; it does not change
  camera passwords for the user.
- **Vendor revokes a share.** A member's tile shows "No access from EZVIZ. Ask the owner to share it
  again in the EZVIZ app." The shared record stays, and nothing is deleted automatically. The sharer
  sees which members lost vendor access.
- **Account deletion.** Deleting a Peeper account first leaves every group with signed `leave`
  entries from the client (the last admin of a group with other members promotes the longest
  standing member first; a last admin alone deletes the family). The server then deletes the
  identity row. Invite columns that point at the account are set to null, so the server never
  blocks an erasure request. If the account is deleted without a client (for example by support),
  the membership rows go with it; the log still lists the person, and an admin removes them with a
  normal signed `remove`.

### 7. Offline behaviour

Edits to shared settings go into the same local outbox as account records, each with its own clock,
and are pushed and merged when the client is online again. While a group has a pending rotation,
clients hold that group's outbox and push it under the new epoch once they hold its wrap. A client
that was offline while it was removed gets 403 on push. It pauses that group's sync, keeps the
outbox, reads `my_removal`, and then drops the outbox and follows §6. A client that misses a key
rotation gets the new wrap on its next pull; old rows were re-sealed, so it cannot read anything
newer with the old key. Credentials received earlier keep working offline, because they are
ordinary local credentials.

### 8. Migration of existing single-user sync data

- Account records (ADR-0063 kinds) do not change. Bundle format v2 adds the identity keys and the
  pinned log heads, and the v1 to v2 upgrade bumps the account epoch. A client that reads a v1
  bundle makes the identity at its next commit. Sync is not connected in any release, so only test
  accounts carry v1 bundles.
- Sharing a camera copies its shareable fields (name, group, preset names and schedules, detection
  areas, alert mode and quiet hours) into new group records. The local camera then points at the
  shared record, and those fields stop syncing through the account `camera_prefs` record, so they
  have one source. Unsharing copies the current shared values back into the account record.
- Mobile has no account or key step yet, so family share is desktop-only in v1. Mobile follows when
  ADR-0051 reaches mobile.

### 9. Threat model (summary; the spec has the full table)

| Threat | What the design does | What remains |
|---|---|---|
| **Malicious or compromised member** | Signed writes bound to a log position, per-kind caps and rate limits. Only the sharer can change a camera's address, recipients or credentials, or lock it. Names are untrusted text (control and bidi characters stripped, length capped, MCP treats them as data). "Changed by" notices and Undo. Removal revokes at once, whatever the group's size, then re-keys. | A member can read every shared setting and any password shared with them, and can change unlocked alerts and schedules (for example turn alerts off at night). Notices, Undo, locking and removal limit this. |
| **Compromised server** | Sees only ciphertext, sizes and timing. Cannot add a member (no admin signature), swap keys (pinned from the invite or a signed log), learn a joiner's keys or name (encrypted post), forge records or ownership (signatures and the `share` entry), or plant a clock more than 10 minutes ahead. Clients refuse an older log head, and new devices check the reseal attestation. | It can withhold records and wraps (denial of service), roll a new device back to older valid rows written since the last rotation, and learn the metadata below. |
| **Metadata the server sees** | Contents, names, addresses and keys are encrypted. | Who is in which family (the social graph); which cameras have a CK scope, and so a shared address or password (rows of kind `camera_address` or `secret`); each camera's recipient set (from the wraps); row sizes, counts and timing. |
| **Lost or stolen device** | ADR-0051 removal plus session revoke, identity rotation, a server identity epoch and a re-seal of account-scope secrets. A confirmed key change rotates `GK` and marks the person's `CK` scopes stale. Signatures from the old key are refused for any log position after the change. | Until the key change is confirmed and the rotation runs, the thief can read with the keys on the device. The ADR-0051 fork with server collusion stays. Credentials already on the device are exposed within the limits of DPAPI. |
| **Compromised admin** | Cannot remove or demote other admins, cannot add itself to a camera's recipients (it can only take people off, through a signed `camera_drop` the sharer's client honours) or read credentials or addresses of cameras it was not picked for, cannot edit a camera's address, and every removal is a signed, visible log entry. | It can remove members, invite someone, unshare cameras and read all GK-sealed shared settings. Other admins see it in the log and can leave and re-form the family. |
| **Invite link seen by someone else** | Single use, 48 hours, an encrypted joiner post, a commit-then-reveal 80-bit join code, and the admin sees the joiner's name and fingerprint before approving. | An admin who approves without comparing the code can let the wrong person in. |
| **Server-triggered wipe** | A client deletes or converts shared data only after a signed `remove` (readable through `my_removal`) or its own `leave`. A 403 or an empty read only pauses sync. | The server can still hide the group (denial of service). |
| **Camera address redirect** (credential phishing) | The address is sharer-only and sealed under `CK`. Clients pin the address per device and camera and always ask, showing the host, on first use and on any change. | A compromised sharer can still point a camera elsewhere; the user's confirmation is the check. |
| **Group filled to block removal** | Revoke is a small call with no size dependency; the re-seal is chunked, resumable and covers only group-scope rows, so live CK rows never stall it; per-kind and byte caps bound the group, and a member who is not an admin may own at most a third of each row cap and author at most a third of the bytes. | A member can fill their third until removed; three colluding members can fill the group. |
| **Log or invite spam** | Rate limits per member, a cap of 5 pending joiners, per-kind caps per group. | Spam continues until the member is removed. |
| **Vendor revokes the share** | Shown on the tile. Nothing is auto-deleted. A Peeper share never grants stream access. | The member keeps the camera's name and settings until someone unshares it. |

## Consequences

- One new dependency (ed25519-dalek, BSD-3-Clause) and a second crypto protocol on top of ADR-0051.
  Key wraps reuse ADR-0051 wrap v2 unchanged, so no new key schedule is added. This needs an
  external security review before it ships (owner gate).
- New server tables and functions (spec §6, as a draft only). No schema change is applied by this
  ADR.
- The server can see who is in a family with whom, and which cameras carry shared credentials. The
  privacy notice must say so.
- Each group is bounded by construction (16 people, 30 cameras, per-kind caps, 4 MiB of live
  data, a per-member third of each cap for non-admins, spec §7), so re-sealing on every rotation
  stays cheap. If groups ever grow large, this needs revisiting.
- ADR-0051 gains prerequisites: removing a device must also revoke its Peeper session, bump the
  identity epoch and re-seal account-scope secrets; the bundle v1 to v2 upgrade bumps the account
  epoch.
- A removal or leave cuts the person's access at once, but the group is read-only for everyone
  until an admin's Peeper runs and publishes the new key. Credentials wait for the sharer's Peeper.
- Settings gain a **Family** page and a per-camera **Share** dialog. The **Sync camera passwords**
  switch is off by default and comes with a warning that also says a removed device's copies are
  re-sealed.

## Alternatives considered

- **Share by giving family members your account.** Rejected: everyone would see everything,
  including vendor accounts, and nobody could be removed.
- **MLS (RFC 9420) for group keys.** Better scaling and post-compromise security, but no audited
  Rust implementation with a fitting licence is ready for us today, and a family of up to 16 does
  not need tree-based key agreement. This could be revisited.
- **Sealed box per recipient for each record** (no group key). Simpler key handling, but every
  record would be written N times, which multiplies storage, quota and egress by the group size.
- **Trust the server's key directory.** Rejected: a compromised server could add itself to every
  family. Keys are pinned through invites and signed logs instead.
- **Per-record last-writer-wins** instead of per-field clocks. Simpler, but two people editing
  different presets of one camera would lose one edit. Kept per-field, with field clocks only
  inside the encrypted payload.
- **Keep 16 old group keys** like the account keyring. Not needed: every rotation re-seals.
- **Use vendor sharing as Peeper sharing.** Rejected: the bridges have no share flag, vendors differ,
  and auto-sharing on a serial match would leak settings to whoever the vendor lists.
- **A new HKDF label for share wraps.** The first draft derived the wrap key with a share-specific
  info string. Rejected after review: it would be a second key schedule to implement and test.
  Putting the binding in the AEAD context of the unchanged wrap v2 gives the same separation.
- **Remove and re-key in one all-or-nothing call** (the first draft). Rejected (review P0-1): a
  member could make the call too big, or keep it failing with newer rows, and so block their own
  removal.
- **A 6-digit join code from the joiner's keys alone.** Rejected (review P1-2): a server that knows
  the link can grind keys offline until the code matches.
- **Require two admins before credential sharing** (review P2-2, second option). Rejected: many
  households have one admin. The sole-admin key-change path in §2 solves the same problem.
- **A per-writer signed manifest of `(record_id, hlc)`** (review P2-12, second option). Rejected:
  every write would also have to update a shared manifest, which adds a write and a conflict point
  per edit. The reseal attestation covers rollback across rotations; rollback of rows written
  since the last rotation stays a stated residual.
- **Hide the `secret` kind from the server** (review P2-6). Rejected for v1: the server needs the
  kind and scope to enforce sharer-only writes and to hide rows from non-recipients. The metadata
  is documented in §9 instead.
- **Two-admin approval for removals.** Rejected by the owner (decision 12): too slow for a
  household.

## Owner decisions (2026-12-09)

The owner accepted the suggested default for all 13 questions of the first draft:

1. A joiner waits until an admin taps **Approve**.
2. Nobody can find another user by e-mail; invites are by link, QR or code only.
3. Members see only the display name each person picks, never e-mails.
4. Every member can change alerts, quiet hours and detection areas on a camera someone else shared;
   the sharer is told, can undo, and can lock the camera.
5. Only the sharer's PC runs a camera's preset schedules.
6. A removed member keeps a personal copy of the names and presets; passwords are deleted.
7. Only the drawn site map is shared, not the learned part.
8. 16 people per family and 8 families per person are enough.
9. After a removal, Peeper reminds the sharer to change the camera password; it does not change it.
10. Any member can share their own cameras into the family.
11. The family's grid layout is an extra set of pages, not a replacement for one's own grid.
12. As designed: one admin can remove members but not other admins; no two-admin removal.
13. Every new member compares a join code with the admin before joining. Per review P1-2 the code
    is now 16 characters (commit, then reveal) instead of 6 digits.
