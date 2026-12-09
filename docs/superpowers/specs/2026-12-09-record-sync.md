# Record sync: cameras and settings follow the account

- Date: 2026-12-09
- ADR: [ADR-0063](../../adr/0063-record-sync.md) (builds on ADR-0051 "Next lane: record push/pull")
- Replaces: the "keys only" sync result (`Connected. Keys are set up; cameras and settings don't
  sync yet.`)

## Goal

A signed-in Peeper with a ready keyring pushes its cameras and settings to the account as
end-to-end encrypted records, and pulls the records other devices wrote. Two PCs on one account
converge on the same camera list and settings, with no duplicates and no silent loss. Secrets
never leave the device.

The server schema does not change. The `records` table, its RLS and `put_records` already exist.

## Record kinds and ids

| Kind | Rows | Payload (JSON, inside the envelope) |
|---|---|---|
| `camera` | one per camera | `schema`, `device_id`, `name`, `provider`, `preset`, `group`, `needs_secret`, and when `SYNC_CAMERA_ADDRESSES` is on: `host`, `rtsp_port`, `onvif_port`, `username`, `main_path`, `sub_path` |
| `prefs` | one per account | `schema`, `ui.language`, `ui.theme`, `ui.accent`, `ui.list_mode`, `ui.preset_view_mode`, `notifications.kinds`, `notifications.off_kinds`, `notifications.dnd`, `detection.fps`, `detection.motion_sensitivity`, `detection.notify`, `detection.highlight_border` |

`camera_prefs`, `bridge_account`, `layout` and `schedule` stay in `RecordKind` and use the same
machinery later. `bridge_account` is deferred because a new PC would get account rows with no
credentials behind them; it needs its own UX for "sign in to this bridge again".

**Record ids are random UUIDv4**, made once on the device that first pushes the item, and kept in
the local sync state as `record_id -> (kind, local id)`. ADR-0051 planned UUIDv5 of the
`DeviceId`. That is dropped: a `DeviceId` can contain a vendor serial, and a UUIDv5 of it is an
unkeyed hash the server could test guesses against (owner rule, Q-24). The `prefs` record also
gets a random id; a second device that has no mapping yet finds the existing `prefs` row by kind
after decrypting, and adopts its id.

## Never synced

These fields never enter a payload. The mapper is an allowlist, so a new config field is
not synced until someone adds it on purpose.

- Camera passwords and every other secret in the secret store (`lan/<uuid>`, bridge refs).
- Vendor `appKey` / `appSecret`, access and refresh tokens, verification codes, CAPTCHA answers.
- Sign-in tokens, device keys, the keyring, the recovery code, the `[sync]` section.
- The whole `mcp` section and its token; web POC settings.
- Local paths: `snapshots.dir`, `recordings.dir`, clip dir, bridge data dirs, caches, logs.
- Window state: popup rects, fullscreen, `system_title_bar`, `popups_on_top`, `close_to_tray`,
  `start_minimized`, the grid layout and pages.
- Hardware choices: `media.decode`, the GPU choice, `detection.gpu`, `detection.device`,
  `detection.max_cameras`, `detection.budget_fps`, `detection.enabled`, `performance.*`.
- Per-device switches: `notifications.enabled`, `notifications.cameras`, `log_level`,
  `updates.*`, `gamepad`, `shortcuts`.
- Per-camera extras for now: preset names, schedules, areas, live quality, map positions.
- Bridge accounts (deferred, see above).

## Envelope

The existing envelope v1 (`"PSE" | 1 | key id u32 BE | 24-byte nonce | ct+tag`, XChaCha20-Poly1305
under `Keyring::seal`). New AAD v2:

```text
"peeper-sync/v2" 0x00 kind 0x00 record_id 0x00 user_id 0x00 hlc
```

So a server cannot move a ciphertext to another record, kind or account, and cannot re-stamp an
old ciphertext with a newer HLC to win last-writer-wins. The plaintext is UTF-8 JSON with a
`schema` number (1). An envelope over 256 KiB is refused before sealing. Unknown envelope
versions, unknown schema numbers and unknown key ids are "unreadable", never errors that stop the
round.

## HLC and last-writer-wins

- Format `<13-digit ms>-<6-digit counter>-<device uuid>` (the server regex). It sorts as text.
- `stamp(now)`: `max(now, last)`; same ms raises the counter; counter overflow moves to the next ms.
- `observe(remote, now)`: a remote HLC more than 24 h ahead of `now` is refused (row skipped,
  counted as unreadable); otherwise the clock moves up to it.
- Per record, the larger HLC wins; equal ms and counter fall to the larger device uuid, which the
  text compare already does.
- A pulled row is applied only if its HLC is above the HLC kept for that record. An equal or
  lower HLC is a replay or rollback and is ignored.
- A tombstone (`deleted = true`) is a write like any other: a newer tombstone beats an older
  edit, and a newer edit beats an older tombstone (the item comes back).

## Edit detection and the queue

The sync state keeps, per record, `kind`, `local id`, `hlc` and a SHA-256 digest of the last
synced payload. Each round compares the digests of the current local payloads with the state:

- changed digest: stamp a new HLC and queue the record;
- local item with no record: new record id, stamp, queue;
- record whose local item is gone, while the state says it was synced: tombstone, stamp, queue;
- no state at all (first sync or a lost state file): never infer a delete.

The queue (`dirty`) is in the state file, so edits made offline survive a restart and go out on
the next round. Detection is local and runs even when offline.

## A round

1. Load the state for this user id (`<DataDir>/sync-state.toml`, atomic writes).
2. Detect local edits (above).
3. Pull. Incremental: `hlc=gt.<cursor - 10 min>` ordered by HLC, pages of 500. Full reconcile on
   the first round after start and every 6 h: list `record_id,hlc,deleted` and fetch rows whose
   HLC differs from the state with `record_id=in.(...)`.
4. Decrypt and merge (pure). Output: local changes to apply, records to push, conflicts, unreadable.
5. Apply local changes through `AppState` messages, which save the config as usual.
6. Push the queue with `put_records`, greedy batches of at most 100 rows and 1 MiB of envelope.
   Fewer rows written than sent means a newer row was there: the next round pulls it.
7. Save the state with the new cursor.

## First sync and duplicates

On a device with no state, every local item and every remote record is matched after decrypt by
natural key, client side only:

- `camera`: the `DeviceId`, or `provider + host + rtsp_port` when addresses sync;
- `prefs`: the kind (there is one).

Matched pairs are merged by HLC (the local item gets an HLC at first detection). When the local
content differs from the remote winner, that is a conflict and the UI says how many items were
replaced. Remote duplicates (two live records with a shared key, for example the same camera
added on two PCs before this lane) collapse to the smallest record id; the others are
tombstoned. A local camera keeps its own `DeviceId`, so its password and per-camera data stay.
Nothing is deleted locally because of a dedup.

## Errors, backoff and status

| Cause | Status | Next |
|---|---|---|
| offline, timeout, 5xx, 429 | Paused | retry with backoff: 30 s, doubling, max 15 min, with jitter |
| 401 after refresh | Error, action "Sign in again" | none until sign-in |
| 413 quota | Error "account storage is full" | retry on Sync now |
| keys not ready, epoch ahead | runs the key step first | as today |
| a record cannot be opened | Up to date + "N items can't be opened on this PC yet" | retried after every keyring change |

Triggers: start, sign-in, Sync now, a config save (debounced 5 s), every 5 min while signed in, and
the backoff timer.

UI states (Settings > Peeper account and the title-bar dot): Syncing; Up to date + last sync time;
Paused (offline) + next retry; Error + action; a conflict notice "N items were replaced by newer
changes from another device". All strings in English and Vietnamese, with AccessKit names.

## Sign-out and Local mode

- Sign out: no more rounds. The state file for that user stays, so signing in again resumes with
  the same mapping and does not duplicate. Local cameras and settings stay.
- "Remove sync data from this PC": also deletes the state file for that user.
- Local mode (`sync.cloud_off`): no round, no network, the queue is not built.

## Security

- Secrets never enter a payload (allowlist mapper, tests per never-synced field).
- Plaintext payloads and decrypted rows are never logged; log lines carry counts only.
- Server-visible metadata: user id, random record id, kind, HLC (time of the write and the
  writing device's random uuid), deleted flag, envelope size, key id in the header, call timing.
- Key rotation: unknown key ids are unreadable and retried; items are re-sealed under the current
  key when next written. Pairing a new device is unchanged.

## Code layout

- `camdeck-sync::records` (pure): `hlc`, `envelope` (AAD v2, seal/open, size), `merge` (plan),
  `state` (per-record entries, queue, cursor), `batch`, `backoff`. Seeded randomised property tests,
  no new dependencies.
- `camdeck-app::cloud::records`: `RecordTransport` (pull, list, fetch, put) over PostgREST.
  `cloud::mock` gains real rows and `put_records` with the SQL rules.
- `camdeck-app::record_sync`: config <-> items mapper (allowlist), state file, runner, apply to
  `AppState` via existing messages.
- UI: `sync_flow.rs` report and status, `ui/sync_settings.rs` rows; `app.rs`, `state.rs` and
  `ui/settings.rs` get at most a hook.

## Mobile

`camdeck-mobile` does not depend on `camdeck-sync` yet. Mobile record sync is left for a later
lane: it needs the key step on mobile first.
