# Sync backend API (Supabase)

The account and sync backend of ADR-0051 runs on Supabase: Supabase Auth (Google sign-in only)
and Postgres behind PostgREST. The schema is in `supabase/migrations/`; this page is the contract
between that schema and the desktop client in `src/camdeck-app/src/cloud/`.

The server only ever sees public keys, pairing commitments, wrapped (encrypted) key bundles and
encrypted record envelopes. It is trusted for availability and for the device list, never for the
confidentiality or integrity of keys (see ADR-0051).

## Requests

Every call goes to `https://<project-ref>.supabase.co` with:

- `apikey: <anon key>` (public; it only identifies the project),
- `Authorization: Bearer <access token>` (the signed-in user's JWT),
- `Content-Type: application/json` and `Accept: application/json`,
- on `/rest/v1/...` only: `Accept-Profile: peeper` on reads and `Content-Profile: peeper` on RPC
  calls. Every table and function lives in schema `peeper` (helpers in `peeper_private`, which is
  not exposed), so the project may also serve other apps. The `/auth/v1/...` calls carry no
  profile header.

`bytea` values travel as PostgREST hex text: `"\\x0a1b..."` in JSON (a backslash, `x`, then lower
case hex). Device ids are UUIDs in their lower case text form.

## Reads (PostgREST, `GET /rest/v1/...`)

Row level security limits every row to `user_id = auth.uid()`.

| Read | Request | Answer |
|---|---|---|
| Epoch | `account_epoch?select=epoch` | `[]` (epoch 0) or `[{"epoch": 3}]` |
| Devices | `devices?select=device_id,name,public_key&order=created_at.asc` | rows |
| Wrap of a device | `wrapped_keyrings?select=wrapped&device_id=eq.<uuid>` | `[]` or one row |
| Pending pairings | `approval_requests?select=device_id,name,public_key,commitment,approver_id,approver_key,approver_nonce,revealed_nonce&order=created_at.asc` | live rows only (the policy hides expired ones) |
| Record kinds | `records?select=kind&deleted=eq.false` | rows, for the sign-in preview |
| Records to pull | `records?select=record_id,kind,hlc,deleted,envelope&hlc=gt.<last>&order=hlc.asc&limit=500` | rows |

## Functions (`POST /rest/v1/rpc/<name>`)

Every write goes through one of these. They are `SECURITY DEFINER` with `search_path` pinned to
an empty path, act only on `auth.uid()`, and refuse a caller without a token as well as an
anonymous Supabase user (`is_anonymous` in the JWT). `authenticated` has no
`insert`, `update` or `delete` on `devices`, `wrapped_keyrings`, `recovery`, `account_epoch` or
`approval_requests`.

| Function | Body | Answer |
|---|---|---|
| `commit` | `{"expected_epoch": 2, "add": {"device_id","name","public_key"} or null, "remove": "<uuid>" or null, "wraps": [{"device_id","wrapped"}], "recovery": {"recipient","wrapped"} or null}` | the new epoch (number) |
| `has_account_key` | `{}` | `true` or `false` |
| `read_recovery` | `{}` | `[]` or `[{"recipient","wrapped"}]` |
| `request_approval` | `{"device_id","name","public_key","commitment"}` | nothing (`204` or `null`) |
| `respond_pairing` | `{"device_id","approver_id","approver_key","approver_nonce"}` | nothing |
| `reveal_pairing` | `{"device_id","nonce"}` | nothing |
| `deny_pairing` | `{"device_id"}` | nothing |
| `put_records` | `{"records": [{"record_id","kind","hlc","deleted","envelope"}]}`, at most 100 | how many rows were written |

`commit` locks the caller's `account_epoch` row (creating it at 0 the first time), and applies
everything in one transaction or nothing: `remove` deletes the device, its wrap and its pairing
request; `add` inserts or replaces the device and clears its pairing request; each wrap replaces
that device's wrap; `recovery` replaces the recovery recipient and wrap. Then the epoch goes up by
one. A wrap must be for a device that is listed once the commit applies (`wrapped_keyrings` has a
foreign key to `devices`); a wrap for any other device is refused with 404.

`put_records` writes a row only when its `hlc` sorts after the stored one (last writer wins;
`hlc` is a fixed-width string that sorts in time order). Older or equal rows are skipped, not
errors. A tombstone (`deleted: true`) may leave `envelope` out.

`hlc` must be `<13-digit unix ms>-<6-digit counter>-<device uuid>` (lower-case hex), and its time
may be at most 24 hours ahead of the server clock. Anything else is refused with 400, so nobody
can plant a row or tombstone that honest devices could never overwrite.

### Errors

Functions raise PostgREST's `PTxyz` codes, which become HTTP status `xyz`:

| Status | Meaning | Client error |
|---|---|---|
| 409 | epoch moved, or a single-use field (`respond`, `reveal`) is already set, or `reveal` before `respond` | `DirError::Conflict` |
| 400 | malformed argument (bad UUID, bad `\x` hex, too many items) | `DirError::Network` |
| 404 | unknown device to remove, a wrap for a device that is not listed, or no live pairing request | `DirError::NotFound` |
| 413 | a call over a size cap, a 33rd device, or a write that would take the account past its row or storage quota | `DirError::Network` |
| 429 | an hourly write or read limit is used up (see Limits) | `DirError::Limited` |
| 401 | missing or expired token, or an anonymous Supabase user | the client refreshes the session once and retries; then `Network` and the user signs in again |
| 403 | refused by a grant or policy | `DirError::Network` |

### Limits

- A pairing request lives 10 minutes; at most 10 requests per account per rolling hour.
- `respond_pairing` and `reveal_pairing` set their fields once; `reveal_pairing` before
  `respond_pairing` is refused.
- `read_recovery` answers at most 20 times per account per rolling hour.
- `commit` runs at most 60 times and `put_records` at most 600 times per account per rolling hour.
- One account holds at most 32 devices; an `add` past that is refused with 413.
- One account holds at most 10,000 record rows (live rows and tombstones) and 32 MiB of stored
  ciphertext: record envelopes, device wraps and the recovery wrap together. A write that would
  grow the account past either is refused whole with 413; a write that does not grow it
  (overwriting a held row, removing a device) still works at the cap.
- A full account cannot add a new device: the new device's wrap grows the stored bytes, so the
  `commit` that adds it is refused with 413 even when fewer than 32 devices are listed. Free space
  first (remove a device, or delete records so their tombstones replace the envelopes).
- `commit` and `put_records` take one per-account lock before they compute the quota, so two
  concurrent writes cannot both pass the check.
- One `put_records` call carries at most 1 MiB of envelopes (one envelope at most 256 KiB), and
  an account may send at most 64 MiB of envelopes per rolling hour (429 past it; tombstones carry
  no bytes).
- Input is checked before the hourly limits, and the quota is computed from the incoming rows
  before anything is written, so a refused call writes nothing. A refused call is not counted
  against the hourly limits (its counter row rolls back with it); the per-call caps bound what it
  can cost instead. `put_records` checks shape and the text length of every envelope before it
  decodes any hex, so a call over 1 MiB is refused before decoding; the quota step reads only the
  account's own rows by primary key.
- The limits are constants at the top of each function in the migration.

## Auth (Supabase Auth, `/auth/v1/...`)

- Sign-in opens the system browser at
  `/auth/v1/authorize?provider=google&redirect_to=<loopback>&code_challenge=<S256>&code_challenge_method=s256`.
  The loopback is `http://127.0.0.1:<random port>/auth/callback?state=<random>`; Supabase sends
  the browser back there with `code=<auth code>` added.
- The code is exchanged at `POST /auth/v1/token?grant_type=pkce` with
  `{"auth_code", "code_verifier"}`.
- The session is refreshed at `POST /auth/v1/token?grant_type=refresh_token` with
  `{"refresh_token"}`. Refresh tokens rotate: the new one replaces the old one at once.
- Sign-out is `POST /auth/v1/logout?scope=local` with the access token.

The refresh token lives only in the OS credential store (Windows Credential Manager). The access
token lives only in memory.
