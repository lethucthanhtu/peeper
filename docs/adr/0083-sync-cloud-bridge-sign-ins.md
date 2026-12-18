# ADR-0083: Sync cloud bridge sign-ins to the user's own devices

- Status: Accepted 2026-12-15 (owner decisions 1 to 4 below)
- Date: 2026-12-15
- Amends: [ADR-0066](0066-family-share-and-credential-sync.md) (§3 "What it never holds" and §5,
  vendor account passwords and the Imou appId/appSecret now sync to the user's own devices),
  [ADR-0063](0063-record-sync.md) ("What never syncs": bridge credentials),
  [ADR-0081](0081-account-pull-all.md) (slice "Bridge" and the open risk)
- Amended by [ADR-0084](0084-reconcile-sync-state-per-account-and-camera.md) (2026-12-15): sign-ins
  are reconciled from the full local state, not only captured at sign-in; `device-key/…` entries
  now sync under the same switch; a `bridge_account` record and per-item status are added.
- Amended by [ADR-0085](0085-peeper-account-is-the-only-sign-in.md) (Proposed 2026-12-16): the
  rejection of vendor session sync is reopened for Strict accounts, after a vendor proof and
  behind a `session_sync` switch, and a vendor sign-out would reach the other devices (decision
  4). Until it is Accepted, "Never synced" holds as written.
- Builds on: ADR-0063 (record sync), ADR-0066 (`secret` kind), ADR-0077 (Easy and Strict),
  ADR-0081 (account pull-all, `sync_passwords`)

## Context

A second device that signs in to the Peeper account gets the cameras and the camera passwords
(ADR-0081), but it shows "Cloud accounts 0" and its EZVIZ and Imou cameras are Offline. Only the
`camera`, `prefs` and LAN `secret` records sync. ADR-0081 left the bridge credentials to their own
slice.

What exists:
- Bridge credentials live only in the OS secret store, as `bridge/<bridge>/<account>/<name>`. The
  account list is `BridgeConfig.accounts` (`AccountMeta`), behind `BridgeAccountStore`.
- EZVIZ stores a session: `sessionId`, `refreshSessionId`, `apiDomain` and `featureCode`, never the
  password. The refresh id rotates on every refresh, and `featureCode` is the identity of one
  install.
- Imou stores `appId`, `appSecret`, `accessToken`, `apiDomain` and `tokenExpiresAt`. A new session
  needs only `appId` and `appSecret`.

Syncing the vendor tokens is rejected: two devices with one EZVIZ session would log each other out
on each refresh, and a copied `featureCode` would clone the install identity. A device needs its
own sign-in, so what syncs is what the user typed to sign in.

## Decision

### Owner decisions (2026-12-15)

1. **One switch.** Bridge sign-ins sync under the existing **Sync camera passwords**
   switch (`[sync] sync_passwords`), for Easy and Strict. There is no separate "Sync cloud accounts"
   switch.
2. **One automatic sign-in, then the dialog.** A new device signs in once by itself. When the
   vendor asks for an SMS code or a CAPTCHA, the bridges dialog opens with a banner. There is no
   retry loop.
3. **Delete synced data** removes the synced sign-ins from this device, but keeps vendor sessions
   that are already signed in.
4. **Vendor sign-out is local only.** Signing out of an EZVIZ or Imou account on one device does not
   sign it out on the others.

### The record

- The existing `secret` kind gets a new sub-kind, `SecretKind::BridgeLogin`. Payload:
  `{schema: 1, kind, bridge, account, label, salt, fields}`, where `fields` maps a field name to a
  `SecretValue`. The local id is `bridge-login:<bridge>:<account_id>`. Account scope only: it is
  sealed under the account keyring and never written in a family share scope.
- **Allowed fields** (exact allow-list): EZVIZ `account`, `password`, `region`; Imou `appId`,
  `appSecret`.
- **Never synced:** SMS codes, CAPTCHA answers, `sessionId`, `refreshSessionId`, `accessToken`,
  `tokenExpiresAt`, `featureCode`, `apiDomain` and `device-key/…` entries. The mapper drops any
  other field.
- Older builds skip the unknown sub-kind when they decode, so they neither fail nor apply it.

### Capture and push

- When a bridge sign-in reaches `LoginStep::Complete`, and only when `sync_passwords` is on, the app
  keeps the first-step fields of that sign-in and writes them to local references
  `bridge-login/<bridge>/<account>/<field>`. Fields from later steps (codes) are never kept. The
  bridge protocol does not change.
- A round pushes these references next to the LAN passwords. The mapper allow-list accepts
  `bridge-login/…` in addition to `lan/…` and `device-key/…`; `bridge/…` (vendor tokens) is still
  refused.

### Apply on a new device

- A pulled record writes its fields to the local `bridge-login/…` references.
- When no account with credentials exists for that bridge and account, the app turns the bridge on
  if it is off, starts a sign-in and submits the pulled fields once. An account listed without
  `credential_refs` (a shell written by ADR-0084 pulls) is not signed in. On `Complete` the bridge
  host stores the account and its own tokens, as for a typed sign-in.
- When the vendor asks for an SMS code or a CAPTCHA, the bridges dialog opens with a banner. After
  one failure the app stops and shows a **Sign in** button with the fields filled in.

### Switch, Easy and Strict

- `sync_passwords` gates push and apply. The switch text and its warning now name cloud accounts
  too.
- Easy and Strict keep their keys; ADR-0077 §6 stays superseded by ADR-0081. On an Easy account the
  sync operator could read synced vendor passwords, which reach more than one camera. The switch
  text says so. Moving an account from Strict to Easy makes vendor passwords that already synced
  readable by the operator; that dialog says so.

### Delete and rotation

- Sign-out of Peeper keeps pulled data (ADR-0081). **Delete synced data** also deletes the synced
  `bridge-login/…` references; vendor sessions already signed in stay.
- **Remove device** and **New recovery code** re-seal the rows, as for camera passwords. A pulled
  delete is ignored, and `secret` rows are not tombstoned.
- A changed vendor password reaches the other devices on the next sign-in on any device (last
  writer wins per bridge and account). Vendor sign-out deletes the local references on that device
  only.

## Threat model

- **Logs:** values are never logged, only the step and a reason code. Replayed values are added to
  the bridge redactor.
- **Debug output:** `SecretValue` is zeroized on drop and prints `[REDACTED]`.
- **Crash dumps:** plaintext exists only in memory during push, apply and the one replay.
- **MCP:** no tool reads `bridge-login/…` or a pending sign-in.
- **Conflicts:** last writer wins per bridge and account. A stale device may overwrite a newer
  password; the next sign-in then fails visibly and the user types it again.
- **Easy:** the operator could read vendor passwords (see above).

## Consequences

- A new device signs in to EZVIZ and Imou by itself, unless the vendor asks for a code.
- Each device keeps its own vendor session, so devices do not log each other out.
- Vendor passwords and the Imou appSecret now leave the device, sealed. On an Easy account the
  blast radius is larger than for camera passwords.
- Family share still never shares vendor accounts or their passwords.

## Open risks

- **EZVIZ** may ask for an SMS code or a CAPTCHA on a new device. The automatic sign-in then falls
  back to the dialog (decision 2). Not yet tested with a real account.
- **Imou:** it is not verified whether a token issued to a second device cancels the first
  device's token. If it does, the app adds a "this device only" note. The two-device check in
  [testing.md](../testing.md#bridge-sign-in-sync-on-two-devices) covers it.

## Alternatives rejected

- **Sync vendor tokens.** Devices would log each other out and share one install identity.
- **A separate "Sync cloud accounts" switch.** One more choice for the same risk (decision 1).
- **Never sign in automatically, only a prefilled Sign in button.** Defeats "sign in once and
  everything is there" (decision 2).
- **Delete synced data also signs vendor accounts out.** Surprising; a working camera would stop
  (decision 3).
- **Vendor sign-out on one device removes the account from all devices.** A sync of deletes for
  `secret` rows does not exist and is not wanted (decision 4).

## Amendment 2026-12-16: shell accounts, one-time reset, enable and logging

- **Signed in means credentials.** An account counts as signed in on this device only when it is
  listed with non-empty `credential_refs` (`record_sync::bridge_login::signed_in_here`). The replay
  runs for an account that is absent or is a shell. Before, "an `AccountMeta` exists" counted as
  signed in, so the entry was marked `done` and pulled EZVIZ and Imou cameras stayed locked
  (`needs_secret`). `Stage::Done` now means "signed in here with credentials".
- **One-time reset.** `bridge-replay.json` has a `shells_checked` flag. On the first round after
  the update, `done` entries whose account has no credentials but whose pulled sign-in values are in
  the credential store go back to `waiting`, within the cap of four per bridge. A device already on
  0.5.55 signs in once with no manual step. It runs once per data folder, so a later sign-out is not
  undone. An account signed out before the update while its pulled values stayed in the store is
  signed in once more. A store that cannot be read leaves the reset for the next round. A `tried`
  entry is never retried: one submit only.
- **Enable first.** When the bridge is enabled in settings but has no running provider, the replay
  sends one enable (which starts it) and waits a round. With still no provider, it stops and opens
  the bridges dialog.
- **Logging.** Each replay step logs at info level: planned, enable, login start, submit sent,
  settled ok, settled error (with the bridge's error code only). One warning per bridge and run
  says that a pulled sign-in is stored but no replay is planned. The lines hold names, bridge ids
  and counts only, never values.

## Amendment 2026-12-16 (2): a replay survives a restart, no cap, honest states

This changes owner decision 2 for passing faults only: a sign-in that never reached the vendor
(offline, timeout, rate limit, bridge not ready, or the app closed during it) is tried again.
Refused values and every other failure still stop after one submit, so a vendor never sees the
same wrong password twice.

- **Found again after a restart.** A pull is acknowledged before its sign-in runs, and the list of
  pulled sign-ins is kept in memory only. Each round therefore also lists every shell account (no
  `credential_refs`, in the state or in `config.toml`) whose pulled values are in the credential
  store, and adds it to `bridge-replay.json` as `waiting`. A local sign-out removes those values,
  so it is not undone.
- **No cap.** The cap of four sign-ins per bridge is gone: no pulled account is left out. One
  sign-in per bridge runs at a time, and a pulled sign-in only runs for an account listed on the
  device, with values in the store.
- **Stages.** `waiting`, `enabling`, `in_progress` (with its start time), `failed` (with the time
  the next try is due), `needs_code`, `tried` (gave up) and `done`. `tried` keeps its old name, so
  a ledger written by 0.5.56 or older loads as "gave up". An entry also counts its failed tries.
- **Tries.** At most three. After a passing fault the next try waits 5 minutes, then 10. A
  sign-in left `in_progress` that no job of this run holds, or that ran past 10 minutes, counts as
  one failed try that is due at once. After the last try the bridges dialog opens with the values
  filled in. The owner accepted this limit on 2026-12-18.
- **Only a code request waits for a code.** Settings shows "enter the code" only for
  `needs_code`. A failed try shows the account as not signed in.
- **Log redaction.** Each pulled value except the region goes to the bridge's log redactor before
  it is sent.
- **Delete synced data** also removes the camera verification codes pulled from other devices
  (ADR-0084). The credential store lists their camera ids under `sync/pulled-device-keys`; codes
  typed on this device stay. A pulled code is stored only for a camera listed on this device whose
  account (the linked one, or else any account of its bridge) is listed too.
  The list is saved before the code, so no pulled code is stored without it.
- **Limits.** A pulled sign-in for an account not listed here waits until the account arrives;
  its values are then found in the store. Codes pulled by 0.5.56 or older are not in the list,
  so Delete synced data leaves them. A code typed here for a camera whose code was also pulled is
  removed with the pulled ones. A 0.5.56 `tried` entry that was waiting for a code now shows the
  account as not signed in. A downgrade to 0.5.56 cannot read the new stages and stops replay.
