# ADR-0019: Typed, brand-agnostic alarm kinds

- Status: accepted
- Date: 2026-11-25
- Builds on: ADR-0016 (events capability), ADR-0018 (manifest-driven bridges)

## Context

`EventKind` had five named kinds (motion, person, vehicle, sound, doorbell) plus `Other`.
EZVIZ and Imou send many more (line crossing, intrusion, face, baby cry, tamper, PIR,
smoke, low battery, ...). They arrived as `Other(code)` with no icon or title, and the
notification filter was an allow-list of the five, so new kinds could never be turned
on or off.

## Decision outcome

- `EventKind` has 25 named kinds (`EventKind::KNOWN`) plus `Other(raw)`. Each has a stable
  wire string, an icon (`ui::icons::event_kind_icon`) and a short vi/en title.
- Bridges map vendor codes to the wire string. The shared text hints live in
  `camdeck_bridge::proto::alarm_kinds`, so EZVIZ and Imou agree. The EZVIZ numeric table
  is in `camdeck_bridge_ezviz::alarms::CODES`, marked confirmed or inferred
  (`docs/recon/ezviz-alarms.md` §2).
- An unknown code is never dropped: it shows as "Alert" with the raw code in a tooltip,
  and one settings switch (`other`) controls all unknown codes.
- Config: the old `kinds` allow-list stays for the first five kinds; a new `off_kinds`
  deny-list covers the rest. New kinds are on by default; `online` defaults off, as in
  the EZVIZ app. No migration step: missing `off_kinds` takes the default.

## Consequences

- Adding a kind is one enum variant, one icon arm and two strings; the compiler finds
  every match to update.
- Old config files keep their choices.
- Text hints are a guess until checked against live H8c titles; numeric codes win first.
