# ADR-0035: The camera's own alarm list on the Playback timeline

- Status: accepted
- Date: 2026-12-04
- Number: another change also took 0035 (`0035-auto-retry.md`); the coordinator renumbers this
  one on merge, and the code comments say "ADR-0035-events" until then.

## Context

The Hearth Playback timeline (ADR-0033) marks the day's alarms and lists them under **Jump to
event**. Those marks came from the in-app notification history, so only alarms that arrived
while Peeper was running appeared. A day looked empty after a restart, although the cloud
still holds the camera's alarm list.

The EZVIZ bridge already reads that list: `Accounts::alarm_page` calls the cloud's
`unifiedmsg/list` through `with_session` (session refresh, `RateLimited` mapping), and the
alarm poller feeds an in-memory `AlarmBook`. But `events.list` only reads that book, which
holds at most 200 alarms per camera and only the last 7 days, and only after
`events.subscribe`.

## Decision

**Protocol (MINOR, still 1.x).** `events.list` params gain an optional `after` (RFC 3339).
When a bridge gets both `after` and `before` it answers with the alarms in
`after <= at < before`, newest first, read from the vendor's own list instead of its cache.
A bridge that ignores `after` answers as before, and the core filters the reply by time, so
both kinds give the same shape. No new method, no new capability flag, no new host or
credential. The JSON schema and `docs/bridge-protocol.md` 8 are updated.

**EZVIZ bridge.** `Accounts::list_alarms_range` maps the range to the local days it touches
(`YYYYMMDD`, the form `unifiedmsg/list` takes, newest day first, at most 3), then reads each
day newest page first with `alarm_page`, the same call as the poller, so auth, session
refresh and the rate-limit code are shared. Caps: at most `limit` alarms (never more than
500), at most 12 pages per request (30 alarms a page), and it stops as soon as a page reaches
back before `after`, a page has no next cursor, or the cursor does not move (a repeating cursor
must not burn all 12 pages). A limit of 0 asks the cloud nothing. Alarms are de-duplicated by id
before the cap is checked. With `after` but no `before` the range is `after` plus 24 h. A page that fails returns the error (`RATE_LIMITED` for the vendor's
throttle codes). The range read does not touch the `AlarmBook`: if it did, the poller would
see those alarms as already known and skip their notifications. The Imou bridge keeps
answering from its cache; the core's filter makes that safe.

**Core.** `Events::range(from, to, limit)` has a default that uses `list` plus the time
filter, so a provider that cannot read a range still works. `BridgeDevice` overrides it to
send `after`/`before`.

**App.** `DayEvents` (`day_events.rs`) is pure data: a cache per `(camera, day start)` and the
requests in flight.

- Opening the playback panel or changing the day asks `DayEvents::request`. It says "fetch" at
  most once per key; a cached or running key is not fetched again.
- A past day is final once it has been read after it ended. Today (and a day cached before it
  ended) is read again on the next open once the copy is 60 s old. There is no timer: the
  fetch happens on open or day change only, never in a loop.
- `Effect::DayEventsFetch` runs on the runtime handle and ends in `Msg::DayEventsLoaded`.
  `None` is a failure of any kind (no events capability, offline, rate limit). Nothing is
  cached, no banner and no popup is shown, and the timeline keeps the in-app history. The next
  open asks again.
- The timeline merges the in-app history and the cloud list, one marker per second and kind.
  While a fetch runs, a muted **Loading events…** hint sits next to the segment count.
- At most 500 events are kept per camera and day; above that the newest are kept.
- The day ends at the next local midnight (`playback::day_end_unix`), so a 23 h or 25 h day on a
  DST change is bounded correctly; the cache stores it per entry.
- The cache holds at most 96 (camera, day) lists; the one read longest ago is evicted. Removing
  a camera forgets its lists, running fetches and a parked fetch, and a reply that lands later is
  dropped.

**Eco (ADR-0034).** With `settings.eco` on and the window away (`eco::Window::away()`: hidden
or unfocused), the request is parked, not sent. `CamDeckApp::logic`, which runs while the
window is hidden too, reports the window state as `Msg::WindowAway`; when the window returns,
a parked request goes out once; switching Eco off sends it right away. Closing the panel drops it. With Eco off nothing changes.

## Consequences

- The timeline shows the alarms of days before the app started, up to what the cloud keeps.
- One to a few `unifiedmsg/list` calls per opened day, cached afterwards; a busy day is cut at
  360 alarms (12 pages), so its oldest alarms may be missing. That is a deliberate cap.
- The cloud list of the account is shared by all its cameras, so a camera with few alarms on a
  busy account may cost several pages for a few markers. The page cap bounds it.
- The Imou bridge and non-bridge cameras still show only the in-app history.

## Not done

- No paging UI, no "load more" for a day above the cap.
- No change to the alarm poller or the notification centre.
- Alarm pictures are not fetched for the timeline.
