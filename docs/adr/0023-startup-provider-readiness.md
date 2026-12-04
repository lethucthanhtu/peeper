# ADR-0023: Tiles wait for their provider to be ready at startup

- Status: accepted
- Date: 2026-12-03

## Context

On launch every saved tile opened at once. A cloud tile opened while its bridge was still
starting, or while it was running but still signing in its saved accounts and fetching the
device list. The first open failed (`ProviderUnavailable`, or `Offline` because the device
was not listed yet), so the tile showed "Reconnecting" and backed off. With three identical
failures it gave up per ADR-0021 and showed "Can't connect". Details are in
`docs/recon/startup-connect.md`.

## Decision outcome

- The supervisor publishes `ready: watch<bool>` (`SupervisorHandle::ready`). It turns false
  whenever a bridge process starts, and true after `account.connect` replay once every
  replayed account has left `CONNECTING` (an `account.state` notification), or after
  `SupervisorTuning::ready_timeout` (20 s). An account whose replay fails does not hold it.
  The supervisor logs `bridge ready` with `accounts`, `settled` and `waited_ms`.
- `ProviderHealth` gains `Starting`. `health_watch` maps a bridge that is `Starting`, or
  `Running` but not ready, to `Starting`; `Running` and ready to `Running`; `Crashed` and
  `Backoff` to `Unavailable`. A tile's health starts as `Starting` instead of `Running`.
- The tile runner defers every open while health is `Starting`. The tile stays in
  `Opening` ("Connecting") and opens once health turns `Running`. No attempt is made, so
  nothing counts toward ADR-0021's give-up. Going from `Running` to `Starting` (a bridge
  restart) is handled like a provider going down: a live tile keeps playing; a failed tile
  waits for `ProviderUp`.
- LAN providers are always `Running`, so LAN tiles open immediately as before.
- The tile machine (`camdeck_media::session`) and ADR-0021's give-up rules are unchanged.

## Consequences

- On a normal launch a cloud tile makes one open, after the device list is in, and shows
  "Connecting" until then.
- A bridge whose account never leaves `CONNECTING` delays its tiles by up to 20 s; they then
  open and fail normally.
- The first-attempt grace (not counting a failed first attempt toward give-up) was not
  added; with readiness gating it should not be needed, and adding it would change
  ADR-0021.

## Amendment

ADR-0028 adds a wake grace for cameras that answer "offline or asleep" before any frame,
which this gate does not cover.
