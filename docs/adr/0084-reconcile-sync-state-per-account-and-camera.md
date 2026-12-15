# ADR-0084: Reconcile sync state per account and camera

- Status: Accepted 2026-12-15 (owner decisions (a) to (i) below)
- Date: 2026-12-15
- Amends: [ADR-0083](0083-sync-cloud-bridge-sign-ins.md) (capture only at sign-in becomes a
  reconcile of the full local state; the "never synced" list loses `device-key/…`),
  [ADR-0081](0081-account-pull-all.md) (Easy gate for secrets, see decision (i)),
  [ADR-0063](0063-record-sync.md) (`bridge_account` gets a producer),
  [ADR-0051](0051-account-and-e2e-sync.md) (device verification codes sync again, under the
  `sync_passwords` switch)
- Amended by [ADR-0085](0085-peeper-account-is-the-only-sign-in.md) (Proposed 2026-12-16): on a
  Strict account with session sync on, the decision (e) EZVIZ banner is not needed and the test-plan
  allow-list gains the session fields. Until it is Accepted, both hold as written.
- Builds on: ADR-0063 (record sync), ADR-0066 (`secret` kind), ADR-0077 (Easy and Strict),
  ADR-0081, ADR-0083
- Acceptance: [CRITICAL.md](../CRITICAL.md), "Signing in with the Peeper account on another
  device opens every camera, with no exception."

## Context

The same user-visible bug, "I signed in on another device and my cameras are not there", was
fixed and came back at least four times in eight days (versions 0.5.31 to 0.5.54). Each fix
patched one capture or replay path:

1. cameras and preferences as sealed records (ADR-0063);
2. a build that shipped without the sync service, then one-step sign-in on a new PC (ADR-0077);
3. messages that say when a password is needed;
4. LAN camera passwords as `secret` records (ADR-0081);
5. bridge sign-ins captured at login and replayed once on a new device (ADR-0083).

Each fix was checked with tests that build their own input, or with a fresh state. None started
from an account that was signed in before the feature existed, and none was run on a second
real device.

The root cause is the account and credential layer, not the sync engine. The engine (crypto,
key ring, merge, escrow, Easy and Strict) is sound and does not care what kind a record has. The
layer that feeds it has these faults:

- **Capture at the event, no reconcile.** A sign-in's fields are saved only when a typed submit
  reaches `LoginStep::Complete` while `sync_passwords` is on. A session that existed before, and
  holds only vendor tokens, never entered sync: the host pushed nothing, every round.
- **No single owner of the account list.** The account list is copied into memory at start; bridges
  write the config file directly; push reads the copy, replay reads the disk, and the save path
  patches the copy.
- **Change detection covers cameras and preferences only.** A credential change waits for the
  next timed round.
- **No per-item status.** A skipped item is a log line. Cloud cameras pulled to a new device keep
  `needs_secret` forever, and a missing sign-in shows only "Camera offline".
- **The account entity was deferred and never built.** `bridge_account` exists as a record kind
  with no producer, so a second device cannot know which accounts exist.
- **The pulled sign-in list lives in memory only,** is capped at four entries per bridge and
  silently drops the rest.

A second code review reached the same list, and added that `SyncKeys::secret_sync_allowed` is
defined but has no call site in production.

The limits stay: vendor tokens never sync (ADR-0051), refresh-token sync is rejected (ADR-0083),
end-to-end encryption and Easy and Strict do not change, and the field allow-list of ADR-0083
stays in one place.

## Decision

### Owner decisions (2026-12-15)

**(a) Keep the engine, rebuild the account layer.** The sync engine stays as it is. The account
layer is rebuilt in slices S1 to S5 (see (h)). Stopping after S2 is a valid fallback: S1 and S2
are the smallest change that repairs the host.

**(b) Invariants.**

1. There is exactly one list of cloud accounts: the config file, reached through the account
   store. Push, replay and status all read it from there. No copy of that state is pushed.
2. A sign-in session that has only vendor tokens always shows a "not yet synced" state to the
   user. It is never silent.
3. Every camera and every account has a visible per-item status: **Synced**, **NeedsPassword**
   (LAN only), **NeedsSignIn** (names the account), **NeedsCode**, **NotShared** (the switch is
   off) or **Unsupported** (with the reason).
4. A credential or account change triggers a sync soon, not at the next timed round. The change
   digest covers credentials and sign-ins, not only cameras and preferences.
5. The pulled sign-in list is saved to disk and is never silently truncated. A restart between
   pull and replay loses nothing. Overflow is shown, and a retry is an explicit button, not a
   loop.
6. `needs_secret` applies to LAN cameras only. A pulled cloud camera never gets it.

**(c) EZVIZ device keys now sync.** The verification codes of encrypted EZVIZ cameras (the
`device-key/<device id with ':' replaced by '/'>` entries) sync as `secret` records. They use the
same end-to-end encrypted path and the same **Sync camera passwords** (`sync_passwords`) switch
as LAN passwords and sign-ins. This changes the earlier proposal to keep them per device. The
exact allow-list of ADR-0083 now includes `device-key/*`, one entry per device. Vendor tokens,
SMS codes, CAPTCHA answers, `featureCode` and `apiDomain` still never sync.

**(d) The `bridge_account` record.** A new record `{schema: 1, bridge, account_id, label}`. The
label is the full account name; it sits inside the encrypted envelope and holds no credential
and no token. The camera payload gains an optional `account` link (a serde default, so older
builds skip it). A device that pulls them creates an account entry with no credentials and lists
a **Sign in** action with the account name filled in.

**(e) Sessions that exist today.**

- **Imou:** a silent backfill. On the first reconcile with `sync_passwords` on, the `appId` and
  `appSecret` already stored for the account are copied into the sign-in references, through the
  same allow-list filter.
- **EZVIZ:** one user step, because the password was never kept. The host shows a banner, always,
  while an EZVIZ account has no synced sign-in: "Sign in again once so your other devices get
  this account." It has a **Later** button; the banner returns at the next start. It goes away
  when the user signs in again, and that sign-in goes through the existing capture.
- A new terminal may still ask for an SMS code or a CAPTCHA on the second device. That is
  **NeedsCode**, shown with the account name.

**(f) Mobile is out of scope for this wave.** The Android and iOS apps have no account and no sync.

**(g) LAN cameras across networks need Tailscale or a VPN.** Peeper provides no relay. This is a
scope statement, not a gap: a LAN camera on another network is shown as reachable only through
that path.

**(h) Slices and file ownership.** Slices touch disjoint files, so they can be built in
parallel. Paths are under `src/camdeck-app/src/`.

| Slice | Content | Files |
| --- | --- | --- |
| S1 | Push from the disk account list; credential changes call a sync soon | `composition/records.rs`, `record_sync/runner.rs`, `composition/mod.rs` |
| S2 | Imou silent backfill; EZVIZ host banner | `composition/bridge_login.rs`, `record_sync/bridge_login_store.rs`, i18n |
| S3 | `bridge_account` record, camera `account` link, `device-key/*` secrets | `record_sync/mapper.rs`, new `record_sync/bridge_account.rs`, `record_sync/secret_store.rs` |
| S4 | Inventory status per camera and account, status UI, `needs_secret` for LAN only | `ui/sync_settings/*`, `ui/bridges/model.rs`, the tile hint, the `needs_secret` rule in the mapper and `apply.rs` (after S3, same mapper file) |
| S5 | Persisted pulled list, replay retry and overflow, the Easy gate (see (i)) | `record_sync/bridge_login.rs`, `ui/bridges/replay.rs`, `sync_keys` |

**(i) The Easy-mode secret gate.** `SyncKeys::secret_sync_allowed` is a helper with no call site
in production. ADR-0081 decided that an Easy account syncs passwords by default, with one
warning line; the helper still encodes the older Strict-only rule. In S5 the helper is removed,
or kept only with a comment that says it is not part of the push or pull path. Either way
`sync_passwords` is the one gate, for Easy and Strict.

### What the user sees

- **Host:** Settings > Peeper account lists every account and camera with its status. A one-line
  banner shows for an EZVIZ account with no synced sign-in (decision (e)).
- **Second device:** the account rows show **NeedsSignIn** with the account name and a
  prefilled **Sign in**. A cloud tile names the account and the step instead of "Camera
  offline". The Settings count of cameras that wait for a password counts LAN cameras only.

## Note 2026-12-16: a shell account is not signed in

An account created by decision (d) is listed but has no `credential_refs`: it is a shell, and it is
not signed in on this device. The [ADR-0083](0083-sync-cloud-bridge-sign-ins.md) replay signs it in
from the pulled sign-in values; see its amendment of the same date.

## Consequences

- The owner's failure is fixed by construction: nothing depends on the order in which a session
  was created and sync was installed.
- Every account and camera has a status, so a gap is visible on the item it affects.
- One new record kind producer, one optional camera field and a status model in the UI. No
  change to the server (it checks only the length of a kind name) and none to the crypto.
- Older builds must skip the unknown record kind and the unknown camera field. A test confirms it.
- Device verification codes now leave the device, sealed. On an Easy account the sync operator
  could read them, as for camera passwords and vendor sign-ins. The switch text says so.
- EZVIZ stays one user step per pre-existing account, and an SMS code or CAPTCHA can still be
  asked on a new device.
- Migration has no bulk rewrite. The first reconcile after the upgrade backfills Imou, creates
  the `bridge_account` rows and raises NeedsSignIn on EZVIZ accounts with no sign-in fields.
  Camera records gain `account` on the next push from the host. A stuck `needs_secret` on a cloud
  camera clears in the next round.

## Test plan

Each scenario is run on real devices: the host PC and a second Windows device. The release gate
([ADR-0080](0080-release-gate-clean-install-and-live-sync.md)) holds the real-path version of
scenarios 1 and 2. Unit and mock tests also cover the allow-list (no `sessionId`,
`refreshSessionId`, `accessToken`, `tokenExpiresAt`, `featureCode`, `apiDomain`, SMS or CAPTCHA
code in any sealed payload; `device-key/*` allowed) and the skip of unknown records by an older
build.

1. **Old state.** The host is signed in to EZVIZ from an earlier version (tokens only). Upgrade.
   The second device lists every camera and account, each with a status. After one sign-in on
   the host, every camera plays on the second device.
2. **Live sign-in.** A new sign-in on the host reaches the sync service within about 10
   seconds, with no restart. The second device shows the account.
3. **Old Imou session.** An Imou account from an earlier version arrives on the second device
   with no user action, and its cameras play.
4. **Restart between pull and replay.** Restart the second device after the pull and before the
   replay. The replay still completes.
5. **EZVIZ SMS code.** The vendor asks for an SMS code on the second device. The prompt names
   the account; after the code, the cameras play. Encrypted cameras open with the synced
   device key and no second code.
6. **LAN and NotShared.** A LAN camera plays over Tailscale. With the switch off, it shows
   **NotShared**. No cloud camera shows a stuck `needs_secret`.

## Alternatives rejected

- **A full rebuild, engine included.** The engine is not at fault, and a rebuild would put the
  crypto and merge code back at risk for no gain (decision (a)).
- **Small patches only** (a host notice, push from disk, an Imou backfill). They repair the
  host and leave the second device blind: no account list, no "needs sign-in", a stuck
  `needs_secret`. They are also what was done four times. They are kept as the first two slices.
- **Sync the vendor tokens instead of asking for a sign-in.** Rejected in ADR-0083 and
  unchanged.
- **Keep device keys per device** (the first proposal). Every encrypted EZVIZ camera would ask for
  its code again on each device, which breaks "every camera, no exception" (decision (c)).
- **A masked account name on the wire.** The label is inside the encrypted envelope, and a
  masked name would not let the second device prefill **Sign in** (decision (d)).
