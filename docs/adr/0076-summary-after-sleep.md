# ADR-0076: One summary for the events from a PC sleep

- Status: Accepted 2026-12-12
- Date: 2026-12-12
- Builds on: the start-up summary (docs/superpowers/specs/2026-12-06-notifications.md)

## Context

The owner reported on 2026-12-12 that after Windows sleep Peeper showed every event as its own
toast instead of a summary. While the PC sleeps, Peeper is suspended. On wake the bridges
reconnect and deliver the events from the sleep, each stamped with its own time. The start-up
rule calls an event *old* only when it is stamped before `started_at`, and `started_at` is the
start of the app, not of the sleep. So every event from the sleep took the live path and toasted.

## Decision

1. **Detect the wake-up with the wall clock.** A tokio task (`composition/alarms/wake.rs`) ticks
   every 2 s and compares `SystemTime::now()` with the previous tick. A gap above 30 s means the
   process did not run: the PC slept. It sends `Msg::WokeFromSleep { woke_at }`
   once; normal ticks send nothing. This needs no OS hook, works for S3, hibernate and Modern
   Standby, and does not depend on whether the monotonic clock counts the sleep. A clock set
   back only moves the reference.
   - Not the existing `WM_POWERBROADCAST` hook: it is merged with network changes into
     `Msg::Resumed`, which only resumes tiles, and Modern Standby does not always send it.
   - Not event age alone: a live event that the cloud delivers late would be swallowed too.
2. **A catch-up batch per camera, like the start-up history.** The reducer keeps the last
   `Wake`. An event stamped before `woke_at` is late. A camera's first late event opens that
   camera's batch, and for `HISTORY_WINDOW` (2 minutes) after that its late events go to the
   notification centre and do not toast on their own. The batch opens on arrival, not at
   `woke_at`, so a slow reconnect (an expired session) still gets its summary. Every late event
   in a batch that passed the notification centre's dedupe is counted into the summary, also
   one from before the sleep that Peeper never received (a bridge dropped it): before this
   change it would have toasted. A replay of an event Peeper already has is caught by the
   dedupe and only filed. An event stamped at or after `woke_at`, or a late one after its
   camera's batch has closed, toasts as before.
   - **No start bound** (changed in review round 3, see Implementation notes). A camera's batch
     opens on its first late event however long after `woke_at` it comes, once per camera per
     wake.
3. **The same summary path and settings as start-up.** The count shares the start-up summary
   wait (`Effect::StartupSummaryAfter`, 10 s) and `Msg::StartupSummaryDue`, so notifications
   off, **At startup**, Do Not Disturb, muted kinds and muted cameras all apply exactly as at
   start-up. The toast reads "3 events while the PC was asleep" ("3 sự kiện khi máy tính đang
   ngủ"). If start-up and sleep events fall in one wait, the start-up text is used with the sum.
4. **At startup = Nothing** also means no summary after sleep: the late events are filed
   silently. There is no "All" mode, so no setting brings back one toast per late event.
5. **Wording.** Both summary texts live in `i18n/notify.rs` as functions of the count;
   `Key::NotifyStartupSummary` is gone, so the capped catalogue files do not grow.

## Consequences

- No event is lost: every one is in the notification centre and the history as before.
- A wall clock set forward by more than 30 s looks like a sleep. That only arms the catch-up, and
  live events (stamped after `woke_at`) still toast, so the effect is harmless.
- An event that reaches the reducer before `Msg::WokeFromSleep` (at most one 2 s tick after
  waking, for example one buffered in a socket at resume) still toasts on its own. Deriving the
  wake from such an event's arrival would need the reducer to tell a late live event from a
  sleep, which is what the wall clock is for, so this is accepted.
- A camera clock running behind can make a live event after waking count as late; it is then in
  the summary, not lost, and only for the 2 minutes of that camera's one batch.
- A second sleep replaces the first `Wake`: stragglers from the first sleep that arrive after
  the second wake are filed but not counted.
- The **At startup** hint now says it covers sleep too.

## Implementation notes

- **Review round 3 (2026-12-12): `CATCH_UP_START` removed.** Round 2 added a 5-minute start
  bound: a camera whose first late event came more than 5 minutes after waking got no batch, so a
  camera that reconnected later (an expired session, a captcha solved later) flooded one toast
  per event from the sleep. The bound existed to limit a camera clock running behind, but the
  batch already limits that: it opens at most once per camera per wake and closes after
  `HISTORY_WINDOW` (2 minutes), after which late-looking events toast as live. So a lagging
  clock costs at most one summary toast instead of 2 minutes of single toasts. With **At
  startup = Nothing** those 2 minutes are filed silently (rule 4), now once per camera per wake
  at any time after waking, not only within 5 minutes of it. Dropping late events after a bound
  instead was rejected: a lagging camera's live alerts would then be filed with no toast at all.
- **Count past the centre cap.** The count is approximate: the notification centre keeps the
  newest `NotificationCenter::MAX_ALARMS` (500) events, and an event pushed out of it passes the
  dedupe again if a camera delivers it again, so the count can run high, also below 500 when the
  centre was already partly full. Above 500 the summary shows no exact number and reads "500+
  events ..." ("500+ sự kiện ..."), for the start-up and the sleep wording alike.
- Tests go through the public behaviour: the reducer (`Msg::WokeFromSleep`, `Msg::AlarmReceived`,
  `Msg::StartupSummaryDue`) and `Wake::admit_late` with a fixed clock; no test reads the
  `Wake` state or a test-only re-export.
