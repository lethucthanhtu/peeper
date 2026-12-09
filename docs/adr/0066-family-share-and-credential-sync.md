# ADR-0066: Family share and opt-in credential sync

- Status: Proposed (amends ADR-0051 and ADR-0063)
- Date: 2026-12-09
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

## Decision

### 1. Share groups and membership

A **share group** ("family") is a set of Peeper accounts. Each account can be in at most 8 groups,
and a group has at most 16 members.

- **Roles.** The creator is an **admin**. Admins invite, approve, remove and promote members and
  rotate the group key. A **member** edits the shared settings, shares their own cameras into the
  group and can leave. The person who shared a camera (its **sharer**) is the only one, besides an
  admin, who can unshare it or pick who gets its credentials.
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
  account). Their client opens the blob, pins the admin's identity keys and the log head from it,
  and posts its identity public keys. The post carries an HMAC keyed from `s` over `group_id ‖
  user_id ‖ IK_dh ‖ IK_sig ‖ display name`, and the joiner signs the same bytes with `IK_sig`.
  The admin's client checks both before it offers **Approve**. A server in the middle does not
  know `s`, so it cannot swap either side's keys.
- **Both sides confirm a short code.** Anyone who saw the invite link (a forwarded chat, a
  screenshot) could race the intended person. So both screens show a 6-digit **join code**
  derived from the joiner's keys and the group id, and the approval dialog shows the joiner's
  name and key fingerprint. The admin approves only when the joiner reads out the same code (in
  person or on a call).
- **Approval.** By default an admin taps **Approve** after the checks pass (owner question 1).
  Approval is the moment the joiner's keys are signed into the membership log and the group key is
  wrapped for them. That step needs an admin's device to be online, so even "auto-approve" happens
  only when an admin's Peeper is running.
- **No direct add in v1.** Every member joins through an invite, even one the admin already shares
  another group with, so nobody is placed in a group without their own consent. v1 has no search
  by e-mail (owner question 2), because that would let anyone with an account test which e-mails
  use Peeper.
- **Leaving.** A member who leaves appends a signed `leave` entry and stops syncing the group at
  once. The group key is rotated by the next admin client that comes online (§2), never by the
  leaver, because the leaver must not choose the next key.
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
  `peeper.identities` together with a self-signature.
- **Pinning.** Nobody trusts the server's copy of another user's key. A client learns a member's
  keys only from the invite exchange or from a membership log entry signed by an admin it already
  trusts. Each member page shows a **safety code** of 100 bits (20 base32 characters in groups of
  four) over both users' identity keys. People who want to can compare it in person.
- **Group key.** Each group has one current symmetric key `GK` (256 bits, `u32` key id, an epoch).
  Old keys are not kept, because every rotation re-seals all live records (below). The admin who
  changes membership wraps `GK` for each member's `IK_dh`. The wrap uses the ADR-0051 wrap v2 key
  schedule (sender-authenticated X25519 plus HKDF-SHA256) under a new label. Its info string is
  `"peeper-share-wrap/v1" ‖ group_id ‖ scope ‖ key_id ‖ epoch ‖ sender_user_id ‖
  recipient_user_id`, every field length-prefixed, so a wrap cannot be replayed into another group,
  camera, epoch or recipient. A client accepts a `GK` wrap only from an admin, and a `CK` wrap only
  from that camera's sharer or an admin.
- **Credential key per camera.** Each camera whose credentials are shared has its own key `CK`,
  wrapped only for the members picked for that camera (including the sharer's own identity). The
  group key never opens credentials, so a member who was not picked gets nothing even if they hold
  `GK`. A group shares at most 30 cameras.
- **Shared record envelope.** Shared records reuse envelope v1 (`"PSE" | 1 | key id | nonce |
  ciphertext and tag`, XChaCha20-Poly1305) under `GK`, or under `CK` for credentials. The
  associated data is `"peeper-share/v1"` followed by `group_id`, `scope`, `kind`, `record_id`,
  `hlc`, `owner_user_id`, `writer_user_id` and `key_epoch`, each length-prefixed.
- **Two signatures per record.** The writer signs the record's stable content with `IK_sig`:
  `kind`, `record_id`, `hlc`, `owner_user_id`, `writer_user_id` and the SHA-256 of the plaintext.
  That signature lives inside the ciphertext, so it survives re-sealing under a new key. When an
  admin re-seals records during a rotation, the admin also signs a **reseal attestation** (group,
  new epoch, and the list of record ids and hashes). Readers check both: the writer signature
  against a key that belonged to a member when the record was written, and the attestation
  against an admin key. Signatures use Ed25519 strict verification. This is what lets the sharer
  and the admins hold their extra rights: a member cannot forge an unshare.
- **Who may write what.** The server sets `owner_user_id` to the caller when a record is first
  written. After that only the owner or an admin may overwrite it, and `kind` and `scope` never
  change. A shared camera's connection fields (host, port, the vendor link), its `secret` records
  and its runner choice are owner-or-admin only; other members edit names, presets, schedules,
  areas, alerts, the layout and the site map. If a camera's host changes, every client asks its
  user again before it sends that camera's password to the new address.
- **Rotation on removal.** Removing a member, or a member leaving, writes a log entry. Then an admin
  (never the person leaving) rotates `GK` to a new key and epoch and re-wraps it for the remaining
  members in one compare-and-swap call. The server drops the removed person's wraps in the same
  call. The rotating admin re-seals every live record it can open under the new key and deletes
  the old rows, so the server keeps no old ciphertext. Shared data is small (see the spec), so
  this is cheap. This differs from account sync, where rotation does not re-encrypt.
- **Credential keys after a removal.** An admin may not hold a camera's `CK` (credentials go only
  to picked members). So the rotation marks every `CK` the removed person held as **stale**.
  Clients hide stale `secret` records. The sharer's client, at its next sync, makes a new `CK`,
  wraps it for the remaining picked members and re-publishes the secret under it. The sharer
  also gets the "change the camera password" card (§6).
- **Device loss.** Removing one of your own devices (ADR-0051) already rotates the account keyring
  and `A`. It now also rotates your identity keys and bumps a server-side identity epoch, and the
  removal also revokes the removed device's Peeper session (a prerequisite this ADR adds to
  ADR-0051). Your client publishes the new keys in a **key-change entry** signed by the old
  `IK_sig` and the new one. Other members' clients do not trust the new keys automatically. They
  show "Mai's key changed. Compare the safety code with Mai before Peeper shares with this key."
  Until someone confirms the code, nobody wraps `GK` or any `CK` for the new key, and Mai's writes
  under it are shown as unverified. When an admin confirms, the admin's client signs the new keys
  into the log and wraps the current keys for them.

### 3. The `secret` record kind (opt-in)

ADR-0063 has six kinds and on purpose has no `secret`. This ADR adds `secret` in two scopes, both
off until the user turns on **Sync camera passwords** (Settings > Account, off by default):

- **Account scope.** Sealed under the account keyring, so only the user's own devices read it.
- **Shared scope.** Sealed under the camera's `CK`, so only the members picked for that camera read
  it.

**What it holds.** `{schema: 1, camera: <shared or account camera record id>, kind: lan_password
| verification_code, value}`. `value` is at most 2048 bytes, so it fits the 2560-byte limit of the
Windows credential store. The camera record id and `kind` are bound into the associated data, so a
password cannot be replayed onto another camera.

**What it never holds:** vendor cloud tokens, refresh tokens or session cookies; vendor account
passwords; the appKey and appSecret of a vendor developer account; the MCP token; CAPTCHA answers;
the Peeper refresh token; device keys and the recovery code; anything for a camera the user did not
choose. The mapper is an allow-list: a credential reference that is not `lan/<uuid>` or a device
verification code is dropped before sealing, and a test proves it.

**Where plaintext lives.** On disk it lives only in the OS credential store (Windows Credential
Manager with DPAPI, ADR-0007), under the same targets as today. A pulled secret is opened in memory
into a `SecretString` (zeroized on drop) and written straight to the `SecretStore`. Nothing writes
it to `config.toml`, the sync state file, logs, crash reports, MCP replies or the UI (the edit field
shows dots, as today). `Debug` on every type that holds one prints `<redacted>`. The plaintext
never leaves the device except sealed inside an envelope.

**Turning it off.** Switching **Sync camera passwords** off writes a sealed, signed tombstone
(the ADR-0063 `peeper-tombstone/v1` form) over every account-scope
`secret` record this user wrote and every shared-scope one they shared. Members' clients delete the
copies from their credential store on the next pull. A member who did not run Peeper since then, or
who altered their client, keeps what they already had. The UI says so, and suggests changing the
camera password.

### 4. Conflict rules

- **Per-field merge.** Shared records carry a clock per field (an ADR-0063 HLC). Merging takes,
  field by field, the value with the larger clock. The record-level HLC still drives transport and
  the server-side last-writer-wins check. When the server skips a write because a newer row is
  there, the client pulls, merges and pushes again (at most three times per round, then backs off).
  Two people renaming different presets of one camera at the same moment therefore both win. Two
  people renaming the same preset get the later rename.
- **Deletes.** Deleting a preset, a schedule entry or a detection area writes a field tombstone with
  a clock, and the later of the edit and the delete wins. A tombstone is kept 90 days, then dropped.
- **Unshare is not a delete race.** Only the sharer or an admin may unshare a camera or tombstone
  its shared record. The server checks the caller against the row's `owner_user_id`, and clients
  check the signature. A member who wants a shared camera gone from their own screen hides it
  locally (a per-user setting).
- **Schedule clashes.** Two schedule entries for one camera in the same minute: the entry with the
  larger clock runs, and the schedule list shows both with a clash badge. Only one PC runs a
  camera's preset schedule: the **runner**, which is the sharer's PC by default (owner question 5).
  This prevents two homes from moving the same PTZ camera at once.
- **Safety-relevant edits** (alert mode, quiet hours, detection areas, schedules) by someone else
  show "Changed by Mai" on the camera and in the sharer's notification list, with **Undo** for the
  last 20 changes per record (owner question 4 asks whether to lock these to the sharer).
- **Clock abuse.** The ADR-0063 rule stays: a clock more than 24 hours ahead of the server is
  refused, on the server and on every client.

### 5. What is never shared

Per-user data stays in each person's own account records, or on the device only:

- UI preferences: theme, language, Reduce motion, shortcuts, window positions, the personal grid
  layout and pages (a shared group layout is a separate page set, owner question 11).
- Story data, learned site-map aggregates (`learned.json`) and the alarm and event history.
- Notification on and off per camera and per device, the global do-not-disturb, and the sound.
- Decoder, GPU, Eco mode and live-quality choices; recording and snapshot folders and their files;
  local paths.
- MCP settings and tokens; bridge and vendor account details; the Peeper session.
- Which shared cameras a member has hidden.

### 6. Revocation

- **Remove a member** (admin) or **leave** (member): see §1 and §2. The server deletes their
  membership row and key wraps in the same call that records the removal, so row-level security
  stops their reads at once.
- **The removed person's client** acts only on proof. It deletes the credentials it received
  through the group, and turns the group's names, presets, areas and schedules into a personal
  copy (or removes them, owner question 6), only after it has read a **signed** `remove` entry
  about itself from the membership log, or written its own `leave`. A bare 403, an empty read or
  a missing group does not count: the client then pauses that group's sync, keeps its data and
  shows "Can't reach this family". This keeps a broken or hostile server from wiping a member's
  cameras.
- **Credentials cannot be taken back.** A password someone has seen stays known. When credentials
  were shared with the removed person, the sharer gets a card: "Mai had the password for *Gate*.
  Change it on the camera, then update it in Peeper." Peeper does not change camera passwords for
  the user (owner question 9).
- **Vendor revokes a share.** A member's tile shows "No access from EZVIZ. Ask the owner to share it
  again in the EZVIZ app." The shared record stays, and nothing is deleted automatically. The sharer
  sees which members lost vendor access.

### 7. Offline behaviour

Edits to shared settings go into the same local outbox as account records, each with its own clock,
and are pushed and merged when the client is online again. A client that was offline while it was
removed gets 403 on push. It pauses that group's sync and keeps the outbox until it can read the
signed log entry; then it drops the outbox and follows §6. A client that misses a key rotation gets
the new wrap on its next pull. Old rows were re-sealed, so it cannot read anything newer with the
old key. Credentials received earlier keep working offline, because they are
ordinary local credentials.

### 8. Migration of existing single-user sync data

- Account records (ADR-0063 kinds) do not change. Bundle format v2 adds the identity keys. A client
  that reads a v1 bundle makes the identity at its next commit. Sync is not connected in any
  release, so only test accounts carry v1 bundles.
- Sharing a camera copies its shareable fields (name, group, preset names and schedules, detection
  areas, alert mode and quiet hours) into new group records. The local camera then points at the
  shared record, and those fields stop syncing through the account `camera_prefs` record, so they
  have one source. Unsharing copies the current shared values back into the account record.
- Mobile has no account or key step yet, so family share is desktop-only in v1. Mobile follows when
  ADR-0051 reaches mobile.

### 9. Threat model (summary; the spec has the full table)

| Threat | What the design does | What remains |
|---|---|---|
| **Malicious or compromised member** | Signed writes, rate limits and quotas per member. Only the sharer or an admin can unshare or change credential recipients. Names are treated as untrusted text (control and bidi characters stripped, length capped, MCP treats them as data). "Changed by" notices and Undo. Removal rotates keys and re-seals. | A member can read every shared setting and any password shared with them, and can change shared alerts and schedules (for example turn alerts off at night). Only notices, Undo and removal limit this. |
| **Compromised server** | Sees only ciphertext, sizes, timing and who shares with whom. Cannot add a member (no admin signature), swap keys (pinned from the invite or a signed log), forge records (signatures), or plant a far-future clock. Clients refuse an older membership log head. | It can withhold or roll back records and wraps, drop members' access (denial of service), and learn the social graph. |
| **Lost or stolen device** | ADR-0051 removal plus session revoke, identity rotation and a server identity epoch. A key change is not trusted until someone confirms the new safety code, so no group or credential key is wrapped for it before then. | The same fork residual risk as ADR-0051: a stolen device colluding with the server can sign a competing key change; a person who confirms the code without comparing it lets it in. Credentials already on the stolen device are exposed to the thief within the limits of DPAPI. |
| **Compromised admin** | Cannot remove or demote other admins, cannot read credentials of cameras it was not picked for, and every removal is a signed, visible log entry. | It can remove members, invite someone, and read all non-credential shared settings. Other admins see it in the log and can leave and re-form the family. |
| **Invite link seen by someone else** | Single use, 48 hours, both sides compare a 6-digit join code, and the admin sees the joiner's name and fingerprint before approving. | An admin who approves without comparing the code can let the wrong person in. |
| **Server-triggered wipe** | A client deletes or converts shared data only after a signed `remove` or `leave` entry. A 403 or an empty read only pauses sync. | The server can still hide the group (denial of service). |
| **Camera address redirect** (credential phishing) | Host, port and vendor link are owner-or-admin only, and a client asks again before sending a password to a changed host. | A compromised sharer or admin can still point a camera elsewhere; the user's confirmation is the check. |
| **Log or invite spam** | Rate limits per member, a cap of 5 pending joiners, quotas per group. | A member can still fill the group's quota until removed. |
| **Vendor revokes the share** | Shown on the tile. Nothing is auto-deleted. A Peeper share never grants stream access. | The member keeps the camera's name and settings until someone unshares it. |

## Consequences

- One new dependency (ed25519-dalek, BSD-3-Clause) and a second crypto protocol on top of ADR-0051.
  This needs an external security review before it ships (owner gate).
- New server tables and functions (spec §6, as a draft only). No schema change is applied by this
  ADR.
- The server can see who is in a family with whom. The privacy notice must say so.
- Each group stays small (16 people, 30 cameras, spec §7), so re-sealing on every rotation is
  cheap. If groups ever grow large, this needs revisiting.
- ADR-0051 gains a prerequisite: removing a device must also revoke its Peeper session and bump
  the identity epoch.
- Shared data stays readable while an admin is offline, but a removal takes effect for the keys
  only when an admin's Peeper next runs. Credentials wait for the sharer's Peeper.
- Settings gain a **Family** page and a per-camera **Share** dialog. The **Sync camera passwords**
  switch is off by default and comes with a warning.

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

## Open questions for the owner (plain words)

1. When someone opens your family invite, should they join straight away, or should you tap
   **Approve** first? (Suggested: tap Approve.)
2. Should people be able to find you in Peeper by your e-mail? (Suggested: no. Invites are by link,
   QR or code only.)
3. Should family members see each other's e-mail, or only the name each person picks? (Suggested:
   only the name.)
4. Can every family member change alerts, quiet hours and detection areas on a camera someone else
   shared, or only the person who shared it? (Suggested: everyone can, the owner is told and can
   undo, and the owner can lock a camera.)
5. Which PC moves a camera to its scheduled presets: only the PC of the person who shared it?
   (Suggested: yes.)
6. When someone is removed from the family, should they keep their own copy of the names and
   presets? Passwords are deleted either way. (Suggested: keep a copy.)
7. Should the learned part of the site map (where people usually walk) be shared, or only the map
   you drew? (Suggested: only the drawn map.)
8. Are 16 people per family and 8 families per person enough?
9. After you remove someone who had a camera password, should Peeper just remind you to change the
   password on the camera? (Suggested: remind only. Changing it for you needs camera write access.)
10. Can any member share their own cameras into the family, or only admins? (Suggested: any member.)
11. Should the family's grid layout replace your own grid, or be an extra set of pages you can
    switch to? (Suggested: an extra set of pages.)
12. If one admin's account is taken over, it can remove members but not other admins. Is that the
    right balance, or should removing anyone need two admins? (Suggested: as designed; two-admin
    approval is too slow for a household.)
13. Is it fine that every new member has to compare a 6-digit code with the admin before they
    join? (Suggested: yes. It is the one step that stops a forwarded invite link.)
