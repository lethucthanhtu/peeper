# Cameras retry many times right after launch

Status: fixed on branch `lethucthanhtu/peeper-startup` (ADR-0023). Reproduced and verified
only with the fake bridge and MediaMTX; no real camera or cloud account was touched.

## Symptom

When Peeper starts, cloud tiles (EZVIZ, Imou) show "Reconnecting", sometimes several times,
and can end up on "Can't connect" before they play. Mid-session reconnects behave normally.

## Root cause

Tiles and bridges start at the same time, and nothing made a tile wait for its bridge.

1. `Runtime::start_bridges` starts each bridge supervisor, and the tile grid spawns a
   `TileRunner` for every saved tile right away. A cloud tile's opener looks its device up
   from the bridge on first open (`LazyOpener` → `TileDevice::get` → `devices.list`).
2. `health_watch` mapped the bridge state straight to tile health: `Running` meant
   "go". A bridge is `Running` as soon as `initialize` succeeds, but the real bridges
   answer the replayed `account.connect` immediately and only report `CONNECTED` after a
   background device fetch (`first device fetch failed` in the bridge log when it fails).
   Until then `devices.list` is empty.
3. So the first open failed: `ProviderUnavailable` while the bridge was still `Starting`,
   or `Offline` ("device not listed") while it was `Running` but still signing in. Each
   failure shows `Hint::Retrying`, backs off, and three identical failures trigger the
   ADR-0021 give-up ("Can't connect", slow retry every 60 s).

LAN tiles were not affected: their device is known up front and the LAN provider is
always healthy.

## Reproduction

`tests/bridge_media.rs::tile_restored_at_launch_connects_on_the_first_attempt` starts the
fake bridge with `--connect-delay-ms 1500` (it answers `account.connect` with `CONNECTING`
and lists devices only after it reports `CONNECTED`), replays one saved account and spawns
the tile at once with a lazy device lookup, as the app does at launch. Without the fix the
tile goes `Opening → Reconnecting (Retrying(Offline)) → Reconnecting → Opening → Live`;
the test asserts it only ever shows `Opening` and `Live`.

## Fix

- Supervisor: a `ready` watch that turns true once every replayed account has settled
  (left `CONNECTING`), or after 20 s, and false again when the process restarts. Logged as
  `bridge ready`.
- `ProviderHealth::Starting`: `health_watch` reports a bridge that is starting, or running
  but not ready, as `Starting`.
- Tile runner: an open requested while health is `Starting` is deferred; the tile stays
  "Connecting" and opens once health turns `Running`. A bridge restart under a live tile
  is treated like a provider going down, as before.

## Tests

- `camdeck-bridge-testkit`: `connect_delay_lists_devices_only_after_connected`.
- `camdeck-bridge` supervisor: `ready_waits_for_replayed_accounts_to_connect`,
  `ready_at_once_without_accounts`, `ready_after_timeout_when_an_account_never_connects`,
  `ready_when_an_account_has_bad_credentials`.
- `camdeck-media` runner: `a_starting_provider_defers_the_first_open_until_it_runs`,
  `a_provider_that_fails_while_starting_reopens_once_it_runs`,
  `a_running_provider_opens_at_once`.
- `camdeck-app`: `health_is_starting_until_the_running_bridge_is_ready`.
- `tests/bridge_media.rs`: `tile_restored_at_launch_connects_on_the_first_attempt` (needs
  MediaMTX; skipped without it).

## What to check on real cameras

In `<data folder>\logs`:

- App log: one `bridge ready` line per cloud bridge after launch. `settled=true` and a
  `waited_ms` of a few seconds is the normal case; `settled=false` with `waited_ms≈20000`
  means an account never reported `CONNECTED`. `account replay failed` means a saved account
  could not be reconnected.
- App log at debug level: `bridge state` transitions (`Starting` → `Running`).
- Bridge log `bridge-<id>.log`: `first device fetch failed` explains a slow or failed sign-in.
- On screen: cloud tiles show "Connecting" until the bridge is ready, then go live without
  "Reconnecting".

## Follow-up: a camera that is waking up

The gate fixes the bridge not being ready. A camera that is itself waking up still failed:
see ADR-0028. After the helper's own retries (about 6 s) the VTM keeps answering 5404, the
bridge ends the session as `offline`, and three identical reasons gave up after about 20 s.
