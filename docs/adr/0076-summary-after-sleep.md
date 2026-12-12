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
   process did not run: the PC slept. It sends `Msg::WokeFromSleep { asleep_since, woke_at }`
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
   `woke_at`, so a slow reconnect (an expired session, a captcha) still gets its summary. One
   stamped after `asleep_since` (the last tick before the sleep, which plays the role of the
   seen marker) is counted into the summary. One from before the sleep is a replay and is only
   filed. An event stamped after `woke_at`, or a late one after its camera's batch has closed,
   toasts as before.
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
- An event that reaches Peeper before the first tick after waking (at most 2 s) still toasts.
- A camera clock running behind can make a live event just after waking count as late; it is
  then in the summary, not lost.
- A second sleep replaces the first `Wake`: stragglers from the first sleep that arrive after
  the second wake are filed but not counted.
- The **At startup** hint now says it covers sleep too.
