# Family share and credential sync: design

- ADR: [ADR-0066](../../adr/0066-family-share-and-credential-sync.md) (Proposed)
- Builds on: [ADR-0051](../../adr/0051-account-and-e2e-sync.md),
  [ADR-0063](../../adr/0063-record-sync.md), [record sync design](2026-12-09-record-sync.md),
  [ADR-0007](../../adr/0007-secret-storage-keyring.md)
- Plan: [family share plan](../plans/2026-12-09-family-share.md)
- Status: design only. The SQL in §6 is a draft for review. It is not a migration and is not applied
  anywhere.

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
    > [Turn on] [Cancel]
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
  │  Pending: "Linh's PC"  [Approve] [Deny]          │
  │  Shared cameras: Gate, Kitchen, Yard PTZ (3)     │
  └──────────────────────────────────────────────────┘
  [Create a family]   [Join with a code]
```

- Each member row shows the display name the member picked (spec §3.6) and their role. The menu has
  **Make admin**, **Remove** and **Show safety code**. E-mails are not shown.
- **Key changed** appears after a member's identity rotation (ADR-0066 §2). **Review** shows the
  new safety code and asks the user to compare it with that person, then **They match** or **Not
  now**. Until an admin confirms, nobody's client wraps a group or credential key for the new key,
  and that member's new writes show as "unverified" and are not merged into safety settings.
- **Make admin** exists; **Remove** is offered only on non-admin rows (an admin cannot remove or
  demote another admin, ADR-0066 §1).
- The group menu has **Rename**, **Leave** and, for the last admin, **Delete family**. The last
  admin cannot leave without promoting someone or deleting the family.

### 2.3 Invite and join

Admin side:

1. **Invite** opens a card with a QR code, a **Copy link** button and the code in five groups
   (`7KQ4-M2XD-9PRT-HC3W-ZB6N-F`), with "Expires in 48 hours. Works once." and **Cancel invite**.
   The link is `peeper://join#<code>`. The secret sits only in the fragment.
2. When the joiner redeems it, a pending row appears. A notification fires if notifications are
   on. The admin's client verifies the MAC and the joiner's signature (§4.3). If either fails, the
   row shows "This request does not match your invite" with only **Deny**.
3. The pending row shows the joiner's display name, key fingerprint and a 6-digit **join code**.
   "Ask Linh to read you the code on their screen. Approve only if it matches."
4. **Approve** signs the log entry, wraps the group key and calls `approve_member`. A group has at
   most 5 pending rows; a pending row expires after 7 days.

Joiner side:

1. Opening the link (or **Join with a code**) needs a signed-in Peeper account with the key step
   done. Otherwise it walks through sign-in first and keeps the code in memory only.
2. The client shows "Join **Home**? Invited by **Mai**." and the admin's safety code, then
   **Join**.
3. Next it shows the 6-digit join code: "Read this code to Mai. Mai approves when it matches. You
   can close this." Once approved, shared cameras
   appear in a "Family: Home" section of the camera list. Each shows a **Link** suggestion when a
   local camera seems to be the same (§3.7), or "Not on this PC" for cloud cameras the joiner's
   vendor account cannot see.

### 2.4 Share dialog (per camera)

```
Share "Gate"
  Family:  [Home ▾]
  Shared: name and group, presets and schedules, detection areas, alerts
  ☐ Share password with…            (only when Sync camera passwords is on)
      ☐ Mai   ☐ Bao
  Schedules run on: [This PC ▾]
  [Share]   [Stop sharing]
```

- **Share password with…** is visible only for LAN cameras with a saved password or cameras with a
  verification code, and only when **Sync camera passwords** is on. Every box is unchecked by
  default. Checking one shows:
  > Mai will be able to see and use this camera's password, also after you remove her from the
  > family. Only share with people you trust. [Share password] [Cancel]
- Cloud cameras show: "Mai also needs access to this camera in the EZVIZ app. Peeper does not
  share the camera stream." There is never a vendor password field here.
- **Stop sharing** (sharer or admin only) asks: "Members keep a copy of the names and presets.
  Shared passwords are deleted from their PCs the next time Peeper syncs."

### 2.5 Notices

- A "Changed by Mai: alerts off 22:00–06:00. [Undo]" chip appears on the camera tile and in the
  notification list when someone else changes alert mode, quiet hours, areas or schedules.
- After a removal where credentials were shared, the card from ADR-0066 §6 appears.
- When a vendor revokes a share, the tile shows the text from ADR-0066 §6.
- Every notice is plain text. Names inside them are untrusted (§3.6).

## 3. Data model

### 3.1 Record kinds

Shared kinds live in `peeper.shared_records` (§6). Account kinds stay in `peeper.records`. The
server sets `owner_user_id` on the first write of a record. Owner-only content (a camera's `link`
and runner, and every `secret`) is in records that only the owner or an admin may overwrite; the
`shared_camera` record is split in two records for this (`shared_camera` holds the owner-only part,
`shared_camera_names` the part every member edits). A group shares at most 30 cameras.

| Kind | Scope | Key | One record per | Payload (inside the envelope) |
|---|---|---|---|---|
| `group_meta` | group | GK | group | group name, the shared layout record id, the site map record id |
| `member_profile` | group | GK | member | display name (≤ 40 chars), optional colour |
| `shared_camera` | group | GK | camera | `link` (§3.7), runner device label (owner or admin only) |
| `shared_camera_names` | group | GK | camera | name, group label |
| `shared_presets` | group | GK | camera | map preset id → {name, clock}, schedule entries {entry id, time, days, preset, enabled, clock} |
| `shared_detection` | group | GK | camera | per preset: area {kind, rows, cols, cells, clock}; alert mode {value, clock}; quiet hours {start, end, days, clock} |
| `shared_layout` | group | GK | group | grid size, pages of shared camera record ids, clocks per page |
| `shared_sitemap` | group | GK | group | the drawn `site.json` geometry with camera keys replaced by shared camera record ids |
| `secret` | group | CK of the camera | camera × kind | `{schema: 1, camera, kind, value}` |
| `secret` | account | account keyring | camera × kind | same payload, `camera` = account `camera` record id |

### 3.2 Field clocks

Every mergeable field is `{value, clock}`, where `clock` is an ADR-0063 HLC string. Field clocks
live only inside the encrypted payload. The merge for
each field keeps the larger clock. Map entries (presets, areas, schedule entries, pages) merge per
key. A deleted entry is `{deleted: true, clock}` and is dropped 90 days after its clock. The
record-level `hlc` column is the largest field clock in the record.

### 3.3 Local links

- `camdeck-config` gains one field per camera: `share: Option<ShareLink { group_id, record_id }>`,
  stored in a new `[shares]` table keyed by device id. While it is set, the shareable fields of
  that camera are read from and written to the group record through the merge layer, not from
  `preset_names`, `preset_schedules`, `preset_areas` and the per-camera detection map.
- `notifications.cameras` (on and off) stays per user. The new per-camera quiet hours apply only to
  shared cameras. Global do-not-disturb stays per user and still applies to every camera.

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

### 3.5 The `secret` payload

```text
SecretPayload {
  schema: 1,
  camera: Uuid,                 // shared_camera or account camera record id
  kind: "lan_password" | "verification_code",
  value: SecretString,          // ≤ 2048 bytes UTF-8; zeroized on drop; Debug = "<redacted>"
}
```

The allow-list mapper accepts only credential refs `lan/<uuid>` and the device verification-code
ref. Every `bridge/<bridgeId>/<accountId>/<name>` ref is refused, which covers tokens, account
passwords, appKey and appSecret. A test feeds one ref of every known shape and expects exactly two
to pass. The associated data binds `kind = "secret"`, the camera record id and the secret kind.

### 3.6 Untrusted text

Group names, display names, camera names, preset names and group labels come from other people.
Each one loses control and bidi characters, is cut to its cap (40 or 64 chars) before it is stored
or shown, and is passed to MCP only as data. This reuses the ADR-0051 device-name rule.

### 3.7 Camera link

`link` identifies the camera for each member:

- **LAN camera:** `{type: "lan", address, port, path profile}`. The address travels only inside
  the envelope. Without a shared password the member must type one. When a pulled `link` has a
  different address or port than the one this client last used with a password, the client asks
  "The address of *Gate* changed. Send the password to the new address?" before it connects.
- **Cloud camera:** `{type: "cloud", provider, match: HMAC-SHA-256(K_match, provider ‖ serial)}`.
  `K_match` is 32 random bytes made with the group and carried in `group_meta`, so it does not
  change when GK rotates and nobody has to recompute `match`. The member's client computes the same
  HMAC for each camera its own bridges list and suggests a link on a match. Linking is a tap. The
  serial itself is not in the record. A removed member keeps `K_match`, but without GK they cannot
  read any `match` value to test against.

## 4. Crypto details

### 4.1 Labels

| Label | Use |
|---|---|
| `peeper-share-wrap/v1` | GK and CK wraps (ADR-0051 wrap v2 schedule, mode 1, sender = admin, or the sharer for a CK) |
| `peeper-share/v3` | associated data of shared records (length-prefixed fields) |
| `peeper-share-sig/v1` | Ed25519 writer signature over a record's stable content |
| `peeper-share-reseal/v1` | admin reseal attestation |
| `peeper-share-join/v1` | the 6-digit join code |
| `peeper-tombstone/v1` | sealed tombstones (ADR-0063) |
| `peeper-share-log/v1` | membership log entry signatures |
| `peeper-invite/v1/id`, `/blob`, `/mac` | HKDF outputs from the invite secret |
| `peeper-identity/v1` | identity self-signature |

### 4.2 Associated data and signatures

Every variable field below is written as a 4-byte big-endian length and the bytes, so no field can
run into the next one.

- `aad = lp("peeper-share/v3") lp(group_id) lp(scope) lp(kind) lp(record_id) lp(hlc)
  lp(owner_user_id) lp(writer_user_id) lp(key_epoch)`.
- The plaintext is `{payload, writer_sig}` where `writer_sig = Ed25519(IK_sig,
  lp("peeper-share-sig/v1") lp(group_id) lp(kind) lp(record_id) lp(hlc) lp(owner_user_id)
  lp(writer_user_id) lp(SHA-256(payload)))`. It does not cover the key epoch or the envelope, so it
  survives re-sealing.
- A fresh write also fills the `sig` column with the same `writer_sig`, so the reseal step can
  replace the envelope without touching it.
- A rotation adds one `reseal` row per group per epoch: `Ed25519(admin IK_sig,
  lp("peeper-share-reseal/v1") lp(group_id) lp(new epoch) lp(sorted list of record_id ‖ hlc ‖
  SHA-256(envelope)))`.
- A reader accepts a record when: the writer signature verifies (`verify_strict`) against a key
  pinned for that writer at or before the record's `hlc`; and, if the row was not written by the
  writer under the current epoch, the reseal attestation for the epoch lists it and verifies
  against an admin key.
- For owner-only kinds (`shared_camera`, `secret`, `group_meta`) the writer must also be the owner
  or an admin according to the log.
- Otherwise the reader ignores the record and counts it in a diagnostic counter (no content is
  logged).

### 4.3 Invite

- `s` = 16 random bytes. Code = Crockford base32 of `s` (26 characters, grouped for reading).
- `invite_id = HKDF(s, "peeper-invite/v1/id")` (32 bytes). The server stores only this value.
- `blob = XChaCha20-Poly1305(HKDF(s, "…/blob"), {group_id, group name, admin user id, admin IK_dh,
  admin IK_sig, log seq, log head hash, expires})`.
- The joiner builds `bound = lp(invite_id) lp(group_id) lp(joiner user_id) lp(joiner IK_dh)
  lp(joiner IK_sig) lp(sanitized display name)` and posts `{invite_id, joiner keys, display name,
  mac, joiner_sig}` with `mac = HMAC-SHA-256(HKDF(s, "…/mac"), bound)` and `joiner_sig =
  Ed25519(joiner IK_sig, lp("peeper-invite/v1/join") bound)`. The server checks that `joiner user_id`
  is the caller.
- The admin's client checks `mac` in constant time (`subtle`) and `joiner_sig` before it offers
  **Approve**.
- Both clients show `join code = decimal(HKDF(SHA-256(bound), "peeper-share-join/v1")) mod 10^6`,
  6 digits. The admin approves only if the joiner reads the same code. Someone who copied the link
  and raced the intended person gets a different code.
- A guess needs 2^128 work, and redeeming is limited to 10 tries per user per hour, so guessing
  invites online gets nowhere.

### 4.4 Membership log

An entry is `{group_id, seq, prev_hash, time, actor, op, subject, subject keys?, epoch}`, where
`op ∈ create | add | remove | leave | promote | key_change | confirm_key | rotate`. Each entry is signed by the
actor's `IK_sig` under `peeper-share-log/v1`. `prev_hash` is SHA-256 of the previous entry and its
signature. Rules that clients check:

- `create` is seq 0 and self-signed. The joiner gets the current seq and head from the invite
  blob, so a server cannot hand the joiner a different history. Each client keeps pinned heads in
  the ADR-0051 account bundle (bundle v2), so the user's other devices start from the same head.
- `op`, `actor` and `subject` are also stored as plain columns, so the server can enforce the same
  role rules before it accepts an entry. Clients still check the signed copy.
- `add`, `remove` and `promote` need an actor who is an admin at that point. `remove` and a
  demotion may not target another admin.
- `leave` needs the actor to be the subject. The last admin may not leave while members remain.
- `key_change` is signed by both the old and the new identity of the subject. It does not make the
  new key trusted; a later `confirm_key` entry by an admin does (ADR-0066 §2).
- An entry that is well-formed in the chain but breaks a role rule is skipped and reported; only a
  broken hash chain pauses the group.
- Each client stores the head (`seq`, hash) it has seen, refuses a shorter or diverging chain, and
  shows "Family history does not match. Sync paused for this family." without retrying in a loop.

### 4.5 Rotation sequence

When an admin removes Bao, or the next admin client comes online after Bao's `leave`:

1. Append a `remove` log entry (or use Bao's `leave`) and a `rotate` entry with `epoch = n + 1`.
2. Create `GK_{n+1}` and wrap it for every remaining member. Old group keys are not kept.
3. Re-seal every live `GK` record under `GK_{n+1}` (the writer signature stays as it is) and sign
   the reseal attestation.
4. For every camera where Bao held `CK`, mark the scope **stale** in the call. The admin does not
   hold most `CK`s, so it cannot rotate them. The server drops Bao's wraps at once and hides stale
   `secret` rows from everyone until the sharer re-publishes.
5. Call `rotate_group(expected_epoch = n, expected_seq, log entries, remove = Bao, wraps,
   records, attestation, stale_scopes)` (§6). It is all or nothing. On 409 another admin moved the
   epoch first, or a record changed since the admin read it, so pull and retry.
6. The sharer's client, when it next syncs, sees its stale scope, makes a new `CK`, wraps it for
   the remaining picked members (`set_camera_recipients`) and re-publishes its `secret` records.

A group holds at most 30 cameras, so the call carries at most about 600 KiB (§7) and always fits
the 1 MiB per-call cap; there is no split rotation. Members refuse to read rows sealed under an
older epoch once they hold the new one.

## 5. Sync flow

- The ADR-0063 round runs once for account records and once for each group. A group pull reads
  `shared_records?group_id=eq.<g>&hlc=gt.<last>` and then the log tail and its own wraps.
- Order within a group round: verify the log, adopt new wraps, pull records, merge, push the
  outbox.
- The pace (ADR-0063 `records::pace`) is shared across all groups, so the hourly server limits are
  not multiplied.
- Errors: 403 or an empty read on a group pauses that group's sync and keeps all local data
  ("Can't reach this family"). The client wipes or converts shared data only after it has read a
  signed `remove` entry about itself, or wrote its own `leave` (ADR-0066 §6). 409 on rotation means
  retry after a pull. 413 means the group is full, shown as "Family storage is full" on the Family
  page.
- Owner-only records: a client never pushes a change to a `shared_camera`, `group_meta` or
  `secret` record it does not own unless the user is an admin. The server refuses it anyway.

## 6. Server schema (DRAFT, not applied)

This draft follows the ADR-0051 rules: every table is in `peeper`, helpers are in
`peeper_private`, reads go through RLS, and every write goes through a `SECURITY DEFINER` function
with `search_path = ''` that refuses anonymous users. The limits are constants at the top of each
function, as in `20261208000000_sync_init.sql`.

```sql
-- DRAFT for review only. Do not apply.

-- Account deletion does not cascade through families: a member must leave (or an admin
-- remove them) first, so deleting an account never silently rewrites another person's data.
create table peeper.identities (
  user_id     uuid primary key references auth.users on delete restrict,
  dh_public   bytea not null check (length(dh_public) = 32),
  sig_public  bytea not null check (length(sig_public) = 32),
  -- signs user_id ‖ epoch ‖ dh_public ‖ sig_public under peeper-identity/v1
  self_sig    bytea not null check (length(self_sig) = 64),
  epoch       bigint not null default 0,      -- bumped on every key change
  updated_at  timestamptz not null default now()
);

create table peeper.share_groups (
  group_id    uuid primary key,
  epoch       bigint not null default 0,
  log_head    bytea not null check (length(log_head) = 32),
  log_seq     bigint not null default 0,
  created_at  timestamptz not null default now()
);

create table peeper.share_members (
  group_id    uuid references peeper.share_groups on delete cascade,
  user_id     uuid references auth.users on delete restrict,
  role        text not null check (role in ('admin', 'member')),
  state       text not null check (state in ('pending', 'active')),
  joined_at   timestamptz not null default now(),
  primary key (group_id, user_id)
);

create table peeper.share_invites (
  invite_id   bytea primary key check (length(invite_id) = 32),
  group_id    uuid not null references peeper.share_groups on delete cascade,
  created_by  uuid not null references auth.users on delete restrict,
  blob        bytea not null check (length(blob) <= 1024),
  expires_at  timestamptz not null,
  redeemed_by uuid references auth.users on delete restrict,
  joiner_post bytea check (length(joiner_post) <= 512),   -- keys, name, mac, joiner_sig
  redeemed_at timestamptz
);

create table peeper.share_log (
  group_id    uuid references peeper.share_groups on delete cascade,
  seq         bigint not null,
  op          text not null check (op in ('create', 'add', 'remove', 'leave', 'promote',
                                          'demote', 'key_change', 'confirm_key', 'rotate')),
  actor       uuid not null,
  subject     uuid,
  entry       bytea not null check (length(entry) <= 2048),   -- the signed entry
  primary key (group_id, seq)
);

-- scope: 'group' for GK, or a shared_camera record id (text form) for that camera's CK
create table peeper.share_key_wraps (
  group_id    uuid references peeper.share_groups on delete cascade,
  scope       text not null check (scope = 'group' or scope ~ '^[0-9a-f-]{36}$'),
  recipient   uuid references auth.users on delete restrict,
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
                   'shared_camera_names', 'shared_presets', 'shared_detection', 'shared_layout',
                   'shared_sitemap', 'secret', 'reseal')),
  scope          text not null default 'group',
  hlc            text not null check (length(hlc) between 1 and 64),
  deleted        boolean not null default false,
  owner_user_id  uuid not null,                -- set by the server on first write, never changed
  writer_user_id uuid not null,                -- always auth.uid() of the writing call
  key_epoch      bigint not null,
  envelope       bytea check (length(envelope) <= 262144),
  sig            bytea not null check (length(sig) = 64),
  primary key (group_id, record_id),
  check (deleted or envelope is not null),
  check ((kind = 'secret') = (scope <> 'group')),
  check (scope = 'group' or scope ~ '^[0-9a-f-]{36}$')
);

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
-- peeper.share_invites is not selectable; admins list their invites through list_invites().

create function peeper_private.is_member(g uuid) returns boolean
  language sql stable security definer set search_path = '' as $$
  select exists (select 1 from peeper.share_members m
                 where m.group_id = g and m.user_id = (select auth.uid())
                   and m.state = 'active')
$$;

-- Holds the current-epoch CK for scope s, and the scope is not stale.
create function peeper_private.holds_scope(g uuid, s text) returns boolean
  language sql stable security definer set search_path = '' as $$
  select exists (select 1 from peeper.share_key_wraps w
                 where w.group_id = g and w.scope = s and w.recipient = (select auth.uid()))
     and not exists (select 1 from peeper.share_stale_scopes x
                     where x.group_id = g and x.scope = s)
$$;

revoke all on function peeper_private.is_member(uuid), peeper_private.holds_scope(uuid, text)
    from public, anon;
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
create policy members_read on peeper.share_members for select to authenticated
  using (peeper_private.is_member(group_id) or user_id = (select auth.uid()));
create policy log_read     on peeper.share_log     for select to authenticated
  using (peeper_private.is_member(group_id));
create policy wraps_read   on peeper.share_key_wraps for select to authenticated
  using (recipient = (select auth.uid()) and peeper_private.is_member(group_id));
create policy stale_read   on peeper.share_stale_scopes for select to authenticated
  using (peeper_private.is_member(group_id));
create policy records_read on peeper.shared_records for select to authenticated
  using (peeper_private.is_member(group_id)
         and (kind <> 'secret' or peeper_private.holds_scope(group_id, scope)));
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
| `list_invites(group_id)` | admin | open invites: id, expiry, whether redeemed | — |
| `cancel_invite(invite_id)` | admin | delete | — |
| `redeem_invite(invite_id, joiner_post)` | any | sets `redeemed_by = auth.uid()` once, adds a `pending` member row, returns `blob` | 10 per user per hour; ≤ 5 pending per group, counted in the 16; 404 if unknown, expired or used |
| `approve_member(group_id, user_id, expected_seq, log_entry, log_head, wrap)` | admin | pending to active, append `add`, insert GK wrap | ≤ 16 members |
| `deny_member(group_id, user_id)` | admin | delete pending row, burn the invite | pending rows also expire after 7 days |
| `append_log(group_id, expected_seq, op, subject, entry, log_head)` | member | `promote`, `demote`, `leave`, `key_change`, `confirm_key`; the server checks the role rules of spec §4.4 on the plain columns (compare-and-swap on `log_seq`) | 60 per group per hour |
| `rotate_group(group_id, expected_epoch, expected_seq, log_entries, log_head, remove, wraps, records, stale_scopes)` | admin | all-or-nothing under `select … for update` on the group row: remove the member (never another admin) and every wrap they held, insert `stale_scopes`, replace GK wraps, replace records (PT409 if a stored row has a newer `hlc` or a live row is missing from `records`), epoch + 1 | 1 MiB per call |
| `set_camera_recipients(group_id, scope, epoch, wraps, records)` | that camera's sharer, or an admin | replace every CK wrap of the scope, clear its stale mark, replace its `secret` rows | 30 cameras per group; 60 per hour |
| `put_shared_records(group_id, records)` | member | LWW on `hlc`, like `put_records`; see the rules below | 100 rows, 1 MiB per call; 600 calls and 64 MiB per user per hour |
| `delete_group(group_id)` | last admin | delete the group and everything under it | — |

Rules of `put_shared_records`:

- `writer_user_id` must be `auth.uid()`. The server cannot check the Ed25519 signature, but a
  writer cannot claim to be someone else.
- On insert, the server sets `owner_user_id := auth.uid()` and ignores any value the client sent.
- On update, `kind` and `scope` must match the stored row; `owner_user_id` never changes.
- Kinds `group_meta`, `shared_camera`, `secret` and `reseal` may be written only by the row owner
  or an admin. `deleted = true` on any kind needs the row owner or an admin, except a member's own
  `member_profile`.
- A `secret` row needs `holds_scope(group_id, scope)`, and its scope must name a `shared_camera`
  record in the same group.
- A group may have at most 30 live `shared_camera` rows.

Every write function:

- validates the HLC format and the 24-hour ahead window as in `put_records`;
- takes one lock per group (`peeper_private.lock_group`) before it computes the group quota
  (10,000 rows and 16 MiB per group). Usage is computed from `shared_records` under that lock, not
  kept in counters;
- writes nothing on a refused call.

The pgTAP tests in `supabase/tests/database/` gain a `family_share.test.sql` (plan lane B).

## 7. Size and cost

Rough sizes after encryption (envelope overhead 44 bytes plus 64 bytes of signature):

| Item | Size |
|---|---|
| `shared_camera` | ~0.6 KiB |
| `shared_presets` (8 presets, 6 schedule entries) | ~2 KiB |
| `shared_detection` (8 presets with 24×16 grids) | ~6 KiB |
| `secret` | ~0.3 KiB |
| `shared_layout` | ~1 KiB |
| `shared_sitemap` | ~10–60 KiB |
| GK or CK wrap | ~0.2 KiB per member |
| log entry | ~0.4 KiB |

A family of 5 with 10 shared cameras holds about 150–200 KiB. Each device's first pull reads
about that much. After that it reads only changed rows, a few KiB a day. Fifteen devices pulling
every few minutes stay in the low MiB per month. This is far below the Supabase Free plan limits
at the time of writing (500 MB database, 5 GB egress a month). Check those limits before
launch. A full group at the cap (16 MiB) is the worst case, and the per-user hourly limits bound
the churn. Rotation re-seals the whole group, about 200 KiB for a typical family and at most about
600 KiB at the 30-camera cap, inside the 1 MiB per-call limit. The pricing risk
is the Free plan pausing an inactive project. That risk already exists for account sync and is not
new here.

## 8. Threat model (full)

| STRIDE | Threat | Mitigation | Residual |
|---|---|---|---|
| I | Server or dump reads shared settings or credentials | GK and CK envelopes. CK is wrapped only for the chosen recipients. RLS also hides `secret` rows from non-recipients. | Sizes, timing, group membership (the social graph) |
| S | Server inserts its own key as a member | Joiner keys, user id and name are bound by the invite MAC and the joiner's signature. `add` needs an admin signature. Clients pin the log head (from the invite blob and in bundle v2). | — |
| S | Server serves a joiner a fake admin key | The admin keys come from the invite blob, keyed from `s`, which the server never sees | Out-of-band channel compromise (someone reads the link) |
| T | Server rolls back or withholds records, wraps or the log | Clients refuse a lower HLC per record and a shorter log. Rotation is compare-and-swap. | Withholding (denial of service) is possible |
| T | Member forges an unshare or another member's write | Writer signature inside each record plus an admin reseal attestation. The server sets the owner, keeps `kind` and `scope` fixed, and allows owner-only kinds and deletes only for the owner or an admin. | — |
| S | Member redirects a camera's address to collect its password | `link` is owner-or-admin only (server and client). Clients ask before sending a password to a changed host. | A compromised sharer or admin |
| D | Server pretends a member was removed so the client wipes data | Clients wipe or convert only after a signed `remove` or their own `leave`. 403 and empty reads only pause. | Denial of service |
| E | Compromised admin takes over the family | Admins cannot remove or demote admins; every action is a visible signed log entry; no CK without being picked | It can remove members and read all non-credential settings |
| S | Stolen device plus server push a new identity for a member | Session revoke and identity epoch on device removal. A key change is "unverified" and gets no keys until an admin confirms the safety code. | An admin who confirms without comparing |
| D | Member floods the log or invites | 60 log entries per group per hour; 5 pending joiners; 20 open invites | Until the member is removed |
| E | Removed member keeps reading | RLS stops reads at once. GK rotates and all GK rows are re-sealed. Every CK they held is marked stale and hidden until the sharer re-keys it. | Anything they already saw, including passwords; secrets of a stale camera until the sharer's Peeper runs (already known to them anyway) |
| E | Member who is not a recipient reads a shared password | CK is not derivable from GK. RLS blocks the rows. | — |
| T | Malicious member turns alerts off or schedules PTZ moves | "Changed by" notices, Undo, schedules run only on the runner PC, the owner may lock (owner question 4) | The change takes effect until someone notices |
| D | Member floods writes | Per-user hourly limits, group quota, 100 rows per call | The group can fill up; the admin removes the member |
| S | Spoofed names (bidi, homoglyphs) | §3.6 sanitising, safety codes | Homoglyphs are only partly mitigated |
| I | Credentials leak through logs, MCP or crash reports | `SecretString` with redacting `Debug`. The secret mapper never touches the logger. A log-capture test pushes a known secret through push, pull and apply and asserts it is absent. MCP has no secret tool. | — |
| E | Lost device | ADR-0051 removal + session revoke + identity rotation + `key_change` that others must confirm | The ADR-0051 fork with server collusion. Credentials on the device stay readable to a thief who can unlock the Windows user (DPAPI). |
| I | Invite link leaks (chat backup, shoulder surfing) | Single use, 48 h, both sides compare a 6-digit join code, and the admin sees the joiner's name and fingerprint | An admin who approves without comparing the code |
| T | Vendor revokes or reassigns a camera | Tile state. No automatic deletion. HMAC matching is only a suggestion. | — |

## 9. Testing approach

- Crypto: known-answer tests for every label. Wrap and open round trips. Tampering any associated
  data field fails, including a field moved across a length boundary. A signature from a
  non-member key is ignored. Rotation re-seals, writer signatures still verify after it, and old
  keys no longer open new rows. A non-admin's reseal attestation and a member's CK wrap for
  someone else's camera are refused. The join code differs when any bound field differs.
- Protocol: a leaver cannot rotate; a `key_change` gets no wraps until `confirm_key`; a 403 or an
  empty group read never deletes local data; a signed `remove` does; an admin cannot remove an
  admin; a changed host triggers the password prompt.
- Merge: property tests that merging is commutative, associative and idempotent for every kind,
  and that delete versus edit resolves by clock.
- An in-memory fake directory for groups (like `cloud/mock_records.rs`) runs three users through
  invite, approve, edit, remove and leave. A simulation (like `records/sim_tests.rs`) adds random
  delays and server withholding.
- Secrets: the allow-list test (§3.5), a log-capture test, and a test that `Debug` output and
  snapshots of the UI state show no secret.
- UI: kittest for the Family page, the invite card, the approve row, the Share dialog and both
  warning cards.
- Server: pgTAP for every RLS policy (a non-member reads nothing, a non-recipient or a stale scope
  reads no `secret`, `anon` reads and executes nothing, nobody inserts directly), quotas and limits,
  compare-and-swap, the server-set owner, owner-only kinds and unshare, the kind and scope CHECKs,
  admin-only rotation, and the log role rules.

## 10. Crates and licences

| Crate | Use | Licence | In `Cargo.lock` |
|---|---|---|---|
| chacha20poly1305 | XChaCha20-Poly1305 envelopes and wraps | Apache-2.0 OR MIT | yes |
| x25519-dalek | identity DH, wraps | BSD-3-Clause | yes |
| curve25519-dalek | backend of the above | BSD-3-Clause | yes |
| ed25519-dalek | identity signatures | BSD-3-Clause | **no, new (owner gate)** |
| hkdf, hmac, sha2 | key derivation, invite MAC, match key, log hash | MIT OR Apache-2.0 | yes |
| subtle | constant-time MAC compare | BSD-3-Clause | yes |
| zeroize | wiping keys and secrets | Apache-2.0 OR MIT | yes |

The RustCrypto AEAD crates had a public NCC Group review (2020), and the dalek curve crates a
public Quarkslab review (2019). The owner gate in the plan confirms which versions those reviews
covered and accepts the gap for newer releases. All of these licences are already allowed in
`deny.toml`. When ed25519-dalek is added, `cargo deny check licenses` runs in that lane.
