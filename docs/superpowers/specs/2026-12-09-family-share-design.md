# Family share and credential sync: design

- ADR: [ADR-0066](../../adr/0066-family-share-and-credential-sync.md) (Proposed)
- Builds on: [ADR-0051](../../adr/0051-account-and-e2e-sync.md),
  [ADR-0063](../../adr/0063-record-sync.md), [record sync design](2026-12-09-record-sync.md),
  [ADR-0007](../../adr/0007-secret-storage-keyring.md)
- Plan: [family share plan](../plans/2026-12-09-family-share.md)
- Status: design only, revised after security review 1. The SQL in §6 is a draft for review. It is
  not a migration and is not applied anywhere.

## 1. Scope

In v1, on desktop:

- Families (share groups) with invite, approve, remove, leave and promote.
- Sharing a camera into a family. For each camera that shares its name and group, its preset names
  and schedules, its detection areas, alert mode and quiet hours. Each family also shares one grid
  layout (as an extra set of pages) and one drawn site map.
- The **Sync camera passwords** switch (off by default). It syncs LAN passwords and device
  verification codes to your own devices and, camera by camera, to chosen family members.

Not in v1: mobile, finding people by e-mail, sharing recordings or snapshots or alarm history, or
sharing vendor accounts.

## 2. UX

### 2.1 Where it lives

- **Settings > Account** (the ADR-0061 sign-in and sync page) gains:
  - **Sync camera passwords**, a switch that is off by default. Turning it on opens a confirm card:
    > Camera passwords and verification codes will be encrypted on this PC and copied to your other
    > PCs. Peeper's server cannot read them. Vendor account passwords and sign-ins are never copied.
    > If you remove a PC, its copies are re-encrypted so it cannot read new ones, but it keeps what
    > it already had. [Turn on] [Cancel]
  - The switch is greyed out until the account key step is done (the ADR-0051 key-step state).
- **Settings > Family**, a new page with the sidebar label "Family". It is hidden while sync is in
  local mode (`settings.cloud_off`), and in that case shows one line with a **Sign in** button.
- **Camera context menu and camera settings** gain **Share…**, which opens the Share dialog
  (§2.4).
- Settings search finds "family", "share", "invite", "member" and "camera passwords".

### 2.2 Family page

```
Family
  ┌ Home ───────────────────────────── [Invite] [⋯] ┐
  │  You (admin)           ● this PC                 │
  │  Mai (admin)           safety code ⓘ             │
  │  Bao (member)          Key changed ⚠ [Review]    │
  │  Pending: "Linh's PC"  [Compare code] [Deny]     │
  │  Shared cameras: Gate, Kitchen, Yard PTZ (3)     │
  └──────────────────────────────────────────────────┘
  [Create a family]   [Join with a code]
```

- Each member row shows the display name the member picked (§3.6) and their role. The menu has
  **Make admin**, **Remove** and **Show safety code**. E-mails are not shown.
- **Key changed** appears after a member's identity rotation (ADR-0066 §2). **Review** shows the
  new safety code and asks the user to compare it with that person, then **They match** or **Not
  now**. **They match** is offered to admins, and, when the person whose key changed is the only
  admin, to every member. Until someone confirms, nobody's client wraps a group or credential key
  for the new key, and that member's new writes show as "unverified" and are not merged into
  safety settings. Confirming starts a key change for the family (§4.5).
- **Make admin** exists; **Remove** is offered only on non-admin rows (an admin cannot remove or
  demote another admin, ADR-0066 §1).
- The group menu has **Rename**, **Leave** and, for the last admin, **Delete family**. The last
  admin cannot leave without promoting someone or deleting the family.
- While a key change is running (§4.5), the family shows "Updating the family key…" and edits wait
  in the outbox. When it needs an admin's PC, the line says so.

### 2.3 Invite and join

Admin side:

1. **Invite** opens a card with a QR code, a **Copy link** button and the 26-character code in
   groups (`7KQ4-M2XD-9PRT-HC3W-ZB6N-F`), with "Expires in 48 hours. Works once." and **Cancel
   invite**. The link is `peeper://join#<code>`. The secret sits only in the fragment.
2. When the joiner redeems it, a pending row appears. A notification fires if notifications are
   on. The admin's client opens the joiner's sealed post and verifies its MAC and signature
   (§4.3). If either fails, the row shows "This request does not match your invite" with only
   **Deny**.
3. **Compare code** shows the joiner's display name, key fingerprint and a 16-character **join
   code** in four groups (`K3QM-7XRD-2PTH-9CWZ`). "Ask Linh to read you the code on their screen.
   Approve only if it matches." The code appears once the joiner's client has revealed its nonce
   (§4.3); until then the row says "Waiting for Linh's PC".
4. **Approve** signs the log entry, wraps the group key and calls `approve_member`. A group has at
   most 5 pending rows; a pending row expires after 7 days.

Joiner side:

1. Opening the link (or **Join with a code**) needs a signed-in Peeper account with the key step
   done. Otherwise it walks through sign-in first and keeps the code in memory only.
2. The client shows "Join **Home**? Invited by **Mai**." and the admin's safety code, then
   **Join**.
3. Next it shows the 16-character join code once the admin's PC has answered: "Read this code to
   Mai. Mai approves when it matches. You can close this." Once approved, shared cameras appear in
   a "Family: Home" section of the camera list. Each shows a **Link** suggestion when a local
   camera seems to be the same (§3.7), or "Not on this PC" for cloud cameras the joiner's vendor
   account cannot see.

### 2.4 Share dialog (per camera)

```
Share "Gate"
  Family:  [Home ▾]
  Shared: name and group, presets and schedules, detection areas, alerts
  ☐ Share address and password with…   (password only when Sync camera passwords is on)
      ☐ Mai   ☐ Bao
  ☐ Lock alerts, areas and schedules (only I can change them)
  Schedules run on: [This PC ▾]
  [Share]   [Stop sharing]
```

- Only the camera's sharer sees the recipient boxes and the lock switch. An admin who is not the
  sharer sees the recipient list read-only, with **Take off** next to each name, and **Stop
  sharing**. **Take off** writes a signed `camera_drop` log entry (§4.4). The sharer's box for
  that person then shows "Taken off by Bao (admin)" and stays disabled until an admin picks
  **Allow again**, which writes `camera_undrop`.
- **Share address and password with…**: a LAN camera's address, and its password or
  verification code, go only to the people checked here. Every box is unchecked by default.
  Members who are not checked see the camera's name and settings and type the address
  themselves. The password part is visible only for LAN cameras with a saved password or cameras
  with a verification code, and only when **Sync camera passwords** is on. Checking a box with a
  password shows:
  > Mai will be able to see and use this camera's password, also after you remove her from the
  > family. Only share with people you trust. [Share password] [Cancel]
- Cloud cameras show: "Mai also needs access to this camera in the EZVIZ app. Peeper does not
  share the camera stream." There is never a vendor password field here.
- **Stop sharing** (sharer or admin only) asks: "Members keep a copy of the names and presets.
  Shared passwords are deleted from their PCs the next time Peeper syncs."
- On a member's PC, the first connection to a shared LAN camera, and any later change of its
  address, asks: "Connect to *Gate* at 192.0.2.10 with the password Mai shared?" [Connect]
  [Cancel].

### 2.5 Notices

- A "Changed by Mai: alerts off 22:00–06:00. [Undo]" chip appears on the camera tile and in the
  notification list when someone else changes alert mode, quiet hours, areas or schedules.
- After a removal where credentials were shared, the card from ADR-0066 §6 appears.
- When a removed or leaving member had shared cameras: "Bao's camera *Gate* is no longer shared.
  You keep its names and presets."
- When a vendor revokes a share, the tile shows the text from ADR-0066 §6.
- Every notice is plain text. Names inside them are untrusted (§3.6).

## 3. Data model

### 3.1 Record kinds

Shared kinds live in `peeper.shared_records` (§6). Account kinds stay in `peeper.records`. The
server sets `owner_user_id` on the first write of a record and never changes it. For per-camera
kinds the owner is the camera's sharer, named by the camera's `share` log entry (§4.4).

| Kind | Scope | Key | Record id | Who writes | Cap per group | Payload (inside the envelope) |
|---|---|---|---|---|---|---|
| `group_meta` | group | GK | `rid(group, "group_meta")` | admins | 1 | group name, `K_match` |
| `member_profile` | group | GK | `rid(group, user, "member_profile")` | that member | 16 | display name (≤ 40 chars), optional colour |
| `shared_camera` | group | GK | the camera record id (random, in the `share` entry) | sharer | 30 | type (`lan` or `cloud`), cloud `match` (§3.7), runner device label, `locked` |
| `camera_address` | camera | CK | `rid(group, camera, "camera_address")` | sharer | 30 | LAN address, port, stream path profile (§3.7) |
| `camera_recipients` | group | GK | `rid(group, camera, "camera_recipients")` | sharer | 30 | list of member user ids picked for the camera's CK |
| `shared_camera_names` | group | GK | `rid(group, camera, "names")` | members | 30 | name, group label |
| `shared_presets` | group | GK | `rid(group, camera, "presets")` | members (sharer if locked) | 30 | map preset id → {name, clock}, schedule entries {entry id, time, days, preset, enabled, clock} |
| `shared_detection` | group | GK | `rid(group, camera, "detection")` | members (sharer if locked) | 30 | per preset: area {kind, rows, cols, cells, clock}; alert mode {value, clock}; quiet hours {start, end, days, clock} |
| `shared_layout` | group | GK | `rid(group, "layout")` | members | 1 | grid size, pages of shared camera record ids, clocks per page |
| `shared_sitemap` | group | GK | `rid(group, "sitemap")` | members | 1 | the drawn `site.json` geometry with camera keys replaced by shared camera record ids |
| `secret` | camera | CK | `rid(group, camera, "secret", secret kind)` | sharer | 60 | `{schema: 1, camera, kind, value}` |
| `reseal` | group | none (signed) | `rid(group, "reseal")` | admins | 1 | the latest reseal attestation (§4.2) |
| `secret` (account) | account | account keyring | as ADR-0063 | the user | — | same payload, `camera` = account `camera` record id |

`rid(...)` is a deterministic record id: the first 16 bytes of `SHA-256(lp("peeper-share-rid/v1")
lp(field) …)`, with the UUID version set to 8 (high nibble of byte 6 = `0x8`) and the variant
bits set (top two bits of byte 8 = `10`). The fields are encoded as in §4.2: `group`, `camera` and
`user` as 16 raw UUID bytes, `kind` and the secret kind as UTF-8. One known-answer vector is shared
by the Rust tests (`share/rid.rs`) and pgTAP (`rid_known_answer`):

| Input | `rid` |
|---|---|
| `rid(00000000-0000-4000-8000-000000000001, "layout")` | `c24ff52c-9abc-80d3-9a41-ffb76c2a7240` |
| `rid(00000000-0000-4000-8000-000000000001, 00000000-0000-4000-8000-000000000002, "secret", "lan_password")` | `c6820edc-ac5c-8a4e-97e8-08139b3f6748` |

The SHA-256 input of the first row is the hex string
`000000137065657065722d73686172652d7269642f763100000010000000000000400080000000000000010000000`
`66c61796f7574` (one string, split here for width). Each per-camera kind
therefore has exactly one row per camera, and a member cannot plant a second `camera_address` or
`secret` for someone else's camera. The server recomputes `rid` from the plain `camera_id` column
(§6) and refuses a mismatch. For `secret`, the server accepts either of the two secret kinds.

The rows of a group are also capped at 1000 in total (live rows and record tombstones) and 4 MiB
of envelopes (§7).

**Per-member sub-quota.** Rows are also counted per member. The row quota counts rows by
`owner_user_id`, which the server sets on insert and never changes, so editing rows that others
created (renaming 15 cameras, moving their presets) never counts against the editor. The byte
quota counts envelope bytes by the current `author_user_id`, since the last writer chose that
size. A member who is not an admin may own at most a third (rounded up) of each per-kind cap and
of the 1000 rows, and author at most a third of the 4 MiB, tombstones included. Admins are
exempt, so one member cannot fill the group and lock out the others, and the admin can always
re-seal and tombstone.

**Tombstone retention.** A record tombstone is kept for **90 days** after the server stored it
(`updated_at`, server-set on every write), the same window as field tombstones. A device that
has not synced within 90 days does a full pull and drops local rows the server no longer has,
rather than pushing them, so a purged tombstone cannot bring a deleted record back. After the
window, `finish_rotation` and `put_shared_records` (under the group lock) delete the tombstones
whose owner is no longer an active member. Step 3 of §4.5 deletes the rows of unshared cameras
instead of keeping tombstones for them (the `unshare` entry already tells every client). So
tombstones of people who are gone stay bounded by their third and leave after 90 days.

### 3.2 Field clocks

Every mergeable field is `{value, clock}`, where `clock` is an ADR-0063 HLC string. Field clocks
live only inside the encrypted payload. The merge for each field keeps the larger clock. Map
entries (presets, areas, schedule entries, pages) merge per key. A deleted entry is `{deleted:
true, clock}` and is dropped 90 days after its clock. The record-level `hlc` column is the largest
field clock in the record, and a writer never lowers it for a record id (a client refuses to
apply a pulled row whose `hlc` is lower than one it has already applied for that record id).

Undo writes the old value with a clock one tick past the largest clock this client has seen for
that field, not the local wall clock, so it wins over the change it undoes.

### 3.3 Local links

- `camdeck-config` gains one field per camera: `share: Option<ShareLink { group_id, record_id }>`,
  stored in a new `[shares]` table keyed by device id. While it is set, the shareable fields of
  that camera are read from and written to the group record through the merge layer, not from
  `preset_names`, `preset_schedules`, `preset_areas` and the per-camera detection map.
- `notifications.cameras` (on and off) stays per user. The new per-camera quiet hours apply only to
  shared cameras. Global do-not-disturb stays per user and still applies to every camera.
- Each device keeps an **address pin** per shared camera: the host and port it last connected to
  with a shared credential. It is local state, never synced.

### 3.4 Mapping to today's config (`src/camdeck-config/src/model.rs`)

| Shared field | Today |
|---|---|
| name, group label | `CameraConfig { name, group }` (manual cameras). Bridge cameras get a shared display name override. |
| preset names | `preset_names[device][preset]` |
| schedules | `preset_schedules[device]` (`PresetScheduleEntry`) |
| detection areas | `preset_areas[device][preset]` (`PresetArea`) |
| alert mode | `detection.cameras[device]` (`CameraDetection.mode` and classes) |
| quiet hours | new, per shared camera (global `dnd` stays per user) |
| layout | `layout.toml` `Layout` is the personal one. The shared one is a separate page set. |
| site map | `site.json` geometry (ADR-0064). `learned.json` stays per user. |

### 3.5 The `secret` payload and the allow-list

```text
SecretPayload {
  schema: 1,
  camera: Uuid,                 // shared_camera or account camera record id
  kind: "lan_password" | "verification_code",
  value: SecretString,          // ≤ 2048 bytes UTF-8; zeroized on drop; Debug = "<redacted>"
}
```

The allow-list mapper never reads a reference string from a payload or from the store's listing.
It starts from a camera that the user chose and builds the reference from that camera's own
`DeviceId`, so only these two shapes can be produced:

| Secret kind | Reference | Built by |
|---|---|---|
| `lan_password` | `lan/<uuid>` | `CredentialRef::lan` |
| `verification_code` | `device-key/<device id with ':' replaced by '/'>`, for example `device-key/bridge/<provider>/<serial>` or `device-key/lan/<uuid>` | `device_key_ref` in `src/camdeck-bridge/src/host/provider.rs` |

Refused, with a test case each: `bridge/<bridge>/<account>/<name>` (vendor tokens, account
passwords, appKey and appSecret), `camdeck-sync/<profile>/sync/…` (device key, keyring),
`camdeck-sync/auth/session`, `mcp/http-token`, `share/…` (copies received from a share), and any
unknown prefix. The test `allow_list_accepts_only_lan_and_device_key_refs` feeds one reference of
every shape and expects exactly the two above to pass. The record id and the associated data bind
the camera record id and the secret kind.

**Received secrets.** A secret pulled from a share is written to its own target
`share/<group_id>/<record_id>/<secret kind>`, never over the member's own `lan/…` or
`device-key/…` entry. On connect, a linked camera uses the member's own stored secret when one
exists, and the share copy only when none does. A secret is pushed only when it was read from the
member's own `lan/…` or `device-key/…` target and the user picked that camera, so a share copy is
never pushed again and linking never uploads the member's own credential. Turning **Sync camera
passwords** off, a `remove` or `leave`, an unshare or a recipient change deletes the matching
`share/…` targets.

**Account scope and device removal.** Account-scope `secret` rows are sealed under the account
keyring. When the user removes a device (ADR-0051), the client that removes it re-seals every
account-scope `secret` row under the new account key in the same round, so the removed device
cannot open rows written afterwards. Rows it had already pulled stay readable to it.

### 3.6 Untrusted text

Group names, display names, camera names, preset names and group labels come from other people.
Each one loses control and bidi characters, is cut to its cap (40 or 64 chars) before it is stored
or shown, and is passed to MCP only as data. This reuses the ADR-0051 device-name rule.

### 3.7 Camera identity, address and matching

- **Cloud camera.** `shared_camera.match = HMAC-SHA-256(K_match, lp(provider) lp(serial))`.
  `K_match` is 32 random bytes made with the group and carried in `group_meta`, so it does not
  change when GK rotates and nobody has to recompute `match`. The member's client computes the
  same HMAC for each camera its own bridges list and suggests a link on a match. Linking is a tap.
  The serial itself is not in the record. A removed member keeps `K_match`, but without GK they
  cannot read any `match` value to test against.
- **LAN camera.** The address lives in `camera_address`, sealed under the camera's `CK`, so only
  the sharer and the picked recipients see it. It holds `{address, port, path profile}`. A member
  who was not picked links the camera to one they added themselves.
- **Address pinning.** Before a client sends a shared password or verification code to a host, it
  compares the host and port with its address pin (§3.3). On first use, and on any difference, it
  asks the user and shows the host (§2.4). Pins are per device and never synced.
- **Credential-style query parameters.** The mapper refuses a `camera_address` whose main or sub
  stream path has a query parameter named `user`, `username`, `password`, `pass`, `pwd`, `token`,
  `auth` or `key` (case-insensitive). The sharer's client does not publish such a path and shows
  "This address contains a password. Remove it and use the password field."

## 4. Crypto details

### 4.1 Labels (normative)

This table is the one source of every label string. Each label has a known-answer test in
`share/labels.rs` that fixes its bytes and one derived value, so a typo breaks the build.

| Label | Used in | Primitive |
|---|---|---|
| `peeper-share-wrap/v1` | first field of the wrap context (GK and CK wraps) | context of ADR-0051 wrap v2 (`device::seal_to`) |
| `peeper-share/v3` | associated data of shared records | XChaCha20-Poly1305 AAD |
| `peeper-share-sig/v1` | writer signature over a record's stable content | Ed25519 |
| `peeper-share-reseal/v1` | admin reseal attestation | Ed25519 |
| `peeper-share-log/v1` | membership log entry signatures | Ed25519 |
| `peeper-share-log-hash/v1` | `prev_hash` of the log chain | SHA-256 |
| `peeper-share-rid/v1` | deterministic record ids (§3.1) | SHA-256 |
| `peeper-share-match/v1` | prefix of the cloud match input | HMAC-SHA-256 under `K_match` |
| `peeper-share-safety/v1` | safety code between two users (100 bits) | SHA-256 |
| `peeper-identity/v1` | identity self-signature | Ed25519 |
| `peeper-invite/v1/id`, `/blob`, `/post`, `/mac`, `/answer`, `/reveal` | HKDF-SHA-256 outputs from the invite secret `s` | HKDF info |
| `peeper-invite/v1/join` | joiner signature over the bound fields | Ed25519 |
| `peeper-share-join-commit/v1` | joiner's commitment to `n_j` | SHA-256 |
| `peeper-share-join/v2` | the 16-character join code | HKDF info |
| `peeper-tombstone/v1` | sealed tombstones (ADR-0063) | AAD |

Key wraps do **not** add an HKDF label. They use ADR-0051 wrap v2 exactly as in
`src/camdeck-sync/src/device.rs`, with its real API names:

```rust
// sender
let sk = DeviceSecret::from_bytes(&ik_dh_secret)?;          // the sender's IK_dh secret
device::seal_to(&DevicePublic(recipient_ik_dh), WrapAuth::Device(&sk), epoch, &context, &key)?;
// recipient
let sk = DeviceSecret::from_bytes(&my_ik_dh_secret)?;
device::open_from(&sk, &wrapped, WrapCheck::Devices(&[DevicePublic(pinned_sender_ik_dh)]),
                  &context)?;
```

`IK_dh` is the family identity key of ADR-0066 §2. It is a separate X25519 key from the
ADR-0051 device keys, only carried in the same `DeviceSecret` and `DevicePublic` types, so a
device key never opens a family wrap and a family wrap never opens a keyring. `WrapCheck::Devices`
holds exactly one pinned key: the sending admin's `IK_dh` for a GK wrap, or the camera's sharer's
`IK_dh` for a CK wrap, both taken from the verified log (§4.4). A wrap from any other sender fails
to open. Mode 2 (`WrapAuth::Psk`) is never used for shares. Mode 1, the fixed
`peeper-sync/v2 keyring-wrap` HKDF info and the header (`"PSW" | 2 | mode | sender public |
epoch | ephemeral public | nonce`) are unchanged. The share binding is the `context`:

```text
context = lp("peeper-share-wrap/v1") lp(group_id) lp(scope) lp(key_id) lp(epoch)
          lp(sender_user_id) lp(recipient_user_id)
```

The header and the context together form the associated data, so a wrap replayed into another
group, scope, epoch, sender or recipient fails to open. The context starts with the byte 0x00 (the
first byte of the length prefix), and the existing `device:` and `recovery:` contexts start with
ASCII letters, so the contexts cannot collide. The header epoch and the context `epoch` equal the
share epoch (`key_epoch`) for a GK and the scope's `ck_epoch` for a CK. The two counters are
independent: a GK rotation never changes a `ck_epoch`, and a sharer's re-key never changes the
share epoch.

### 4.2 Associated data, signatures and reader rules

**Byte encoding (normative, for every `lp` input in this spec: wrap context, AAD, signatures,
`rid`, log hash, invite fields).** `lp(x)` is a `u32` big-endian length followed by the bytes of
`x`. Inside it:

- UUIDs (`group_id`, `record_id`, `camera_id`, user ids) are the 16 raw bytes in RFC 9562 order,
  never the 36-character text form;
- strings (labels, `kind`, `scope`, `hlc`, secret kinds, display names) are UTF-8 without a
  terminator; `scope` is the text `group` or the camera record id in lower-case hyphenated form,
  exactly as stored in the column;
- epochs, seqs, key ids and identity epochs are `u64` big-endian (8 bytes);
- booleans (`locked`, `deleted`) are one byte, `0x00` or `0x01`;
- hashes, keys and signatures are their raw bytes;
- an absent value is `lp` of zero bytes (`00 00 00 00`).

The known-answer vector in §3.1 fixes this encoding for `rid`; the label tests of §4.1 fix one
derived value per label.

- `aad = lp("peeper-share/v3") lp(group_id) lp(scope) lp(kind) lp(record_id) lp(hlc)
  lp(owner_user_id) lp(author_user_id) lp(key_epoch) lp(ck_epoch)`. A `scope = 'group'` row has
  `key_epoch` set and `ck_epoch` absent; a camera-scope row (`camera_address`, `secret`) has
  `ck_epoch` set and `key_epoch` absent (§6). The physical writer of a re-seal (`resealed_by`) is
  not in the AAD; the author is.
- The plaintext is `{payload, writer_sig}` where:

  ```text
  writer_sig = Ed25519(IK_sig of the author,
    lp("peeper-share-sig/v1") lp(group_id) lp(scope) lp(kind) lp(record_id) lp(hlc)
    lp(owner_user_id) lp(author_user_id) lp(author identity epoch) lp(log_seq)
    lp(locked) lp(deleted) lp(SHA-256(payload)))
  ```

  `log_seq` is the membership log seq the author had verified when writing. The signature does not
  cover the key epoch or the envelope, so it survives re-sealing.
- A fresh write also fills the `sig` column with the same `writer_sig`, so the reseal step can
  replace the envelope without touching it, and the plain `log_seq` column with the signed
  `log_seq`, so the server can refuse a back-dated write (§6). Readers ignore a row whose column
  and signed `log_seq` differ.
- **Record tombstones** are sealed and signed like any record: the payload is `{deleted: true}`,
  `deleted = 1` is signed, and the server refuses a row without an envelope. Readers apply a
  tombstone only after its signature passes the same rules as a write.
- **Reseal attestation** (one `reseal` row per group, replaced on each rotation):

  ```text
  Ed25519(admin IK_sig, lp("peeper-share-reseal/v1") lp(group_id) lp(new epoch)
          lp(rotate entry seq) lp(count)
          { lp(record_id) lp(hlc) lp(SHA-256(plaintext payload)) } sorted by record_id)
  ```

  The admin's client re-seals and lists a row only after it passes reader rules 1 to 5 below;
  a row that fails is skipped and never attested (§4.5 step 3).
  The list holds **only the rows the admin re-sealed in this rotation** (`resealed_by` set and
  `key_epoch` = new epoch when `finish_rotation` runs), not rows that members wrote fresh under the
  new epoch during the pending window. The admin never vouches for a row it did not re-seal, so a
  fresh row cannot borrow the attestation. `finish_rotation` checks that `count` equals the number
  of such rows; clients check the list itself.

A reader accepts a record only when every rule holds:

1. The envelope opens under the GK for `key_epoch` (`scope = 'group'`) or the scope's CK for
   `ck_epoch` (camera scope), with the AAD.
2. `writer_sig` verifies with `verify_strict` against the author's `IK_sig` that was current and
   confirmed at `log_seq`, and `log_seq` is not after the author's `remove`, `leave` or unconfirmed
   `key_change`. Validity is decided by the log position and the identity epoch, never by `hlc`.
3. For a `scope = 'group'` row: either `log_seq` is at or after the current epoch's `rotate` entry
   (a fresh write), or the row has `resealed_by` set and the reseal attestation of the current
   epoch lists it with the same `hlc` and plaintext hash. A fresh row with an older `log_seq` is
   ignored even if the server let it through. For a camera-scope row: `ck_epoch` equals the epoch
   of the CK wrap the reader holds, and the author is the camera's sharer (only the sharer writes
   these rows, always fresh).
4. The author may write this kind (§3.1): for sharer-only kinds the author equals the owner and the
   logged sharer of the camera; for locked cameras the same holds for presets and detection; for
   `group_meta` the author is an admin at `log_seq`. A tombstone of any group-scope kind is also
   accepted from an admin at `log_seq` when its `log_seq` is at or after the current epoch's
   `rotate` entry and the copy it replaces was under an older epoch (§4.5 step 3).
5. For `shared_camera`, a `share` entry by the owner names this record id, and no later `unshare`
   does.

Otherwise the reader ignores the record and counts it in a diagnostic counter (no content is
logged).

### 4.3 Invite (commit, then reveal)

All HKDF calls are HKDF-SHA-256 with no salt and `s` as input key material.

1. **Admin.** `s` = 16 random bytes; the code is Crockford base32 of `s` (26 characters).
   `invite_id = HKDF(s, "peeper-invite/v1/id")` (32 bytes) is all the server learns about `s`.
   `blob = XChaCha20-Poly1305(HKDF(s, "…/blob"), {group_id, group name, admin user id, admin
   IK_dh, admin IK_sig, log seq, log head hash, expires})`.
2. **Joiner posts.** The client opens `blob`, pins the admin keys and log head, and picks a
   32-byte nonce `n_j`. It computes:

   ```text
   commit = SHA-256(lp("peeper-share-join-commit/v1") lp(n_j))
   bound  = lp(invite_id) lp(group_id) lp(admin user id) lp(joiner user id)
            lp(joiner IK_dh) lp(joiner IK_sig) lp(sanitized display name) lp(commit)
   mac    = HMAC-SHA-256(HKDF(s, "…/mac"), bound)
   sig    = Ed25519(joiner IK_sig, lp("peeper-invite/v1/join") bound)
   post   = XChaCha20-Poly1305(HKDF(s, "…/post"), {joiner user id, keys, name, commit, mac, sig})
   ```

   `redeem_invite(invite_id, post)` stores `post` and sets `redeemed_by = auth.uid()`. The server
   never sees the keys, the name or the commitment.
3. **Admin answers.** The admin's client opens `post`, checks `mac` in constant time (`subtle`)
   and `sig`, checks that the user id inside equals `redeemed_by`, and pins `commit`. It then picks
   a 32-byte `n_a` and calls `answer_invite(invite_id, XChaCha20-Poly1305(HKDF(s, "…/answer"),
   {n_a, HMAC(HKDF(s, "…/mac"), lp("answer") bound lp(n_a))}))`.
4. **Joiner reveals.** The joiner's client opens the answer, checks its MAC, and only then calls
   `reveal_invite(invite_id, XChaCha20-Poly1305(HKDF(s, "…/reveal"), {n_j}))`. The admin's client
   checks `SHA-256(lp("peeper-share-join-commit/v1") lp(n_j)) = commit`.
5. **Both show the code.**

   ```text
   code = Crockford base32 of the first 10 bytes of
          HKDF(ikm = n_a ‖ n_j, info = lp("peeper-share-join/v2") bound)
   ```

   16 characters, 80 bits, shown as four groups of four. The admin approves only if the joiner
   reads the same code.

Why this holds: the joiner (or anyone who has the link and plays the joiner) is bound to `n_j`
before it sees `n_a`, and the admin picks `n_a` after the commitment is pinned. A person in the
middle who runs one session with each side must commit towards the admin before learning `n_a`,
and must hand the real joiner an answer before learning the real `n_j`. So the two codes match by
chance only, with probability 2^-80 per attempt, and every attempt uses up the invite. A server
without `s` cannot open or forge any of the sealed steps. Guessing `s` online needs 2^128 work and
redeeming is limited to 10 tries per user per hour.

### 4.4 Membership log

An entry is `{group_id, seq, prev_hash, time, actor, actor identity epoch, op, subject, subject
keys?, camera record id?, epoch}`, where `op ∈ create | add | remove | leave | promote | demote |
key_change | confirm_key | rotate | share | unshare | camera_drop | camera_undrop`. Each entry is signed by the actor's `IK_sig`
under `peeper-share-log/v1`. `prev_hash = SHA-256(lp("peeper-share-log-hash/v1") lp(previous
entry) lp(its signature))`. Rules that clients check:

- `create` is seq 0 and self-signed. The joiner gets the current seq and head from the invite
  blob, so a server cannot hand the joiner a different history.
- **Pinned heads.** A client keeps `(group_id, seq, head hash)` per group locally and in the
  ADR-0051 account bundle (bundle v2). It commits the bundle when a pin advances, at most once per
  sync round. The v1 to v2 upgrade bumps the account epoch, so a v1 bundle cannot be served back. A
  device refuses a bundle that lacks a group it has pinned, or whose head for that group is not on
  the chain the device holds, unless the device has seen its own signed `leave` or `remove` for
  that group.
- `op`, `actor`, `subject` and the camera record id are also stored as plain columns, so the
  server can enforce the same role rules before it accepts an entry. Clients still check the
  signed copy.
- `add`, `remove`, `promote` and `demote` need an actor who is an admin at that point. `remove`
  and `demote` may not target another admin; `demote` may target the actor.
- `leave` needs the actor to be the subject. The last admin may not leave while members remain.
- `key_change` is signed by both the old and the new identity of the subject. It does not make the
  new key trusted. A later `confirm_key` does: by an admin, or, when the subject is the only admin,
  by any member (the client offers this only after the safety code compare).
- `rotate` names the new epoch and follows a `remove`, `leave` or `confirm_key` (§4.5), or stands
  alone when an admin rotates on purpose.
- `share` is signed by the sharer and names the camera record id. `unshare` is signed by the
  sharer or an admin. A camera can be shared again only under a new record id.
- `camera_drop` (actor an admin, subject a member, camera record id) records that an admin took
  that member off the camera's recipients. `camera_undrop` (same fields, actor an admin) lifts it.
  A drop is in force while the latest `camera_drop`/`camera_undrop` entry for that (camera, member)
  pair is a `camera_drop`. The sharer's client honours it: it removes the member from its own
  `camera_recipients` record at its next sync, never wraps a CK for them while the drop is in
  force, and shows the admin's name on the disabled box (§2.4). The server enforces the same rule
  in `set_camera_recipients` from the plain columns. A `camera_drop` may name only an active
  member who is not the camera's sharer (the actor of the camera's `share` entry): the server
  refuses any other subject with 422 `invalid_drop_subject`, and readers skip such an entry as a
  role-rule break. So an admin cannot block a sharer's re-key of their own camera.
- **Skip or pause.** An entry whose signature verifies against the actor's key at that point but
  breaks a role rule is skipped, shown as "A family change was refused", and the chain continues.
  Everything else pauses the group: a broken hash chain, a bad signature, an unknown or
  unconfirmed actor key, or an entry that depends on a skipped one (for example a `rotate` or
  `add` after a skipped `promote`). The client then shows "Family history does not match. Sync
  paused for this family." and does not retry in a loop.
- Each client refuses a shorter or diverging chain than its pinned head.

### 4.5 Key change (rotation) sequence

Rotation is split so that cutting someone off never depends on the group's size. The trigger is a
`remove` by an admin, a `leave`, a `confirm_key`, or an admin's manual **Rotate**.

1. **Revoke** (`begin_rotation`, one small call). For a remove, the admin appends `remove` and
   `rotate(epoch n + 1)`. For a leave, the leaver appends `leave` alone and the server records the
   pending rotation; the next admin appends `rotate`. For a key change, `confirm_key` and `rotate`
   go in together. The server, in the same transaction:
   - turns the subject's membership row into `removed` (not for `confirm_key`) and stores the seq
     of the entry, for `my_removal`;
   - deletes every GK and CK wrap the subject holds;
   - marks every CK scope the subject held as stale;
   - when the subject shared cameras, deletes their `camera_address` and `secret` rows, CK wraps
     and scopes, so their credentials are gone from the server at once;
   - sets `pending_epoch = n + 1` and `pending_rotate_seq` to the seq of the `rotate` entry.
   From now on the server refuses every group-scope write under epoch `n`, every fresh write whose
   `log_seq` is before `pending_rotate_seq`, and every write by a non-member. Clients hold that
   group's outbox. Camera-scope rows (`camera_address`, `secret`) keep their own `ck_epoch` and are
   not part of the GK rotation; a scope whose holder set lost someone is already stale.
2. **Publish** (`publish_epoch`). The admin's client creates `GK_{n+1}` and wraps it for every
   remaining active member. The server checks that the wraps cover exactly the active members,
   then accepts writes under `n + 1`. Clients that hold the new wrap push their outbox under it.
3. **Re-seal** (`reseal_chunk`, repeated). The admin's client pulls the `scope = 'group'` rows
   with `key_epoch < n + 1` and re-seals them under `GK_{n+1}`, at most 100 rows or 1 MiB per
   call. Camera-scope rows are never re-sealed (the admin does not hold their CK) and
   `reseal_chunk` refuses them. The writer signature, author and `hlc` stay; the server sets
   `resealed_by`. A row that a member has meanwhile written under `n + 1` is skipped, not an
   error, so newer writes cannot stall the re-seal. For a removed sharer's cameras, the admin
   writes `unshare` entries and the server deletes every row of those cameras (no tombstones; the
   `unshare` entry tells every client, and members keep their local copy). Before re-sealing a
   row, the admin's client runs reader rules 1 to 5 (§4.2) on it. A row that fails any rule is
   not re-sealed and never attested, and is counted in the diagnostic counter. Instead the admin's
   client overwrites it through `put_shared_records` with its own sealed, signed tombstone under
   the pending epoch (`key_epoch = n + 1`, an `hlc` past the row's, `log_seq` at or after
   `pending_rotate_seq`). That tombstone is a fresh new-epoch row, so step 4 does not wait on it
   and the attestation does not list it. Members see "Removed by <admin>" with **Undo**, as for
   any delete. `reseal_chunk` itself never deletes a group row on the admin's word: the only rows
   it deletes are those of cameras with an `unshare` entry.
4. **Finish** (`finish_rotation`). When no `scope = 'group'` row under an older epoch remains, the
   admin signs the reseal attestation (§4.2) over the rows it re-sealed in step 3, and the server
   checks the count, makes `n + 1` the current epoch, sets `rotate_seq := pending_rotate_seq`,
   clears `pending_epoch`, and deletes the record tombstones older than 90 days whose owner is no
   longer an active member (§3.1). Live CK rows never block this step.
5. **Credentials.** The sharer's client, at its next sync, sees each stale scope it owns, makes a
   new `CK` under `ck_epoch + 1`, wraps it for the members in its own `camera_recipients` record
   that are still active and not dropped by an admin (§4.4), and re-publishes `camera_address` and
   its `secret` rows under the new `ck_epoch` (`set_camera_recipients`). If the sharer is gone,
   nothing is re-published; the camera was unshared in step 3. This step is independent of steps
   2 to 4 and may run before or after them.

Any admin can continue a pending rotation. A second revoke while one is pending raises
`pending_epoch` by one and deletes the wraps published so far; rows already re-sealed under the
abandoned epoch count as old and are re-sealed again. Members refuse to read rows under an older
epoch once they hold the new one. A one-admin family whose admin is offline stays read-only until
that admin's Peeper runs; the removed person is cut off already.

**Answer to review question "does `put_shared_records` enforce `key_epoch`?"** In the first draft
it did not. Now it does, for `scope = 'group'` rows: `key_epoch` must equal the group's `epoch`
when no rotation is pending, and must equal `pending_epoch` once `publish_epoch` has run; while a
rotation is pending without published wraps, writes are refused (§6). Camera-scope rows carry
`ck_epoch` instead, checked against the scope's current CK epoch; the GK epoch checks, the re-seal
and the finish step never look at them (round-2 review N1).

## 5. Sync flow

- The ADR-0063 round runs once for account records and once for each group. A group pull reads
  `shared_records?group_id=eq.<g>&hlc=gt.<last>` and then the log tail and its own wraps.
- Order within a group round: verify the log, adopt new wraps, pull records, merge, push the
  outbox (held while a rotation is pending without a wrap for this client).
- The pace (ADR-0063 `records::pace`) is shared across all groups, so the hourly server limits are
  not multiplied.
- Errors:
  - 403 or an empty read on a group pauses that group's sync and keeps all local data ("Can't
    reach this family"). The client then calls `my_removal(group_id)`. It wipes or converts shared
    data only after it has verified a signed `remove` about itself from that chain, or wrote its
    own `leave` (ADR-0066 §6).
  - 409 `rotation_pending` holds the outbox; 409 `epoch_mismatch` means pull and retry; 409 on a
    compare-and-swap means another admin moved first, so pull and retry.
  - 413 means the group is full, shown as "Family storage is full" on the Family page.
- Sharer-only records: a client never pushes a change to a `shared_camera`, `camera_address`,
  `camera_recipients` or `secret` record whose owner is someone else, and never pushes presets or
  detection of a locked camera it does not own. The server refuses it anyway.

## 6. Server schema (DRAFT, not applied)

This draft follows the ADR-0051 rules: every table is in `peeper`, helpers are in
`peeper_private`, reads go through RLS, and every write goes through a `SECURITY DEFINER` function
with `search_path = ''` that refuses anonymous users. The limits are constants at the top of each
function, as in `20261208000000_sync_init.sql`.

```sql
-- DRAFT for review only. Do not apply.

-- Deleting an account must never be blocked by family data (GDPR erasure). The client leaves
-- every group first (ADR-0066 §6); rows left behind are cascaded or set to null.
create table peeper.identities (
  user_id     uuid primary key references auth.users on delete cascade,
  dh_public   bytea not null check (length(dh_public) = 32),
  sig_public  bytea not null check (length(sig_public) = 32),
  -- signs user_id ‖ epoch ‖ dh_public ‖ sig_public under peeper-identity/v1
  self_sig    bytea not null check (length(self_sig) = 64),
  epoch       bigint not null default 0,      -- bumped on every key change
  updated_at  timestamptz not null default now()
);

create table peeper.share_groups (
  group_id        uuid primary key,
  epoch           bigint not null default 0,
  pending_epoch   bigint,                    -- set by begin_rotation, cleared by finish_rotation
  rotate_seq      bigint not null default 0, -- seq of the rotate entry of the current epoch
  pending_rotate_seq bigint,                 -- seq of the rotate entry of pending_epoch
  wraps_published boolean not null default false,
  log_head        bytea not null check (length(log_head) = 32),
  log_seq         bigint not null default 0,
  created_at      timestamptz not null default now(),
  check (pending_epoch is null or pending_epoch > epoch),
  check ((pending_epoch is null) = (pending_rotate_seq is null))
);

create table peeper.share_members (
  group_id    uuid references peeper.share_groups on delete cascade,
  user_id     uuid references auth.users on delete cascade,
  role        text not null check (role in ('admin', 'member')),
  state       text not null check (state in ('pending', 'active', 'removed')),
  removed_seq bigint,                        -- seq of the remove or leave entry
  joined_at   timestamptz not null default now(),
  primary key (group_id, user_id),
  check ((state = 'removed') = (removed_seq is not null))
);

create table peeper.share_invites (
  invite_id    bytea primary key check (length(invite_id) = 32),
  group_id     uuid not null references peeper.share_groups on delete cascade,
  created_by   uuid references auth.users on delete set null,
  blob         bytea not null check (length(blob) <= 1024),
  expires_at   timestamptz not null,
  redeemed_by  uuid references auth.users on delete set null,
  joiner_post  bytea check (length(joiner_post) <= 768),    -- sealed under HKDF(s, post)
  admin_answer bytea check (length(admin_answer) <= 256),   -- sealed under HKDF(s, answer)
  joiner_reveal bytea check (length(joiner_reveal) <= 128), -- sealed under HKDF(s, reveal)
  redeemed_at  timestamptz
);

create table peeper.share_log (
  group_id    uuid references peeper.share_groups on delete cascade,
  seq         bigint not null,
  op          text not null check (op in ('create', 'add', 'remove', 'leave', 'promote',
                'demote', 'key_change', 'confirm_key', 'rotate', 'share', 'unshare',
                'camera_drop', 'camera_undrop')),
  actor       uuid not null,                 -- not a foreign key: the log outlives accounts
  subject     uuid,
  camera_id   uuid,                          -- for share, unshare, camera_drop, camera_undrop
  entry       bytea not null check (length(entry) <= 2048),   -- the signed entry
  primary key (group_id, seq)
);

-- scope: 'group' for GK, or a shared_camera record id (text form) for that camera's CK
create table peeper.share_key_wraps (
  group_id    uuid references peeper.share_groups on delete cascade,
  scope       text not null check (scope = 'group' or scope ~ '^[0-9a-f-]{36}$'),
  recipient   uuid references auth.users on delete cascade,
  sender      uuid not null,
  epoch       bigint not null,
  wrapped     bytea not null check (length(wrapped) <= 1024),
  primary key (group_id, scope, recipient)
);

-- CK scopes whose holder set lost a member and that the sharer has not re-keyed yet
create table peeper.share_stale_scopes (
  group_id    uuid references peeper.share_groups on delete cascade,
  scope       text not null,
  since_epoch bigint not null,
  primary key (group_id, scope)
);

create table peeper.shared_records (
  group_id       uuid references peeper.share_groups on delete cascade,
  record_id      uuid not null,
  kind           text not null check (kind in ('group_meta', 'member_profile', 'shared_camera',
                   'camera_address', 'camera_recipients', 'shared_camera_names',
                   'shared_presets', 'shared_detection', 'shared_layout', 'shared_sitemap',
                   'secret', 'reseal')),
  scope          text not null default 'group',
  camera_id      uuid,                         -- the shared_camera record id, per-camera kinds
  hlc            text not null check (length(hlc) between 1 and 64),
  deleted        boolean not null default false,
  locked         boolean not null default false,   -- meaningful on shared_camera only
  owner_user_id  uuid not null,                -- set by the server on first write, never changed
  author_user_id uuid not null,                -- auth.uid() on a normal write; kept on re-seal
  resealed_by    uuid,                         -- the admin who last re-sealed the row
  key_epoch      bigint,                       -- GK epoch, scope = 'group' rows only
  ck_epoch       bigint,                       -- CK epoch, camera-scope rows only
  log_seq        bigint not null,              -- copy of the signed log_seq (§4.2)
  envelope       bytea not null check (length(envelope) <= 262144),
  sig            bytea not null check (length(sig) = 64),
  updated_at     timestamptz not null default now(),  -- server-set on every write (tombstone retention)
  primary key (group_id, record_id),
  check ((kind in ('secret', 'camera_address')) = (scope <> 'group')),
  check (scope = 'group' or scope = camera_id::text),
  check ((scope = 'group') = (key_epoch is not null and ck_epoch is null)),
  check ((scope <> 'group') = (ck_epoch is not null and key_epoch is null))
);
create index on peeper.shared_records (group_id, owner_user_id);
create index on peeper.shared_records (group_id, author_user_id);

alter table peeper.identities         enable row level security;
alter table peeper.share_groups       enable row level security;
alter table peeper.share_members      enable row level security;
alter table peeper.share_invites      enable row level security;
alter table peeper.share_log          enable row level security;
alter table peeper.share_key_wraps    enable row level security;
alter table peeper.share_stale_scopes enable row level security;
alter table peeper.shared_records     enable row level security;

-- Same pattern as 20261208000000_sync_init.sql: take everything back, grant SELECT only.
revoke all on table peeper.identities, peeper.share_groups, peeper.share_members,
    peeper.share_invites, peeper.share_log, peeper.share_key_wraps,
    peeper.share_stale_scopes, peeper.shared_records
    from public, anon, authenticated;
grant select on table peeper.identities, peeper.share_groups, peeper.share_members,
    peeper.share_log, peeper.share_key_wraps, peeper.share_stale_scopes,
    peeper.shared_records
    to authenticated;
-- peeper.share_invites is not selectable; clients use list_invites() and invite_state().

create function peeper_private.is_member(g uuid) returns boolean
  language sql stable security definer set search_path = '' as $$
  select exists (select 1 from peeper.share_members m
                 where m.group_id = g and m.user_id = (select auth.uid())
                   and m.state = 'active')
$$;

-- Holds the CK for scope s, and the scope is not stale.
create function peeper_private.holds_scope(g uuid, s text) returns boolean
  language sql stable security definer set search_path = '' as $$
  select exists (select 1 from peeper.share_key_wraps w
                 where w.group_id = g and w.scope = s and w.recipient = (select auth.uid()))
     and not exists (select 1 from peeper.share_stale_scopes x
                     where x.group_id = g and x.scope = s)
$$;

-- Each helper is revoked from PUBLIC (functions are executable by PUBLIC by default) and from
-- anon. RLS policies run as the caller, so authenticated keeps EXECUTE on these two read-only
-- booleans about the caller. Every other peeper_private function (lock_group, rid, quota
-- helpers) is revoked from public, anon and authenticated. pgTAP asserts all of this with
-- has_function_privilege.
revoke all on function peeper_private.is_member(uuid) from public, anon;
revoke all on function peeper_private.holds_scope(uuid, text) from public, anon;
grant usage on schema peeper_private to authenticated;
grant execute on function peeper_private.is_member(uuid), peeper_private.holds_scope(uuid, text)
    to authenticated;

-- identities: your own, plus people who are active with you in at least one group
create policy identities_read on peeper.identities for select to authenticated using (
  user_id = (select auth.uid()) or exists (
    select 1 from peeper.share_members a join peeper.share_members b using (group_id)
    where a.user_id = (select auth.uid()) and a.state = 'active'
      and b.user_id = identities.user_id and b.state = 'active'));

create policy groups_read  on peeper.share_groups  for select to authenticated
  using (peeper_private.is_member(group_id));
-- a removed member still sees its own tombstone row (state and removed_seq)
create policy members_read on peeper.share_members for select to authenticated
  using (peeper_private.is_member(group_id) or user_id = (select auth.uid()));
-- removed members read their own removal through my_removal(), not through this policy
create policy log_read     on peeper.share_log     for select to authenticated
  using (peeper_private.is_member(group_id));
create policy wraps_read   on peeper.share_key_wraps for select to authenticated
  using (recipient = (select auth.uid()) and peeper_private.is_member(group_id));
create policy stale_read   on peeper.share_stale_scopes for select to authenticated
  using (peeper_private.is_member(group_id));
create policy records_read on peeper.shared_records for select to authenticated
  using (peeper_private.is_member(group_id)
         and (scope = 'group' or peeper_private.holds_scope(group_id, scope)));
create policy invites_none on peeper.share_invites for select to authenticated
  using (false);
```

Functions (bodies are left to the backend lane; the contract is below). Each one is `security
definer`, `set search_path = ''`, starts with `peeper_private.require_uid()` (refuses no token and
`is_anonymous`), and is granted like the existing ones:

```sql
revoke all on function peeper.<name>(...) from public, anon;
grant execute on function peeper.<name>(...) to authenticated;
```

| Function | Who | Does | Limits |
|---|---|---|---|
| `put_identity(dh, sig, self_sig, expected_epoch)` | any | insert, or replace own identity with `epoch + 1` (compare-and-swap) | 10 per hour |
| `create_group(group_id, log_entry, log_head, wrap)` | any | group + admin row + log seq 0 + own GK wrap | at most 8 groups per user |
| `create_invite(group_id, invite_id, blob, expires_at)` | admin | insert invite | ≤ 48 h; ≤ 20 open per group; 10 per hour |
| `list_invites(group_id)` | admin | open invites: id, expiry, `redeemed_by`, and the sealed post, answer and reveal | — |
| `cancel_invite(invite_id)` | admin | delete | — |
| `redeem_invite(invite_id, joiner_post)` | any | sets `redeemed_by = auth.uid()` once, adds a `pending` member row, returns `blob` | 10 per user per hour; ≤ 5 pending per group, counted in the 16; 404 if unknown, expired or used |
| `answer_invite(invite_id, answer)` | admin | stores `admin_answer` once | — |
| `invite_state(invite_id)` | the redeemer | returns `admin_answer` | 60 per hour |
| `reveal_invite(invite_id, reveal)` | the redeemer | stores `joiner_reveal` once, only after an answer exists | — |
| `approve_member(group_id, user_id, expected_seq, log_entry, log_head, wrap)` | admin | pending to active, append `add`, insert GK wrap under the current epoch; refused while a rotation is pending | ≤ 16 members |
| `deny_member(group_id, user_id)` | admin | delete pending row, burn the invite | pending rows also expire after 7 days |
| `append_log(group_id, expected_seq, op, subject, camera_id, entry, log_head)` | member | `promote`, `demote`, `key_change`, `share`, `unshare`, `camera_undrop` (admin only); the server checks the role rules of §4.4 on the plain columns (compare-and-swap on `log_seq`) | 60 per group per hour |
| `begin_rotation(group_id, expected_seq, log_entries, log_head, subject, reason)` | admin (`remove`, `confirm_key`, manual), the subject (`leave`), or a member (`confirm_key` for a sole admin, §4.4) | step 1 of §4.5 under `select … for update` on the group row; never removes an admin | 2 log entries; no row writes |
| `publish_epoch(group_id, new_epoch, wraps)` | admin | step 2 of §4.5: `new_epoch = pending_epoch`, wraps cover exactly the active members, replaces GK wraps, sets `wraps_published` | 16 wraps |
| `reseal_chunk(group_id, new_epoch, records, unshared_cameras)` | admin | step 3: each record must be an existing `scope = 'group'` row with `key_epoch < new_epoch` (camera-scope rows are refused); replaces `envelope`, `key_epoch`, sets `resealed_by`; keeps `author_user_id`, `sig`, `hlc`, `log_seq`; rows already at `new_epoch` are skipped. For each camera in `unshared_cameras` that has an `unshare` entry, deletes every row with that `camera_id` (all scopes) and its CK wraps. Deletes no other row: a group row that fails the reader rules is replaced by the admin's signed tombstone through `put_shared_records` (§4.5 step 3) | 100 rows, 1 MiB per call |
| `finish_rotation(group_id, new_epoch, attestation)` | admin | step 4: refuses while any `scope = 'group'` row has `key_epoch < new_epoch`; refuses unless the attestation `count` equals the number of rows with `resealed_by` set and `key_epoch = new_epoch`; stores the `reseal` row; `epoch := new_epoch`, `rotate_seq := pending_rotate_seq`, clears pending; deletes tombstones (`deleted = true`) older than 90 days (`updated_at`) whose `owner_user_id` is not an active member. Never reads or changes camera-scope rows | — |
| `set_camera_recipients(group_id, camera_id, ck_epoch, wraps, records)` | that camera's sharer | `ck_epoch` must be greater than the scope's current CK epoch (1 for a new share); replace every CK wrap of the scope under `ck_epoch` (recipients must be active members with no `camera_drop` in force), clear its stale mark, replace its `camera_address` and `secret` rows (all at this `ck_epoch`) and the `camera_recipients` row | 60 per hour |
| `drop_camera_recipient(group_id, camera_id, user_id, expected_seq, log_entry, log_head)` | admin or the sharer | delete that user's CK wrap and mark the scope stale. Called by an admin, it also appends the signed `camera_drop` entry (compare-and-swap on `log_seq`); `user_id` must be an active member and not the camera's sharer, else 422 `invalid_drop_subject`; the sharer passes no entry, since it edits its own `camera_recipients` row | 60 per hour |
| `put_shared_records(group_id, records)` | member | LWW on `hlc`, like `put_records`; see the rules below | 100 rows, 1 MiB per call; 600 calls and 64 MiB per user per hour |
| `my_removal(group_id)` | a removed member | the log entries from `from_seq` up to and including `removed_seq`, nothing after | 10 per hour |
| `delete_group(group_id)` | last admin | delete the group and everything under it | — |

Rules of `put_shared_records`:

- `author_user_id` must be `auth.uid()` and the caller must be an active member. `resealed_by` is
  set to null. The server cannot check the Ed25519 signature, but a writer cannot claim to be
  someone else.
- **Key epoch** (`scope = 'group'` rows only). With no rotation pending, `key_epoch` must equal
  `share_groups.epoch`. With a rotation pending and `wraps_published`, it must equal
  `pending_epoch`. With a rotation pending and no published wraps, every group-scope write is
  refused with 409 `rotation_pending`. Anything else is 409 `epoch_mismatch`.
- **CK epoch** (camera-scope rows only). `ck_epoch` must equal the epoch of the scope's current CK
  wraps, else 409 `epoch_mismatch`. A pending GK rotation does not block these writes.
- **Log seq.** `log_seq` must be at most `share_groups.log_seq`. For a `scope = 'group'` row it
  must also be at least `rotate_seq`, or at least `pending_rotate_seq` while a rotation is
  pending, else 409 `stale_log_seq`. This stops a member from back-dating a fresh row to before
  the `rotate` that it would otherwise slip past (review round 2, N3).
- On insert, the server sets `owner_user_id := auth.uid()` and ignores any value the client sent.
  For per-camera kinds, `camera_id` must name a live `shared_camera` row in the group, and the
  record id must equal `rid(group, camera, kind[, secret kind])` (§3.1), computed with
  `extensions.digest`.
- On update, `kind`, `scope` and `camera_id` must match the stored row; `owner_user_id` never
  changes.
- Kinds `shared_camera`, `camera_address`, `camera_recipients` and `secret` may be written only
  by the camera's sharer (the owner of the `shared_camera` row, which must match its `share` log
  entry). `group_meta` and `reseal` only by an admin (and `reseal` only through
  `finish_rotation`). A `member_profile` only by the member it describes.
- When the camera's `shared_camera` row has `locked = true`, `shared_presets` and
  `shared_detection` of that camera may be written only by the sharer.
- `deleted = true` on any kind needs the row owner, with one exception: while a rotation is
  pending, an admin may write a tombstone over a `scope = 'group'` row that is still under an
  older `key_epoch` (§4.5 step 3; `key_epoch = pending_epoch`, `log_seq` ≥ `pending_rotate_seq`).
  The envelope is still required (a sealed, signed tombstone). An unshare by an admin does not write tombstones: `reseal_chunk` deletes the
  camera's rows (§4.5 step 3).
- A `camera_address` or `secret` row needs `holds_scope(group_id, scope)`.
- Per-kind caps (§3.1), 1000 rows and 4 MiB of envelopes per group, both counting tombstones.
- Per-member sub-quota (§3.1), under the group lock, tombstones included: a caller who is not an
  admin may own at most ⌈cap / 3⌉ rows of each kind and 334 rows in the group, counted on
  `owner_user_id` (so an update of someone else's row never counts), and author at most
  ⌈4 MiB / 3⌉ of envelopes, counted on `author_user_id`. Over it, 413 `member_quota`.
- Tombstone purge: under the same lock, delete record tombstones with `updated_at` older than
  90 days whose `owner_user_id` is not an active member (§3.1).

Every write function:

- validates the HLC format and refuses an `hlc` more than **10 minutes** ahead of the server clock
  (account records keep the ADR-0063 24-hour window);
- takes one lock per group (`peeper_private.lock_group`) before it computes the group quota.
  Usage is computed from `shared_records` under that lock, not kept in counters;
- writes nothing on a refused call.

The pgTAP tests in `supabase/tests/database/` gain a `family_share.test.sql` (plan lane B).

## 7. Size and cost

Rough sizes after encryption (envelope overhead 44 bytes plus 64 bytes of signature):

| Item | Size |
|---|---|
| `shared_camera` | ~0.4 KiB |
| `camera_address`, `camera_recipients` | ~0.3 KiB each |
| `shared_presets` (8 presets, 6 schedule entries) | ~2 KiB |
| `shared_detection` (8 presets with 24×16 grids) | ~6 KiB |
| `secret` | ~0.3 KiB |
| `shared_layout` | ~1 KiB |
| `shared_sitemap` | ~10–60 KiB (row cap 256 KiB) |
| GK or CK wrap | ~0.2 KiB per member |
| log entry | ~0.4 KiB |

A family of 5 with 10 shared cameras holds about 150–200 KiB. Each device's first pull reads
about that much. After that it reads only changed rows, a few KiB a day. Fifteen devices pulling
every few minutes stay in the low MiB per month. This is far below the Supabase Free plan limits
at the time of writing (500 MB database, 5 GB egress a month). Check those limits before launch.

**Rotation cost is bounded by the caps.** A full group has at most 1000 rows and 4 MiB of
envelopes, so the re-seal takes at most 10 calls of 100 rows (a typical family needs 1–2). Only
`scope = 'group'` rows are re-sealed; camera-scope rows wait for their sharer and never block the
finish step. The revoke step itself is one small call whatever the size. One member who is not an
admin can author at most a third of each cap (§3.1), so they cannot fill the group alone, and a
member who fills their share slows the re-seal down but cannot stop it: the removal already took
effect in step 1, and rows written under the new epoch are skipped. The pricing risk is the Free plan pausing an inactive
project. That risk already exists for account sync and is not new here.

## 8. Threat model (full)

| STRIDE | Threat | Mitigation | Residual |
|---|---|---|---|
| I | Server or dump reads shared settings, addresses or credentials | GK and CK envelopes. CK is wrapped only for the chosen recipients. RLS also hides CK rows from non-recipients. | See the metadata row |
| I | Metadata visible to the server | Content, names, addresses and keys are sealed | Who is in which family (social graph); per row the kind, scope, `camera_id`, owner, author and `locked` flag, so which cameras carry a shared address or password; each camera's recipient set (from the wraps); sizes, counts, timing |
| S | Server inserts its own key as a member | Joiner keys, user id and name travel sealed under `s` and are bound by the MAC and the joiner's signature. `add` needs an admin signature. Clients pin the log head (from the invite blob and in bundle v2). | — |
| S | Server serves a joiner a fake admin key | The admin keys come from the invite blob, keyed from `s`, which the server never sees | Out-of-band channel compromise (someone reads the link) |
| S | Someone with the link races the intended joiner, helped by the server | Commit-then-reveal 80-bit join code; one guess per attempt; each attempt burns the invite | An admin who approves without comparing |
| T | Server rolls back or withholds records, wraps or the log | Clients refuse a lower HLC per record and a shorter log; pinned heads in bundle v2; the reseal attestation lets new devices detect a rollback across a rotation; it lists only rows the admin re-sealed, and fresh rows must carry a `log_seq` at or after the epoch's `rotate` entry, checked by the server and by readers | Withholding (denial of service); rollback of rows written since the last rotation, for a new device |
| T | Member forges an unshare or another member's write | Writer signature inside each record bound to a log position, `share`/`unshare` log entries, deterministic per-camera record ids. The server sets the owner, keeps `kind`, `scope` and `camera_id` fixed, and allows sharer-only kinds only for the sharer. | — |
| S | Member or admin redirects a camera's address to collect its password | `camera_address` is sharer-only and sealed under CK. Clients pin the address per device and ask on first use and on any change, showing the host. Paths with credential query parameters are refused. | A compromised sharer |
| E | Admin adds itself to a camera's recipients | Only the sharer can write CK wraps and `camera_recipients`; re-keys read only the sharer's signed record. Admins can only drop a recipient, through a signed `camera_drop` entry that the sharer's client and `set_camera_recipients` both honour until an admin writes `camera_undrop`. | A sharer who ignores the drop in a modified client: the server still refuses the wrap |
| D | Server pretends a member was removed so the client wipes data | Clients wipe or convert only after a verified signed `remove` (through `my_removal`) or their own `leave`. 403 and empty reads only pause. | Denial of service |
| E | Compromised admin takes over the family | Admins cannot remove or demote admins; every action is a visible signed log entry; no CK without being picked by the sharer | It can remove members, unshare cameras and read all GK-sealed settings |
| S | Stolen device plus server push a new identity for a member | Session revoke and identity epoch on device removal. A key change is "unverified" and gets no keys until confirmed after a safety code compare. A confirmed change rotates GK and marks the person's CK scopes stale. | Someone who confirms without comparing |
| E | Stolen device keeps reading after the owner removed it | Confirmed key change revokes old wraps and rotates; account-scope secrets re-sealed; signatures from the old key refused after the `key_change` position | Until confirmation and rotation, the thief reads with the keys on the device |
| D | Member floods the log or invites | 60 log entries per group per hour; 5 pending joiners; 20 open invites | Until the member is removed |
| D | Member fills the group to block their own removal | Revoke is a small call with no size dependency; re-seal is chunked, resumable, skips newer rows and covers only group-scope rows; per-kind, row and byte caps, and a per-member third of each | The re-seal takes a few more calls |
| E | Removed member keeps reading | RLS stops reads at once (membership tombstone, wraps deleted). Writes under the old epoch are refused. GK rotates and all GK rows are re-sealed. Every CK they held is marked stale and hidden until the sharer re-keys it. | Anything they already saw, including passwords |
| E | Member who is not a recipient reads a shared password or address | CK is not derivable from GK. RLS blocks the rows. | — |
| T | Malicious member turns alerts off or schedules PTZ moves | "Changed by" notices, Undo that always wins, schedules run only on the runner PC, the sharer may lock (server-enforced) | The change takes effect until someone notices |
| T | Member plants a far-future clock so their value always wins | `hlc` at most 10 minutes ahead (server and clients); Undo stamps past the largest seen clock | — |
| D | Member floods writes | Per-user hourly limits, per-kind caps, row and byte caps, a per-member sub-quota of a third of each (rows counted by owner, bytes by author; admins exempt), 100 rows per call; tombstones of removed owners are purged 90 days after the delete | Three colluding members can fill the group; the admin removes them |
| S | Spoofed names (bidi, homoglyphs) | §3.6 sanitising, safety codes | Homoglyphs are only partly mitigated |
| I | Credentials leak through logs, MCP or crash reports | `SecretString` with redacting `Debug`. The secret mapper never touches the logger. A log-capture test pushes a known secret through push, pull and apply and asserts it is absent. MCP has no secret tool. | — |
| I | Member's own credential overwritten or re-uploaded through a share | Share copies use their own `share/…` targets; own secret wins; share copies are never pushed | — |
| E | Lost device | ADR-0051 removal + session revoke + identity rotation + `key_change` that others must confirm + re-seal of account-scope secrets | The ADR-0051 fork with server collusion. Credentials on the device stay readable to a thief who can unlock the Windows user (DPAPI). |
| I | Invite link leaks (chat backup, shoulder surfing) | Single use, 48 h, sealed joiner post, commit-then-reveal join code, and the admin sees the joiner's name and fingerprint | An admin who approves without comparing the code |
| T | Vendor revokes or reassigns a camera | Tile state. No automatic deletion. HMAC matching is only a suggestion. | — |

## 9. Testing approach

- Crypto:
  - Known-answer tests for every label in §4.1, and for the wrap context bytes.
  - Wrap and open round trips through the unchanged `device::seal_to` and `open_from`; a wrap
    opened with any other group, scope, epoch, sender or recipient in the context fails.
  - Tampering any associated data field fails, including a field moved across a length boundary.
  - A signature from a non-member key is ignored. A signature from the old key at a log position
    after the `key_change` is ignored, whatever its `hlc`.
  - Rotation re-seals, writer signatures still verify after it, and old keys no longer open new
    rows. A non-admin's reseal attestation and a member's CK wrap for someone else's camera are
    refused.
  - `join_code_differs_when_any_bound_field_or_nonce_differs`, and `join_commit_checked_before_code`.
  - `rid_known_answer` with the vectors of §3.1, and an AAD encoding test that pins the bytes of
    one group row and one camera row (`key_epoch`/`ck_epoch` present or empty).
- Protocol:
  - A leaver cannot rotate; a `key_change` gets no wraps until `confirm_key`; a sole-admin key
    change can be confirmed by a member.
  - A 403 or an empty group read never deletes local data; `removed_member_reads_own_remove_and_wipes`.
  - An admin cannot remove an admin; `admin_self_wrap_not_rekeyed` (an admin who wrote itself a CK
    wrap is not included in the sharer's re-key).
  - `foreign_camera_address_ignored`, `second_secret_row_for_camera_refused`.
  - A changed host triggers the password prompt; a path with `password=` is refused.
  - `bad_signature_pauses_not_skips`, `role_rule_break_with_valid_signature_is_skipped`.
  - `bundle_without_pinned_group_refused`.
  - `backdated_fresh_row_ignored` (a reader drops a group row whose signed `log_seq` is before the
    epoch's `rotate` entry and that the attestation does not list) and
    `log_seq_column_mismatch_ignored`.
  - `camera_drop_honoured_by_sharer_client` (the sharer's re-key leaves out a dropped member and
    the box shows the admin's name) and `gk_rotation_keeps_ck_rows_readable`.
- Merge: property tests that merging is commutative, associative and idempotent for every kind,
  that delete versus edit resolves by clock, and that Undo wins over the change it undoes.
- An in-memory fake directory for groups (like `cloud/mock_records.rs`) runs three users through
  invite, approve, edit, remove, leave and a key change. A simulation (like `records/sim_tests.rs`)
  adds random delays, server withholding and rotation interrupted at every step.
- Secrets: `allow_list_accepts_only_lan_and_device_key_refs` (§3.5),
  `linking_never_uploads_members_own_credential`, `share_copy_never_overwrites_own_secret`, a
  log-capture test, and a test that `Debug` output and snapshots of the UI state show no secret.
- UI: kittest for the Family page, the invite card, the compare-code row, the Share dialog (sharer
  and admin views), the address prompt and both warning cards.
- Server (pgTAP):
  - every RLS policy: a non-member reads nothing; a non-recipient or a stale scope reads no CK
    row; `anon` reads and executes nothing; nobody inserts directly;
  - `has_function_privilege` for every `peeper_private` function and every `peeper` function, for
    `public`, `anon` and `authenticated`;
  - quotas, per-kind caps and limits; compare-and-swap; the server-set owner; sharer-only kinds;
    locked cameras; deterministic record ids; the kind, scope and envelope CHECKs;
  - `key_epoch_must_match_current_or_published_epoch`, `old_epoch_write_refused_after_leave`;
  - `member_filling_group_cannot_block_removal` (fill every cap, then remove: the revoke call
    succeeds and the member reads nothing);
  - `reseal_skips_rows_already_at_new_epoch`, `finish_refused_while_old_rows_remain`;
  - `rotate_with_live_ck_rows` (a group with shared passwords: remove a member, re-seal, finish;
    finish succeeds, no CK row changes, `reseal_chunk` refuses a CK row, and the remaining
    recipients still read the CK rows until the sharer re-keys);
  - `ck_epoch_must_match_scope_wraps` and `set_camera_recipients_requires_higher_ck_epoch`;
  - `admin_drop_survives_sharer_rekey` (an admin drops Mai; the sharer's next
    `set_camera_recipients` with a wrap for Mai is refused; after `camera_undrop` it is accepted);
  - `backdated_fresh_row_refused` (a group row with `log_seq` before the current `rotate` entry is
    refused) and `finish_attestation_count_must_match_resealed_rows`;
  - `member_sub_quota_enforced_admin_exempt` (a member who owns a third is refused with 413; the
    same member renaming 15 cameras that others created is accepted; an admin is never refused);
  - `tombstones_of_removed_owners_purged_after_90_days` (a removed owner's tombstone survives a
    finish inside 90 days and is deleted after it);
  - `drop_refuses_sharer_and_non_member` (a `camera_drop` naming the camera's sharer, a removed
    member or a non-member is refused with 422 `invalid_drop_subject`);
  - `reseal_skips_rows_failing_reader_rules` (client: a row with a bad writer signature is not
    re-sealed and not attested; the admin's client writes its own signed tombstone over it under
    the pending epoch, finish succeeds, and members see "Removed by <admin>" with Undo);
  - `reseal_chunk_deletes_only_unshared_camera_rows` (pgTAP: `reseal_chunk` deletes rows only of
    cameras with an `unshare` entry; it has no way to delete any other group row);
  - `unshare_deletes_camera_rows_without_tombstones`;
  - `rid_known_answer` (the vectors of §3.1);
  - `account_delete_not_blocked_by_family_rows`;
  - admin-only rotation steps and the log role rules.

## 10. Crates and licences

| Crate | Use | Licence | In `Cargo.lock` |
|---|---|---|---|
| chacha20poly1305 | XChaCha20-Poly1305 envelopes, invite seals and (through wrap v2) wraps | Apache-2.0 OR MIT | yes |
| x25519-dalek | identity DH, wraps | BSD-3-Clause | yes |
| curve25519-dalek | backend of the above | BSD-3-Clause | yes |
| ed25519-dalek | identity signatures | BSD-3-Clause | **no, new (owner gate)** |
| hkdf, hmac, sha2 | key derivation, invite MAC, join code, match key, record ids, log hash | MIT OR Apache-2.0 | yes |
| subtle | constant-time MAC and commitment compare | BSD-3-Clause | yes |
| zeroize | wiping keys and secrets | Apache-2.0 OR MIT | yes |

No new KDF or wrap code: wraps call `device::seal_to` and `open_from` from `camdeck-sync`. The
RustCrypto AEAD crates had a public NCC Group review (2020), and the dalek curve crates a public
Quarkslab review (2019). The owner gate in the plan confirms which versions those reviews covered
and accepts the gap for newer releases. All of these licences are already allowed in `deny.toml`.
When ed25519-dalek is added, `cargo deny check licenses` runs in that lane.
