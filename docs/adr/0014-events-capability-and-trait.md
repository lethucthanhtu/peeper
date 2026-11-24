
# ADR-0014: `Events` becomes a real trait; `events.*` moves from reserved to v1

- Status: accepted
- Date: 2026-11-24
- Amends: ADR-0011 ("an `Events` trait with no v1 implementor" was cut as speculative)

## Context

ADR-0011 cut a core `Events` trait because nothing implemented it: v1 shipped with
`Capabilities::events` as a flag only, and `events.subscribe` / `events.unsubscribe` /
`event` were specified in `docs/bridge-protocol.md` §8 but marked **[reserved]** — the
core never called them.

The V3 notification feature (motion/person/sound/doorbell alarms, a bell with an unread
badge, Windows toasts) needs a real device-to-app path for alarms: `camdeck-bridge-ezviz`
polls `/v3/unifiedmsg/list` (`docs/recon/ezviz-alarms.md`) and must hand new alarms to the
app, the app must page through history (`events.list`) and fetch a still picture
(`events.picture`). This is no longer speculative: it has one concrete implementor
(the EZVIZ bridge) and one concrete consumer (the notification centre), exactly the bar
ADR-0011 set for adding a trait.

## Decision outcome

- `camdeck-core::traits` gets an `Events` trait, mirroring the shape of `Snapshot` and
  `Playback`:
  `fn list(&self, limit, before) -> BoxFuture<Result<Vec<AlarmEvent>, Error>>`,
  `fn picture(&self, event_id) -> BoxFuture<Result<Image, Error>>`.
  `Device::events(&self) -> Option<&dyn Events>` defaults to `None`, same pattern as
  `ptz()`/`snapshot()`/`playback()`.
- New alarms arrive as a `ProviderEvent::Alarm(AlarmEvent)` broadcast variant — not a
  second subscription mechanism — because the app already listens to one
  `Provider::subscribe()` channel per provider (architecture §3); adding a second event
  bus would be the kind of speculative plumbing ADR-0011 warns against.
- `camdeck-bridge`'s wire methods `events.subscribe`, `events.unsubscribe` and the `event`
  notification move from **[reserved]** to **[v1]**; two new methods, `events.list` and
  `events.picture`, are added. Protocol version bumps `1.0` → `1.1` (MINOR: new methods
  and notification fields only, `docs/bridge-protocol.md` §4.2).
- `EventKind` (`camdeck-core::caps`) grows `Person`, `Vehicle`, `Sound`, `Doorbell`
  alongside the existing `Motion`/`Other(String)`.
- LAN (ONVIF PullPoint) events stay out of scope for this change (no real-time trait
  implementor on that side yet); `Device::events()` returns `None` for LAN devices until a
  follow-up adds it. This keeps today's change to the one bridge that actually has alarms.

## Consequences

- Good: the UI (notification centre, bell badge, toast builder) codes against
  `dyn Events`/`ProviderEvent::Alarm` like every other capability, never against EZVIZ
  specifics — the brand-blindness rule in `docs/architecture.md` §3 holds.
- Good: a LAN-only provider, or a future bridge with no alarms, simply never returns
  `Some(&dyn Events)`; nothing elsewhere has to special-case "no events".
- Bad: this is the second ADR-0011 cut reopened by a later task (ADR-0012 reopened "no
  TLS"). The pattern is accepted: ADR-0011's cuts were right for v1's actual scope, and
  each reopening has had one concrete need driving it, recorded here rather than silently
  undone.

## Sources

ADR-0011; `docs/bridge-protocol.md` §8; `docs/recon/ezviz-alarms.md`; task spec for the
V3 notification feature (dispatch `ctx_16724a05e08c`).
