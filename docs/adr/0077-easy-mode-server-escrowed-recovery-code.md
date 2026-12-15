# ADR-0077: Easy mode: server-escrowed recovery code for one-step sign-in

- Status: Accepted 2026-12-13 (owner decisions 1 to 4 below). The SQL and the client need a
  security review before release.
- Date: 2026-12-13
- Amends: ADR-0051 (the recovery code is "never stored" and the "Adding a device" pairing is the
  only way in), ADR-0066 (§3, when camera passwords may sync)
- Builds on: ADR-0051 (account keys, recovery code, pairing), ADR-0066 (synced secrets)
- Amended by [ADR-0081](0081-account-pull-all.md) (2026-12-14): an Easy account also syncs
  camera passwords, by default and with a warning line. Owner decision 2 in §1, the password
  switch rules in §4 and the Strict-only gate of §6 no longer apply.
- Amended by [ADR-0085](0085-peeper-account-is-the-only-sign-in.md) (Proposed 2026-12-16): Easy
  never syncs a vendor session, because the operator could then skip the vendor's SMS check.

## Context

The owner asked on 2026-12-13: "I want the user to just log in and be done, without the other
steps." Today a new device that signs in with Google is Locked. It must pair (ADR-0051): another
signed-in device has to be online, and both people compare a 16-character code. If no other
device is left, the user needs the recovery code from a paper copy. That is a lot of friction for
a home camera app.

The recovery code already unlocks the account key. It is a second recipient of the keyring
(ADR-0051, "Recovery code"). So if the server holds the code, a new device can read it after
sign-in and unlock itself. No other device is needed.

The cost is trust. ADR-0051 promised that the server never holds anything that opens the keyring.
With an escrowed code, that is no longer true for the accounts that choose it. This ADR records
that trade as a mode the user can see and change.

Facts from the code that shape the design:

- The recovery recipient has an id (`RecoveryRecipient.id`, a `u32`). It changes every time the
  code is replaced (ADR-0051: Remove device and **New recovery code** both rotate it).
- `recover(code)` unwraps the keyring from the recovery recipient and applies the ADR-0051
  adoption rules. A code for an old recipient does not open a newer one.
- Every table is in `peeper` or `peeper_private`. Clients reach data only through
  `SECURITY DEFINER` functions scoped to `auth.uid()`, with an empty `search_path` and rate limits
  (ADR-0051, "Row Level Security").

## Decision

### 1. Two modes

- **Easy.** The server holds the account's current recovery code in an escrow row. A new device
  unlocks right after Google sign-in. Nothing else is needed.
- **Strict.** There is no usable escrow row. A new device pairs, or the user types the recovery
  code. This keeps the ADR-0051 guarantee: the server never holds anything that opens the keyring.

Owner decisions (2026-12-13):

1. **Easy is the default for new accounts.** The first setup uploads the escrow right after it
   makes the account. If that upload worked, the app shows no recovery code and no "I saved it"
   step: the server holds the code, and the user can still ask for it under **New recovery code**.
   If that one upload fails, the account starts Strict: the code is shown once, as in ADR-0051,
   and the escrow status is `NotStored` so the UI can offer to try again. Remove device on an
   Easy account whose new code was stored shows no code either; an explicit **New recovery code**
   still shows it.
2. **Camera passwords sync only in Strict mode.** The ADR-0066 `secret` kind and its **Sync camera
   passwords** switch are to be available only to a Strict account (§6). Neither exists yet, so
   §6 is a requirement for the lane that builds them.
3. **Existing accounts stay Strict** until the user switches. No code path creates an escrow row
   for an account that already exists.
4. **The new-device alert is an in-app row only.** No push, no e-mail. It rides on the existing
   **Devices changed** row (ADR-0051, "In the app"), which is a convenience and not a security
   control.

The mode the UI shows comes from one fact: whether the escrow row holds the live recovery code.
The account is Easy only when the row's code derives the live recovery recipient (§5 rule 1). No
row, a stale row and a planted row all show Strict. The mode is never stored on its own. Because
the server controls the row, the UI mode is a hint. See §6 and "Consequences".

### 2. Server (`supabase/migrations/20261213000000_escrow.sql`)

- **Table `peeper_private.escrow`**, one row per user: the recovery code text, and a
  `generation`. RLS is on. No grant to `anon`, `authenticated` or `public`. The table is not in a
  schema the Data API exposes.
- **Three `SECURITY DEFINER` RPCs** in `peeper`: `put_escrow`, `read_escrow` and `delete_escrow`.
  Each sets `search_path` to empty, calls `peeper_private.require_uid()`, and acts only on the
  row of `auth.uid()`. `put_escrow` replaces the row. `read_escrow` returns one row or none.
  `delete_escrow` deletes the caller's row and treats a missing row as success.
- **Session check.** `read_escrow` and `put_escrow` also call
  `peeper_private.require_live_session`. It requires a live `auth.sessions` row for the session id
  in the caller's JWT, and raises `PT401` otherwise. An access token stays valid until it expires,
  even after its session is revoked. This check cuts a revoked device off from these two RPCs at
  once (see §5). It is the only session check: `delete_escrow` and every other RPC accept the
  token until it expires.
- **Input limits.** `escrow_data` is 1 to 1024 bytes (1 KiB). `generation` is 0 to 4294967295
  (`u32`). A call that breaks a limit fails with `PT400`. In `put_escrow` the order is shape
  (`PT400`), then session (`PT401`), then rate (`PT429`), so a refused call is not counted.
- **Rate limits** (through `peeper_private.take_rate`, per account, rolling hour, 20 each): three
  new kinds, `escrow_read`, `escrow_write` and `escrow_delete`. Each has its own budget. Reads do
  not use up the `recovery` budget of `read_recovery` (ADR-0051), so signing in on many devices
  does not block pairing. `escrow_delete` is separate from `escrow_write` so that put spam cannot
  block a switch to Strict.
- **Validity.** A row is valid only while its `generation` equals the id of the live
  `RecoveryRecipient`. The server does not check this. Every client does, before it uses the
  row (§3).

### 3. A Locked device: one attempt, then pairing

When the key step finds the device Locked and the build has escrow:

1. Read the escrow row (one `escrow_read`).
2. Read the live recovery row (`read_recovery`, in `current_generation`) and compare its
   recipient id with the row's `generation`. A different id means the row is stale. A Locked
   device may read this row: `read_recovery` needs a signed-in user, not a key.
3. Call `recover(code)` once. It reads the recovery row again (a second `read_recovery`) and runs
   one Argon2id.
4. If every step succeeds, the device is Ready.

One attempt therefore costs 1 of the 20 `escrow_read` and 2 of the 20 `recovery` reads per hour.

Any failure ends the escrow attempt: no row, a stale generation, a row that does not parse as a
recovery code, a code that does not open the recipient, a network error, or a rate limit. The
device then calls `request_approval` once and shows the pairing code, as before.

There is no retry loop and no second escrow read in the same step. A denied pairing request
returns the device to Locked, and the next key step makes one more attempt. A failed attempt does
not change the account. A wrong or planted code fails in `recover` and changes nothing.

### 4. Switching modes

Both switches make a new recovery code with the existing rotation. The code in use cannot be read
back on a Ready device (ADR-0051: it is never kept), so the switch cannot upload "the current
code".

- **Strict to Easy.** First end the other sessions (`POST /auth/v1/logout?scope=others`). If that
  fails, the switch stops with nothing changed. Then rotate, then upload the new code with the new
  recipient id as the generation. The revoke comes first because a device removed while the
  account was Strict still holds a session, and it could read the new code. If the rotation fails
  after the revoke, the account is as it was, but the other devices are already signed out. If the
  upload fails, the user still gets the new code (the old one no longer works) and the account
  stays Strict. The UI offers to try again. Every other device must sign in again with Google.
- **Easy to Strict.** Delete the row first, then rotate. The new code never leaves the device. If
  the delete fails, nothing has changed. If the rotation fails after the delete, the call returns
  a "rotation pending" error and the UI retries. Until the rotation lands, the **old** code is
  still valid and the server may have kept a copy, so the account is not Strict yet. The UI must
  say so. If the app closes before the retry, the user switches to Strict again: the delete is a
  no-op and the rotation runs.
- When the `secret` kind exists, switching to Easy must turn **Sync camera passwords** off first,
  with the turn-off steps of ADR-0066 §3 (tombstones, and members delete their copies), because
  Easy is not allowed to carry them (decision 2). The code of this lane does not do that: there
  is nothing to turn off yet (§6).

### 5. After a rotation on an Easy account

Remove device and **New recovery code** rotate the recovery code, so the row goes stale. The
client re-uploads the new code. Three rules keep this safe:

1. **Prove the row first.** Before it rotates, the client reads the row and checks that the stored
   code opens the live recovery recipient (one `escrow_read`, one `recovery` read and one
   Argon2id). Only then does it count the account as Easy and re-upload after the rotation. If
   the row is missing, the account is Strict and nothing is uploaded. If the row is junk, planted
   or stale, the client deletes it and uploads nothing. So a planted row never turns a Strict
   account into an Easy one.
2. **Revoke the other sessions before the rotation (Remove device on an Easy account, and the
   switch to Easy).** The client calls `POST /auth/v1/logout?scope=others`. For Remove this runs
   only when the row checks valid, and it ends all other sessions, not only the removed device's.
   New recovery code does not revoke. The removed device holds a session of the same account.
   Without the revoke it could read the new code and unlock again. With it, the session check in
   §2 refuses its `read_escrow` and `put_escrow`. The revoke does not cut it off from other RPCs:
   they accept its access token until that expires. If the revoke fails, the rotation still runs
   but the new code is not uploaded, the stale row is deleted on a best-effort basis, and the
   account ends up Strict. The UI says so.
3. **No self-healing.** A Ready device does not repair a stale row later. If the re-upload fails,
   the row is stale, so a new device fails the generation check in §3 and pairs. The user can
   switch to Easy again to put a fresh row in place.

ADR-0051's removal never signed other devices out. On an Easy account, Remove now does, and so
does the switch to Easy: the user signs in again with Google on every other device. Remove on a
Strict account is unchanged. ADR-0066 §2 ("Device loss") asks for a session revoke on removal for
all accounts. This ADR does not build that.

### 6. The camera-password gate (requirement for a later lane)

Superseded by [ADR-0081](0081-account-pull-all.md): the gate is the device-local **Sync camera
passwords** flag, on by default for Easy and Strict. The rules below are kept as history.

The ADR-0066 `secret` kind and its **Sync camera passwords** switch do not exist yet (ADR-0066
says there is no `secret` kind). The lane that builds them must follow these rules:

- A `secret` may be written, shared or applied only while the account is Strict.
- The gate must rest on local, authenticated state, never on `mode()`. The server controls the
  escrow row, so a server that hides the row would make an Easy account look Strict, and the
  secrets would then sync to a store whose key the server can open.
- The local state is a fact this device records itself when it switches to Strict (or sets up a
  build without escrow, which is Strict). Other devices learn it only through the authenticated
  account keyring, never from the directory's answer. The exact carrier for other devices is
  chosen when the `secret` kind is built. It must be covered by the keyring's authentication, so
  the server cannot flip it.
- If the local state is missing or cannot be checked, the answer is "not Strict": no secret syncs.
- Switching to Easy turns the switch off first (§4).

The L3 UI lane (2026-12-13) adds the local part: `sync_mode::secret_sync_allowed(store, account)`.
It reads only the local store, never `mode()` or a server answer.

- The flag is bound to the account, not to the device. It holds a hash of the signed-in email,
  not the account key, because the public key rotates on every recovery rotation. A flag made
  for another account reads as "not Strict".
- Only this device writes it, and only when a switch to Strict finishes. The write checks that no
  sign-out happened since the switch began (one session counter, checked and written under one
  lock), so a sign-out during a switch leaves the gate closed. The Sign out button is also
  disabled while a key action runs.
- The server may only clear it: a mode read that says Easy deletes the flag. A server that hides
  the row can make the gate close, never open.
- Sign-out, forgetting this PC and the removal of all local data delete it.

Still open for the `secret` lane:

- Existing Strict accounts, newly paired devices and devices that unlocked with the recovery code
  have no flag, so the gate stays closed for them. The lane needs a one-time "confirm Strict on
  this PC" path. It must check the mode with the account's own authenticated state, not only
  `mode()`.
- A switch to Easy must delete or re-key the secrets already synced. Turning the sync switch off
  is not enough: the server could still open the old ciphertext once it holds the recovery code.

### 7. The UI mode and its cost

`mode()` runs the same check as §5 rule 1. It makes one `escrow_read` and one `recovery` read,
each 1 of the 20 per hour, and one Argon2id when the row parses and carries the live generation.
The UI therefore caches the result per sign-in and refreshes it after a mode change, a sign-in or
a rotation. It does not poll.

### 8. Logging

The client logs INFO and WARN lines for each escrow read, put, delete and `recover` outcome, and
for pairing requests. A line never holds the code, a key or the row bytes. The code is never
written to the state file or a log. Our own copies are `Zeroizing` or wiped on drop: the row
bytes, the `put_escrow` body and the response body in the directory. The shared `ApiRequest` and
`ApiResponse` types hold plain `String`s, and so does the clone that `Sessions::authed` makes for
its retry. A copy of the code can stay in memory there until it is freed.

## Consequences

Good:

- A new device needs only Google sign-in. No second device, no code comparison, no paper copy.
- Losing every device no longer loses the data for an Easy account.
- Strict keeps the ADR-0051 guarantee, and existing accounts keep it without doing anything.

Bad, and accepted by the owner:

- **In Easy mode the server operator can unlock the account key.** So can anyone who holds the
  user's Google account, or a stolen session, within the rate limits. The recovery code opens
  the keyring, and the keyring opens every synced record. The user accepts this for the
  convenience. The rate limits bound abuse of the API. They do not stop a holder of a valid
  session who reads the row once.
- **The server can fake Strict.** It can hide the row, so the UI shows Strict while the code is
  still known to the server (for example from a backup). That is why the secrets gate in §6
  must rest on local state and not on `mode()`. The UI shows the mode as a hint, not a guarantee.
- **The server can plant a row.** A junk or planted row cannot unlock anything: `recover` fails
  and the device pairs. A planted row shows as Strict, the client deletes it, and nothing is
  uploaded because of it (§5 rule 1).
- **The server can replay an old row.** An old row has an old generation, so the client refuses
  it. Even if it were used, an old code opens only an old recipient, which every device refuses
  as `Rollback` (ADR-0051).
- **Any session of the account can delete the row.** That only moves the account towards Strict,
  so the worst case is lost convenience.
- **Between a removal and the session revoke** the removed device can still call the escrow
  RPCs. The revoke runs before the rotation, so in that window the row holds the code from before
  the removal. That is harmless: the device already holds those keys. It cannot read the new
  code, because the new code is uploaded only after the rotation, which follows the revoke.
- **The revoke is narrow.** It makes escrow reads and puts fail for the revoked session. The
  removed device's access token still works for other RPCs until it expires.
- **Remove on an Easy account, and the switch to Easy, sign the user out of every other
  device.** Each one signs in again with Google. ADR-0051's removal never did this. It is the
  price of keeping a removed device away from the new code.
- **Ready devices do not heal a stale row** (§5 rule 3). A new device falls back to pairing.
- **A pending Strict switch is not Strict** (§4). The old code stays valid until the rotation
  lands.
- A build without escrow (no sync URL, or the feature off) behaves as Strict everywhere.

## Alternatives rejected

- **Passkeys or WebAuthn PRF to wrap the recovery code.** It would keep the server blind, but
  platform support is uneven: PRF is not available everywhere, and a sideloaded iOS app cannot
  use associated domains (ADR-0051). It cannot be the default path for all three platforms.
- **A key derived from a password.** The server stays blind, but it adds a step and a secret
  the user must remember. The owner asked for no extra step.
- **Always pair (the current behaviour).** It keeps the server blind, and it is what Strict
  still does. As the only path it is the friction the owner wants removed, and it fails when no
  other device is left.

## Implementation notes

- Code: `src/camdeck-app/src/sync_escrow.rs` (escrow rows, the one-attempt unlock, the rotation
  checks), `src/camdeck-app/src/sync_keys.rs` (the Locked branch, first setup, the mode API) and
  the directory and mock under `src/camdeck-app/src/cloud/`. `cloud/auth.rs` has `logout_others`,
  which counts only a 2xx answer, and `cloud/session.rs` has `sign_out_others` on top of it.
  `camdeck-sync` crypto does not change.
- Migration: besides the table and the three RPCs, it adds the three rate kinds and
  `peeper_private.require_live_session`. That function is `SECURITY DEFINER` and reads
  `auth.sessions`. Deploy check: the function's owner needs `SELECT` on `auth.sessions`. Without
  it the function errors, `read_escrow` and `put_escrow` refuse every call, and new devices pair
  instead. It fails closed.
- Mode API for the UI: `mode()`, and `set_mode(Strict | Easy)` as in §4.
- Tests run against the mock directory with fake credentials: Locked to Ready through escrow;
  stale row falls back to pairing; a missing or failed read falls back to pairing; a wrong code
  changes nothing; Strict deletes the row before it rotates; an existing account is never
  escrowed; a planted row never upgrades a Strict account; Remove on an Easy account and the
  switch to Easy end the other sessions first, and a failed revoke leaves the account Strict.
- No test and no agent calls the real Supabase project. The migration is applied only after the
  SQL review and the owner's OK.
