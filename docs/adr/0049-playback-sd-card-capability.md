# ADR-0049: Optional `playback.sdCard` capability

- Status: accepted
- Date: 2026-12-07

## Context

Playback drew an "SD card" source for every camera, while Device info said "No card". `PlaybackCaps.sd` was a constant `true` in the EZVIZ and Imou bridges, so it never measured the card. See `docs/research/device-bugs-2026-12.md` (Item 2).

## Decision

- Add an optional `sdCard` field to the wire type `PlaybackCaps` and `sd_card: Option<bool>` to the core type. Values: `true` a card is present, `false` there is no card, absent the bridge has not read the card state.
- `sd` keeps its meaning and stays `true` for cameras that can have an SD slot. Older hosts and bridges ignore the new field, and an old bridge simply leaves it absent. The field is skipped when `None`, so the wire shape of an unchanged bridge does not change.
- Bridges set `sdCard` from storage data they already read (EZVIZ `queryStorageStatus`, Imou `deviceSdcardStatus`). Unknown keeps today's behaviour: the SD source is offered.
- The app disables the SD source and explains "No SD card" only when `sdCard == Some(false)`.
- EZVIZ `controls.clipExport` follows the same knowledge: `Some(false)` turns it off.

## Alternatives

- Turn `sd` into `Option<bool>`. Rejected: it changes the meaning of a published field and breaks every literal constructor and older bridge.
- Add a new `ControlCaps` flag. Rejected: this is a playback capability, and a flag cannot say "unknown".

## Consequences

- Backward compatible additive change; the schema file gains one optional property.
- A card inserted or removed after the last read is only seen on the next storage read.
