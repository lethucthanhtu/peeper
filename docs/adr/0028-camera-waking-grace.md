# ADR-0028: A camera that is waking up gets a grace before the tile fails

- Status: accepted
- Date: 2026-12-04
- Amends: ADR-0021 (give-up rules), complements ADR-0023 (startup readiness)

## Context

After ADR-0023 a launch makes one open per cloud tile, but the owner still saw "failed to
connect" and had to press Retry several times. The EZVIZ log for such a tile reads: session,
helper spawn, token, `vtm_info`, `encrypt_key`, `pagelist`, cloud, `vtm_start`, two retries
about 2 s apart, then `vtm: camera offline or asleep (5404)` and `stream.close`. A few
seconds later another open succeeds.

VTM 5404 means the camera is not on the relay yet: it is asleep or still connecting. The
chain that turned it into a visible failure:

1. `helpers/ezviz-cas/src/bridge.rs`: `START_RETRIES = 2` with `RETRY_PAUSE = 2 s` covers
   about 6 s, then the helper exits with the 5404 text.
2. `src/camdeck-bridge-ezviz/src/stream.rs`: 5404 is in `FINAL_VTM_CODES`, so the session
   ends at once as `stream.ended` reason `offline` and is not respawned.
3. `camdeck_media::session`: the tile maps that to `Reason::Offline`. Three identical reasons
   in a row trigger ADR-0021's give-up: "Can't connect" and a slow retry every 60 s. That is
   about 20 s after launch; a camera that needs 20 to 40 s to wake stays on "Can't connect"
   until the user presses Retry.

## Decision outcome

- The fix is in the tile machine; the helper and bridge keep their short, bounded retries.
- A new `Hint::Waking`. An offline stream end (`StreamEnded(Some(Offline))`) on a tile that
  has not shown a frame since it was opened or retried is a "wake". Wake ends still add to
  the streak count, but for `WAKE_GRACE` (45 s, measured from the first wake end) they are
  exempt from the give-up: the tile retries at most `WAKE_RETRY` (5 s) apart and shows
  `Hint::Waking`. Other failures with the same reason (for example an open that times out)
  do not start that clock.
- After the grace the ADR-0021 rules apply as before: the streak gives up, "Can't connect"
  with `Unreachable(Offline)`, then the slow retry every 60 s. A camera that is really
  offline therefore still fails clearly, after about 45 s.
- A tile that has shown a frame (Live or Refreshing) and then gets an offline end is a lost
  camera, not a waking one: ADR-0021 applies unchanged. First frame, user Retry and Resume
  clear the streak and the wake window; Retry and Resume also mark the tile as not yet lived.
- A hidden tile that pauses and is shown again reopens as a fresh start: the streak and wake
  window are cleared and the tile counts as not yet lived, so it gets the full grace instead
  of failing at once because the old window ran out while it was paused.
- Errors from the open itself (`Error::Offline`, for example a device missing from the list)
  are not wakes; they keep the ADR-0021 behaviour.
- UI: while `Waking` and Opening or Reconnecting the tile shows the title "Waking the
  camera", the detail "This can take up to a minute", a spinner and no Retry button.

## Consequences

- A camera that wakes within 45 s connects without a failure shown and without a click.
- A truly offline camera shows "Waking the camera" for about 45 s before "Can't connect",
  25 s longer than before. The cost is one open per 5 s on the cloud for that time.
- The 45 s and 5 s values are guesses from the log (wake took more than 6 s and less than
  about 25 s); they were not measured against a real sleeping camera.
- Other cloud providers get the same behaviour for any offline stream end before a frame.
- Tests: `camdeck-media` session tests (unit, virtual time), a runner test, and
  `tests/media_session.rs::a_waking_camera_connects_without_a_failure_shown`, where the
  provider ends the first two sessions as offline and the tile ends Live with no
  `Retrying` or `Unreachable` ever published.
