# ADR-0035: Automatic retry of failed tiles and bridges

- Status: accepted
- Date: 2026-12-04

## Context

A tile that cannot connect retried on a doubling backoff (1, 2, 4, 8 s ... capped at 5 min),
and after three failures for the same reason (ADR-0021) it slowed to one try a minute and
said "Can't connect". The tile did not say when the next try would come, and a short
playback session could leave a failed tile showing "Can't connect" until that slow retry came
due (fixed with this ADR's lane: a failed tile shown again retries at once). The bridge
supervisor (ADR-0010) restarted a crashed bridge on a second doubling backoff, 1 s up to 5 min.

The owner wants one predictable schedule everywhere, a visible countdown, and a way to skip
the wait.

## Decision

1. **One schedule.** `camdeck_core::backoff::Backoff::retry()`: 2 s, 5 s, 15 s, 30 s, then
   every 60 s for as long as the failure lasts, each with ±20 % jitter (`RETRY_STEPS`,
   `RETRY_JITTER`). Tile sessions (`camdeck-media` `session.rs`) and bridge crash restarts
   (`camdeck-bridge` `host/supervisor.rs`) both use it. A healthy minute (tiles) or ten
   healthy minutes (bridges) start the schedule again from 2 s.
2. **Forever while visible, paused while not.** A tile keeps retrying while it is on screen.
   Hidden for `HIDDEN_PAUSE` (10 s), or hidden by Eco when nobody watches (ADR-0034), it
   pauses and stops opening streams.
3. **Retry at once when it matters.** A failed tile that is shown again (playback closed,
   window restored, Eco wake) retries immediately instead of waiting for its timer. A network
   change or resume from sleep already sends `Event::Resume` to every tile, which retries now.
4. **Give-up only changes the words.** After `GIVE_UP_AFTER` (3) failures for the same reason
   the card says why it cannot connect (`Hint::Unreachable`) instead of "Reconnecting"; it
   does not stop anything. Offline and Timeout errors (and the other transient reasons) keep
   retrying on the schedule, so once every 60 s for as long as the tile is visible. The old
   separate one-minute slow retry is gone because the schedule reaches it by itself.
5. **The card shows the wait.** `TileView::retry` carries `Retry { attempt, at }` while the
   tile is reconnecting. The failed card shows "Retrying in N s" (whole seconds, rounded up)
   and a **Retry now** button that sends the same `Msg::Retry` as before. The content lives in
   `retry_countdown` / `retry_line` in `ui/tile.rs`, separate from the card layout, so the
   shell can restyle it; `RetryCountdown::attempt` exposes the attempt number.
6. **Waking cameras are left alone.** During the waking grace (ADR-0028) the card keeps its
   spinner and no countdown, as before.
7. **Reasons that need the user do not loop.** Wrong password, a missing verification code,
   an account that must sign in again (`BAD_CREDENTIALS` / `blockAutoReconnect`) and an
   unavailable provider keep their action buttons and schedule no automatic retry, as before.
   A locked or unavailable secret store (`SecretStoreUnavailable`) is the exception: it is not
   on the schedule above but retries at a fixed `SECRET_RETRY` (60 s) in `session.rs`, as
   before, so the tile recovers once Windows Credential Manager works again.
8. **Bridge breaker stays.** Five bridge crashes within ten minutes still trip the breaker
   (`Disabled`) until the user retries; a crash loop must not respawn a process forever.
9. **EZVIZ helper respawn stays.** Inside one EZVIZ stream the bridge respawns its playback
   helper after 0.5, 1 and 2 s, and ends the stream when it fails more than that within a
   minute or the cloud answers with a final code. That fast path hides short glitches; when
   it gives up, the tile's schedule above takes over.
10. **A camera the provider lists offline is not retried.** When a retryable failure
    (offline, timeout, stall, stream ended) arrives and `SourceOpener::device_online` says
    `Some(false)`, the tile enters `State::DeviceOffline`: it closes the session, shows the
    "Camera offline" card with **Retry**, and schedules nothing. It restarts when the device
    list reports the camera online again (`DevicesChanged` / `DeviceUpdated`, the EZVIZ bridge
    polls every 120 s), or on Retry or Resume, with the backoff reset. `None` (a LAN camera,
    an unlisted device, a slow or failed list call) keeps the schedule above. A listed-offline
    camera also skips the waking grace of ADR-0028, since the cloud already says it is off.
    A `DeviceOffline` tile that asks the list and gets no answer (`None`: a failed or slow
    call, or the camera missing from the list) asks again after about a minute (45 to 75 s),
    until the list answers; a bridge that comes back (`ProviderUp`) is asked at once. Without
    this a tile would wait for Retry after one unlucky answer.

## Consequences

- The first retry comes after 2 s instead of 1 s, and a long outage settles at one try a
  minute after about a minute instead of after several minutes; load on an offline camera or
  a crashing bridge stays bounded.
- Tests use the paused tokio clock (`start_paused`) and fixed jitter, so the schedule, the
  countdown and the immediate retry on show are checked without real waiting.
- Bridge "Retry in N s" in Settings follows the same steps.
